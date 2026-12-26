//! Tunner: play UI flows and share the ones that fail.
mod recorder;
mod state;
mod view;
mod work;

use rune::{App, AppSpec, Chrome, Key, KeyEvent, Tx};
use state::State;

fn on_key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if s.recorder.is_some() {
        return false;
    }
    if event.is_command('n') {
        s.record_new();
        tx.focus_when_shown("live", false);
    } else if event.is_command('r') {
        s.run_all();
    } else if event.is_command('o') {
        State::choose_flow(tx);
    } else if event.is_command('s') {
        s.share(tx);
    } else {
        match &event.key {
            Key::Text(t) if t == " " => s.toggle_play(),
            Key::Left => s.go(s.step.saturating_sub(1), tx),
            Key::Right => s.go(s.step + 1, tx),
            Key::Up => s.move_selection(-1, tx),
            Key::Down => s.move_selection(1, tx),
            _ => return false,
        }
    }
    true
}

/// Block until background work is done, so a snapshot shows real results.
fn settle(s: &mut State) {
    while s.running.is_some() || s.waiting {
        match s.worker.wait() {
            Some(news) => s.apply(news),
            None => break,
        }
    }
    if let Some(played) = &s.played {
        for image in &played.images {
            let _ = image.wait();
        }
    }
    s.playing = false;
}

fn ran(s: &mut State) {
    let project = std::env::var("TUNNER_PROJECT").unwrap_or_else(|_| "demo".into());
    s.open(project.as_ref());
    settle(s);
}

fn running(s: &mut State) {
    s.open("demo".as_ref());
    while s.running.is_some_and(|(done, _)| done < 300) {
        match s.worker.wait() {
            Some(news) => s.apply(news),
            None => break,
        }
    }
}

fn playing(s: &mut State) {
    ran(s);
    let wanted = s.cases.iter().position(|c| c.id.starts_with("create a project [typical team"));
    s.select(wanted.unwrap_or(0));
    settle(s);
    s.seek(2);
}

fn shared(s: &mut State) {
    ran(s);
    if let Some(played) = &s.played {
        let path = std::env::temp_dir().join(played.recording.file_name());
        if played.recording.save(&path).is_ok() {
            s.open(&path);
            let _ = std::fs::remove_file(path);
        }
    }
    settle(s);
}

/// A new flow on the demo, before anything is done. `--script` can take it from here.
fn recording(s: &mut State) {
    ran(s);
    let wanted = s.cases.iter().position(|c| c.id.starts_with("browse projects [messy team owner"));
    s.select(wanted.unwrap_or(0));
    settle(s);
    s.record_new();
    recorder::settle(s);
}

fn main() {
    rune::prewarm_gpu();
    let spec = AppSpec {
        min_size: Some((960.0, 560.0)),
        scenes: &[("welcome", |_: &mut State| {}), ("running", running), ("ran", ran), ("playing", playing), ("shared", shared),
            ("recording", recording)],
        setup: Some(State::setup),
        poll: Some(|s: &mut State, _, tx: &mut Tx| s.poll(tx)),
        on_key: Some(on_key),
        ..AppSpec::new("Tunner", (1440.0, 900.0), State::new, view::view)
    };
    App::new(spec)
        .chrome(Chrome { full_size_content: true, traffic_lights: Some((16.0, 24.0)), drag_regions: true })
        .on_open_files(|s: &mut State, files, _| {
            if let Some(path) = files.first() {
                s.open(path);
            }
        })
        .run();
}
