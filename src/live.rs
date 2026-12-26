//! One page a person uses while Tunner writes down what they do.
use crate::{
    cdp::Page,
    draft::Draft,
    emulator::Emulator,
    runner::{Engine, PLAY_HOST},
    spec::{Dims, Spec},
};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedReceiver;

/// What the person does. Points are in page pixels.
#[derive(Clone, Debug)]
pub enum Act {
    Move { x: f32, y: f32, held: bool },
    Down { x: f32, y: f32, clicks: u32 },
    Up { x: f32, y: f32, clicks: u32 },
    Wheel { x: f32, y: f32, dx: f32, dy: f32 },
    /// A named key, such as `Enter` or `ArrowDown`.
    Key { name: &'static str, shift: bool },
    Text(String),
    SelectAll,
    /// Show what a check at this point would look at.
    Aim { x: f32, y: f32 },
    Check { x: f32, y: f32 },
}

#[derive(Debug)]
pub enum LiveNews {
    /// A new picture of the page: JPEG, base64.
    Picture(String),
    /// `{do, arg}`, ready for `Draft::add`.
    Step(Value),
    Notice(String),
    /// Left, top, width and height as fractions of the page.
    Aim(Option<[f32; 4]>),
}

impl Engine {
    /// Runs until `acts` closes.
    pub async fn live(
        &self, spec: &Spec, dims: &Dims, start: &str, mut acts: UnboundedReceiver<Act>,
        news: impl Fn(LiveNews) + Send,
    ) -> Result<()> {
        if !start.starts_with('/') {
            bail!("the start page must begin with /");
        }
        let emulator = Emulator::new(spec)?;
        let server = emulator.clone().serve(0).await?;
        let case = Draft::case(spec, dims, start);
        emulator.reset(PLAY_HOST, &case)?;
        let mut page = self.page().await?;
        let result = async {
            page.resize(case.screen).await?;
            page.call("Page.enable", json!({})).await?;
            page.call("Page.startScreencast", json!({ "format": "jpeg", "quality": 85 })).await?;
            let url = format!("http://{PLAY_HOST}:{}{start}", server.port);
            let answer = page.call("Page.navigate", json!({ "url": url })).await?;
            if let Some(error) = answer["errorText"].as_str() {
                bail!("cannot open {start}: {error}");
            }
            follow(&mut page, &mut acts, &news).await
        }
        .await;
        page.close().await;
        result
    }
}

async fn follow(page: &mut Page, acts: &mut UnboundedReceiver<Act>, news: &impl Fn(LiveNews)) -> Result<()> {
    let mut waiting = None;
    loop {
        let act = match waiting.take() {
            Some(act) => act,
            None => tokio::select! {
                event = page.events.recv() => {
                    let event = event.ok_or_else(|| anyhow!("the browser is gone"))?;
                    hear(page, event, news).await?;
                    continue;
                }
                act = acts.recv() => match act {
                    Some(act) => act,
                    None => return Ok(()),
                },
            },
        };
        // The pointer moves faster than a page redraws. Only its latest place matters.
        let mut act = act;
        while matches!(act, Act::Move { .. } | Act::Aim { .. }) {
            match acts.try_recv() {
                Ok(next) if std::mem::discriminant(&next) == std::mem::discriminant(&act) => act = next,
                Ok(next) => {
                    waiting = Some(next);
                    break;
                }
                Err(_) => break,
            }
        }
        deliver(page, act, news).await?;
    }
}

async fn hear(page: &Page, mut event: Value, news: &impl Fn(LiveNews)) -> Result<()> {
    match event["method"].as_str() {
        Some("Page.screencastFrame") => {
            let ack = json!({ "sessionId": event["params"]["sessionId"] });
            page.call("Page.screencastFrameAck", ack).await?;
            if let Value::String(image) = event["params"]["data"].take() {
                news(LiveNews::Picture(image));
            }
        }
        Some("Runtime.bindingCalled") => {
            let payload = event["params"]["payload"].as_str().unwrap_or_default();
            let mut message: Value = serde_json::from_str(payload).context("driver message")?;
            if message["boot"] == true {
                page.call("Runtime.evaluate", json!({ "expression": "__tunner.watch()" })).await?;
            } else if let Some(notice) = message["recorded"]["notice"].as_str() {
                news(LiveNews::Notice(notice.to_owned()));
            } else if message["recorded"].is_object() {
                news(LiveNews::Step(message["recorded"].take()));
            }
        }
        _ => {}
    }
    Ok(())
}

async fn mouse(page: &Page, kind: &str, x: f32, y: f32, held: bool, clicks: u32) -> Result<()> {
    let button = if held || kind != "mouseMoved" { "left" } else { "none" };
    let params = json!({
        "type": kind, "x": x, "y": y, "button": button, "buttons": u8::from(held), "clickCount": clicks,
    });
    page.call("Input.dispatchMouseEvent", params).await.map(drop)
}

async fn deliver(page: &Page, act: Act, news: &impl Fn(LiveNews)) -> Result<()> {
    match act {
        Act::Move { x, y, held } => mouse(page, "mouseMoved", x, y, held, 0).await?,
        Act::Down { x, y, clicks } => {
            mouse(page, "mouseMoved", x, y, false, 0).await?;
            mouse(page, "mousePressed", x, y, true, clicks).await?;
        }
        Act::Up { x, y, clicks } => mouse(page, "mouseReleased", x, y, false, clicks).await?,
        Act::Wheel { x, y, dx, dy } => {
            let params = json!({ "type": "mouseWheel", "x": x, "y": y, "deltaX": dx, "deltaY": dy });
            page.call("Input.dispatchMouseEvent", params).await?;
        }
        Act::Key { name, shift } => crate::runner::press(page, name, shift).await?,
        Act::Text(text) => {
            let mut letters = text.chars();
            if let (Some(_), None) = (letters.next(), letters.next()) {
                // A single letter is a key press, so pages that listen for keys hear it.
                page.call("Input.dispatchKeyEvent", json!({ "type": "keyDown", "key": text, "text": text })).await?;
                page.call("Input.dispatchKeyEvent", json!({ "type": "keyUp", "key": text })).await?;
            } else {
                page.call("Input.insertText", json!({ "text": text })).await?;
            }
        }
        Act::SelectAll => {
            let params = json!({ "type": "rawKeyDown", "key": "a", "code": "KeyA", "modifiers": 4, "commands": ["selectAll"] });
            page.call("Input.dispatchKeyEvent", params).await?;
            page.call("Input.dispatchKeyEvent", json!({ "type": "keyUp", "key": "a", "code": "KeyA" })).await?;
        }
        // The page may be between two documents, where there is nothing to point at.
        Act::Aim { x, y } => {
            let params = json!({ "expression": format!("__tunner.aim({x}, {y})"), "returnByValue": true });
            let answer = page.call("Runtime.evaluate", params).await?;
            news(LiveNews::Aim(serde_json::from_value(answer["result"]["value"].clone()).unwrap_or_default()));
        }
        Act::Check { x, y } => {
            page.call("Runtime.evaluate", json!({ "expression": format!("__tunner.check({x}, {y})") })).await?;
        }
    }
    Ok(())
}
