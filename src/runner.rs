//! Runs cases across a pool of pages. Each worker owns one page and one origin.
use crate::{
    cdp::{Browser, Page, find_browser},
    emulator::Emulator,
    recording::{Frame, Recording},
    spec::{Case, Spec},
};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

/// Playing and recording share an address, so a page that shows it looks the same in both.
pub(crate) const PLAY_HOST: &str = "play.localhost";
const CASE_LIMIT: Duration = Duration::from_secs(20);
/// Stuck cases are slow, so give up on the run once this many show a systemic problem.
const STUCK_LIMIT: usize = 8;

#[derive(Clone, Copy)]
pub struct Options {
    pub workers: usize,
    pub browsers: usize,
    pub real_input: bool,
}

pub struct Failure {
    pub line: u64,
    pub error: String,
}

pub struct Outcome {
    pub case: usize,
    pub outlines: Vec<String>,
    pub failure: Option<Failure>,
    /// Mistakes that are wrong on any screen, such as a page wider than the phone.
    pub issues: std::collections::BTreeSet<String>,
    pub ms: f64,
}

/// Warm browsers, kept between runs so the next one starts at once.
pub struct Engine {
    browsers: Vec<Arc<Browser>>,
}

impl Engine {
    pub async fn launch(browsers: usize) -> Result<Self> {
        let binary = find_browser()?;
        let launches = (0..browsers.max(1)).map(|_| Browser::launch(&binary));
        Ok(Self { browsers: futures_util::future::try_join_all(launches).await? })
    }

    pub async fn close(&self) {
        for browser in &self.browsers {
            browser.close().await;
        }
    }

    pub(crate) async fn page(&self) -> Result<Page> {
        self.browsers[0].page().await
    }

    /// Results come back in case order, whatever order they ran in. `on_done` hears each one live.
    pub async fn run(
        &self, spec: &Spec, cases: Vec<Case>, options: Options,
        on_done: impl Fn(&Outcome) + Send + Sync + 'static,
    ) -> Result<Vec<Outcome>> {
        let emulator = Emulator::new(spec)?;
        let server = emulator.clone().serve(0).await?;
        let (cases, next) = (Arc::new(cases), Arc::new(AtomicUsize::new(0)));
        let (stuck, on_done) = (Arc::new(AtomicUsize::new(0)), Arc::new(on_done));
        let mut workers = tokio::task::JoinSet::new();
        for index in 0..options.workers.min(cases.len()) {
            let worker = Worker {
                host: format!("w{index}.localhost"),
                port: server.port,
                emulator: emulator.clone(),
                browser: self.browsers[index % self.browsers.len()].clone(),
                real_input: options.real_input,
                stuck: stuck.clone(),
            };
            let (cases, next, on_done) = (cases.clone(), next.clone(), on_done.clone());
            workers.spawn(async move { worker.drain(&cases, &next, &*on_done).await });
        }
        let mut outcomes = vec![];
        while let Some(result) = workers.join_next().await {
            outcomes.extend(result?.context("the run is incomplete")?);
        }
        if outcomes.len() != cases.len() {
            bail!("ran {} of {} cases", outcomes.len(), cases.len());
        }
        outcomes.sort_by_key(|o| o.case);
        Ok(outcomes)
    }

    /// Play one case and keep a picture of every step.
    pub async fn record(&self, spec: &Spec, case: &Case) -> Result<Recording> {
        let emulator = Emulator::new(spec)?;
        let server = emulator.clone().serve(0).await?;
        let worker = Worker {
            host: PLAY_HOST.into(),
            port: server.port,
            emulator: emulator.clone(),
            browser: self.browsers[0].clone(),
            real_input: false,
            stuck: Arc::default(),
        };
        emulator.reset(&worker.host, case)?;
        let mut page = worker.browser.page().await?;
        let mut progress = Progress { capture: true, ..Progress::default() };
        let run = worker.case(&mut page, case, &mut progress);
        let result = tokio::time::timeout(CASE_LIMIT, run).await;
        page.close().await;
        let failure = result.map_err(|_| anyhow!("no answer within {} s", CASE_LIMIT.as_secs()))??;
        Ok(Recording::new(spec, case.clone(), progress.frames, failure.map(|f| f.error)))
    }
}

struct Worker {
    host: String,
    port: u16,
    emulator: Arc<Emulator>,
    browser: Arc<Browser>,
    real_input: bool,
    stuck: Arc<AtomicUsize>,
}

impl Worker {
    async fn drain(
        &self, cases: &[Case], next: &AtomicUsize, on_done: &(impl Fn(&Outcome) + Sync),
    ) -> Result<Vec<Outcome>> {
        let mut page = self.browser.page().await?;
        let mut out = vec![];
        while let Some(case) = cases.get(next.fetch_add(1, Ordering::Relaxed)) {
            let started = Instant::now();
            self.emulator.reset(&self.host, case)?;
            let mut progress = Progress::default();
            let run = self.case(&mut page, case, &mut progress);
            let failure = match tokio::time::timeout(CASE_LIMIT, run).await {
                Ok(result) => result?,
                Err(_) => {
                    if self.stuck.fetch_add(1, Ordering::Relaxed) + 1 >= STUCK_LIMIT {
                        bail!("{STUCK_LIMIT} cases got no answer from the page; last: {}", case.id);
                    }
                    // The page may be stuck in a loop or crashed. Replace it.
                    std::mem::replace(&mut page, self.browser.page().await?).close().await;
                    let error = format!("no answer within {} s", CASE_LIMIT.as_secs());
                    Some(Failure { line: line(case, progress.acting), error })
                }
            };
            let ms = started.elapsed().as_secs_f64() * 1000.0;
            let outcome = Outcome {
                case: case.serial,
                outlines: progress.outlines,
                failure,
                issues: progress.issues,
                ms,
            };
            on_done(&outcome);
            out.push(outcome);
        }
        page.close().await;
        Ok(out)
    }

