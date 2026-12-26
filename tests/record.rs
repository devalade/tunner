//! Uses the demo with a real mouse and keyboard, the way its flows say, and checks that the
//! recorder writes the same flows down and that they pass when played.
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tokio::sync::mpsc;
use tunner::{
    draft::Draft,
    live::{Act, LiveNews},
    runner::Engine,
    spec::{Case, Spec},
};

/// Steps a person performs, one field at a time. Checks are left out.
fn actions(case: &Case) -> Vec<Value> {
    let mut out = vec![];
    for (i, step) in case.steps.iter().enumerate() {
        match step["do"].as_str().unwrap() {
            action @ ("fill" | "select") => {
                for (field, value) in step["arg"].as_object().unwrap() {
                    let text = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
                    out.push(json!({ "do": action, "arg": { field: text }, "line": 0 }));
                }
            }
            // Nobody can jump to another address from inside the page.
            "open" if i > 0 => break,
            "open" | "click" | "press" => out.push(step.clone()),
            _ => {}
        }
    }
    out
}

/// The options of the demo's lists, in order, to know where each one is drawn.
fn option(text: &str) -> f32 {
    let lists = [["All", "Active", "Paused", "Done"].as_slice(), &["Admin", "Member", "Viewer"]];
    let at = lists.iter().find_map(|l| l.iter().position(|o| o.eq_ignore_ascii_case(text)));
    at.unwrap_or_else(|| panic!("where is option {text}?")) as f32
}

async fn roundtrip(engine: &Engine, spec: &Spec, case: &Case) -> Result<(), String> {
    let steps = actions(case);
    let plain = Case { steps: steps.clone(), ..case.clone() };
    let played = engine.record(spec, &plain).await.map_err(|e| e.to_string())?;
    if let Some(error) = played.error {
        return Err(format!("the original does not play: {error}"));
    }
    let (acts, inbox) = mpsc::unbounded_channel();
    let (send, mut news) = mpsc::unbounded_channel();
    let person = async {
        let mut draft = Draft::new(&case.start);
        let mut notices = vec![];
        // Pictures stop once the page is still.
        let mut listen = async |draft: &mut Draft| {
            while let Ok(Some(item)) = tokio::time::timeout(Duration::from_millis(250), news.recv()).await {
                match item {
                    LiveNews::Step(step) => draft.add(&step),
                    LiveNews::Notice(text) => notices.push(text),
                    _ => {}
                }
            }
        };
        tokio::time::sleep(Duration::from_millis(400)).await;
        listen(&mut draft).await;
        for (step, frame) in steps.iter().zip(&played.frames).skip(1) {
            let [x, y, w, h] = frame.target.unwrap_or_default();
            let [width, height] = case.screen.map(|n| n as f32);
            let (x, y) = ((x + w / 2.0) * width, (y + h / 2.0) * height);
            let click = |x, y| {
                acts.send(Act::Down { x, y, clicks: 1 }).unwrap();
                acts.send(Act::Up { x, y, clicks: 1 }).unwrap();
            };
            match step["do"].as_str().unwrap() {
                "click" => click(x, y),
                "press" => {
                    let name = if step["arg"] == "Enter" { "Enter" } else { "Escape" };
                    acts.send(Act::Key { name, shift: false }).unwrap();
                }
                action => {
                    let text = step["arg"].as_object().unwrap().values().next().unwrap().as_str().unwrap();
                    click(x, y);
                    if action == "fill" {
                        acts.send(Act::SelectAll).unwrap();
                        if text.is_empty() {
                            acts.send(Act::Key { name: "Backspace", shift: false }).unwrap();
                        }
                        text.chars().for_each(|c| acts.send(Act::Text(c.to_string())).unwrap());
                    } else {
                        let bottom = y + h * height / 2.0;
                        click(x, bottom + 8.0 + 14.5 + option(text) * 29.0);
                    }
                }
            }
            listen(&mut draft).await;
        }
        drop(acts);
        (draft, notices)
    };
    let live = engine.live(spec, &case.dims, &case.start, inbox, move |item| drop(send.send(item)));
    let (result, (draft, notices)) = tokio::join!(live, person);
    result.map_err(|e| e.to_string())?;
    let said = |steps: &[Value]| steps.iter().map(tunner::spec::describe).collect::<Vec<_>>();
    let (wanted, got) = (said(&steps), said(&draft.steps));
    if !notices.is_empty() {
        return Err(format!("notices: {notices:?}"));
    }
    if wanted == got {
        return Ok(());
    }
    // Another name for the same thing is fine, as long as it plays.
    let again = Case { steps: draft.steps.iter().map(|s| json!({ "do": s["do"], "arg": s["arg"], "line": 0 })).collect(), ..case.clone() };
    let again = engine.record(spec, &again).await.map_err(|e| e.to_string())?;
    let same_end = again.frames.last().map(|f| &f.outline) == played.frames.last().map(|f| &f.outline);
    if wanted.len() == got.len() && again.error.is_none() && same_end {
        println!("{}: written differently\n  {wanted:?}\n  {got:?}", case.id);
        return Ok(());
    }
    Err(format!("wanted {wanted:#?}\ngot {got:#?}\nplays: {:?}, same end: {same_end}", again.error))
}

#[tokio::test(flavor = "multi_thread")]
async fn using_the_demo_writes_its_flows_down() {
    let project = std::env::var("TUNNER_PROJECT").unwrap_or_else(|_| "demo".into());
    let mut spec = Spec::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join(project)).unwrap();
    // Tall enough that nothing needs scrolling: the pointer goes where the played flow pointed.
    spec.app.screens.insert("tall".into(), [1280, 2400]);
    for case in &mut spec.cases {
        case.dims.insert("screen".into(), "tall".into());
        case.screen = [1280, 2400];
    }
    let engine = Engine::launch(1).await.unwrap();
    // One combination of each flow. Flows with planned faults have a world of their own.
    let mut cases: Vec<&Case> = vec![];
    for case in &spec.cases {
        if case.faults.is_empty() && !cases.iter().any(|c| c.flow() == case.flow()) {
            cases.push(case);
        }
    }
    let runs = cases.iter().map(|case| async { (case.id.clone(), roundtrip(&engine, &spec, case).await) });
    // A person uses one page at a time; more than a few at once would only slow each other down.
    let results: Vec<_> = futures_util::stream::iter(runs).buffer_unordered(6).collect().await;
    engine.close().await;
    let bad: Vec<_> = results.iter().filter_map(|(id, r)| r.as_ref().err().map(|e| format!("{id}: {e}"))).collect();
    assert!(bad.is_empty(), "{} of {} flows\n{}", bad.len(), results.len(), bad.join("\n\n"));
}