    async fn case(
        &self, page: &mut Page, case: &Case, progress: &mut Progress,
    ) -> Result<Option<Failure>> {
        page.resize(case.screen).await?;
        let url = format!("http://{}:{}{}", self.host, self.port, case.start);
        let answer = page.call("Page.navigate", json!({ "url": url })).await?;
        if let Some(error) = answer["errorText"].as_str() {
            bail!("cannot open {url}: {error}");
        }
        loop {
            let event = page.events.recv().await.ok_or_else(|| anyhow!("browser is gone"))?;
            if event["method"] != "Runtime.bindingCalled" {
                continue;
            }
            let payload = event["params"]["payload"].as_str().unwrap_or_default();
            let message: Value = serde_json::from_str(payload).context("driver message")?;
            if message["flow"].as_u64() != Some(case.serial as u64) {
                continue;
            }
            if message["boot"] == true {
                // A new document: the step in progress is what loaded it.
                let expression = format!(
                    "void __tunner.run({}, {}, true, {}, {})",
                    json!(case.steps), progress.acting, self.real_input, progress.capture
                );
                page.call("Runtime.evaluate", json!({ "expression": expression })).await?;
            } else if let Some(index) = message["acting"].as_u64() {
                progress.acting = index as usize;
            } else if message["step"].is_u64() {
                let found = message["issues"].as_array().into_iter().flatten();
                progress.issues.extend(found.filter_map(|i| i.as_str().map(str::to_owned)));
                progress.outlines.push(message["outline"].as_str().unwrap_or_default().to_owned());
                if progress.capture {
                    progress.frames.push(frame(page, &message).await?);
                    acknowledge(page).await;
                }
            } else if message["input"].is_object() {
                input(page, &message["input"]).await?;
                acknowledge(page).await;
            } else if let Some(index) = message["failed"].as_u64() {
                let error = message["error"].as_str().unwrap_or("failed").to_owned();
                if progress.capture {
                    progress.frames.push(frame(page, &message).await?);
                }
                return Ok(Some(Failure { line: line(case, index as usize), error }));
            } else if message["done"] == true {
                if progress.outlines.len() != case.steps.len() {
                    bail!("{}: {} of {} steps reported", case.id, progress.outlines.len(), case.steps.len());
                }
                return Ok(None);
            }
        }
    }
}

#[derive(Default)]
struct Progress {
    acting: usize,
    outlines: Vec<String>,
    issues: std::collections::BTreeSet<String>,
    capture: bool,
    frames: Vec<Frame>,
}

/// The page may have navigated away while handling the input; then there is nobody to tell.
async fn acknowledge(page: &Page) {
    let _ = page.call("Runtime.evaluate", json!({ "expression": "__tunner.ack()" })).await;
}

async fn frame(page: &Page, message: &Value) -> Result<Frame> {
    let params = json!({ "format": "jpeg", "quality": 82, "optimizeForSpeed": true });
    let mut shot = page.call("Page.captureScreenshot", params).await?;
    let Value::String(image) = shot["data"].take() else { bail!("the browser sent no picture") };
    let outline = message["outline"].as_str().unwrap_or_default().to_owned();
    Ok(Frame { image, outline, target: serde_json::from_value(message["target"].clone())? })
}

fn line(case: &Case, index: usize) -> u64 {
    case.steps.get(index).and_then(|s| s["line"].as_u64()).unwrap_or(0)
}

/// Deliver a trusted event, the same way a real mouse or keyboard would.
async fn input(page: &Page, input: &Value) -> Result<()> {
    if input["click"].is_object() {
        let (x, y) = (&input["click"]["x"], &input["click"]["y"]);
        for kind in ["mouseMoved", "mousePressed", "mouseReleased"] {
            let button = if kind == "mouseMoved" { "none" } else { "left" };
            let params = json!({ "type": kind, "x": x, "y": y, "button": button, "clickCount": 1 });
            page.call("Input.dispatchMouseEvent", params).await?;
        }
    } else if let Some(text) = input["text"].as_str() {
        page.call("Input.insertText", json!({ "text": text })).await?;
    } else if let Some(key) = input["key"].as_str() {
        press(page, key, false).await?;
    }
    Ok(())
}

pub(crate) async fn press(page: &Page, key: &str, shift: bool) -> Result<()> {
    let (code, text) = match key {
        "Enter" => (13, "\r"),
        "Escape" => (27, ""),
        "Tab" => (9, ""),
        "Backspace" => (8, ""),
        "Space" => (32, " "),
        "ArrowLeft" => (37, ""),
        "ArrowUp" => (38, ""),
        "ArrowRight" => (39, ""),
        "ArrowDown" => (40, ""),
        _ => bail!("press: unknown key `{key}`"),
    };
    let name = if key == "Space" { " " } else { key };
    let mut params = json!({
        "type": if text.is_empty() { "rawKeyDown" } else { "keyDown" },
        "key": name, "code": key, "windowsVirtualKeyCode": code, "text": text,
        "modifiers": if shift { 8 } else { 0 },
    });
    page.call("Input.dispatchKeyEvent", params.clone()).await?;
    params["type"] = json!("keyUp");
    params["text"] = json!("");
    page.call("Input.dispatchKeyEvent", params).await?;
    Ok(())
}
