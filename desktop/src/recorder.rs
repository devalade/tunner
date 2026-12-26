//! Recording a new flow: the page is live in the window, and what you do becomes steps.
use crate::{state::State, work::Job};
use anyhow::Result;
use base64::{Engine as _, prelude::BASE64_STANDARD};
use std::{cell::Cell, time::Duration};
use rune::{Drag, Image, ImageCache, Key, KeyEvent, Phase, TextEdit, Tx};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tunner::{draft::Draft, live::{Act, LiveNews}, spec::{Dims, Spec}};

pub struct Recorder {
    pub id: u64,
    pub draft: Draft,
    pub dims: Dims,
    pub start: TextEdit,
    pub name: TextEdit,
    /// Run the flow in every combination, not only the recorded one.
    pub everywhere: bool,
    /// The next click checks something instead of using it.
    pub checking: bool,
    pub aim: Option<[f32; 4]>,
    pub notice: Option<String>,
    pub screen: [f32; 2],
    /// The last decoded picture and the ones still being decoded.
    images: Vec<Image>,
    /// Something was sent to the page since the last look. Scripted runs wait on it.
    pub busy: Cell<bool>,
    acts: UnboundedSender<Act>,
}

impl Recorder {
    pub fn act(&self, act: Act) {
        // The page may be gone; its notice already says so.
        self.busy.set(true);
        let _ = self.acts.send(act);
    }

    pub fn shown(&self) -> Option<&Image> {
        self.images.iter().rev().find(|i| i.is_ready())
    }

    pub fn hear(&mut self, news: LiveNews, cache: &ImageCache) {
        match news {
            LiveNews::Picture(image) => {
                if let Some(ready) = self.images.iter().rposition(Image::is_ready) {
                    self.images.drain(..ready);
                }
                self.images.push(cache.load(BASE64_STANDARD.decode(image).unwrap_or_default()));
            }
            LiveNews::Step(step) => {
                self.draft.add(&step);
                self.notice = None;
                if matches!(step["do"].as_str(), Some("see" | "value")) {
                    self.checking = false;
                    self.aim = None;
                }
            }
            LiveNews::Notice(text) => self.notice = Some(text),
            LiveNews::Aim(aim) => self.aim = aim.filter(|_| self.checking),
        }
    }

    /// Something was done beyond opening the page.
    pub fn begun(&self) -> bool {
        self.draft.steps.len() > 1
    }

    pub fn toggle_checking(&mut self) {
        self.checking = !self.checking;
        self.aim = None;
    }

    /// A point on the drawn page, in the page's own pixels.
    fn point(&self, x: f32, y: f32, w: f32, h: f32) -> (f32, f32) {
        let [width, height] = self.screen;
        ((x / w * width).clamp(0.0, width - 1.0), (y / h * height).clamp(0.0, height - 1.0))
    }

    pub fn drag(&mut self, drag: &Drag) {
        let (x, y) = self.point(drag.x, drag.y, drag.w, drag.h);
        if self.checking {
            if drag.phase == Phase::Up {
                self.act(Act::Check { x, y });
            }
            return;
        }
        self.act(match drag.phase {
            Phase::Down => Act::Down { x, y, clicks: drag.clicks },
            Phase::Move => Act::Move { x, y, held: true },
            Phase::Up => Act::Up { x, y, clicks: drag.clicks },
        });
    }

    pub fn hover(&self, x: f32, y: f32, w: f32, h: f32) {
        let (x, y) = self.point(x, y, w, h);
        self.act(if self.checking { Act::Aim { x, y } } else { Act::Move { x, y, held: false } });
    }

    pub fn wheel(&self, at: [f32; 4], dx: f32, dy: f32) {
        let (x, y) = self.point(at[0], at[1], at[2], at[3]);
        let scale = self.screen[0] / at[2];
        // The window says where content goes, the page how far it scrolls: opposite signs.
        self.act(Act::Wheel { x, y, dx: -dx * scale, dy: -dy * scale });
    }
}

/// Keys go to the page while it has the focus. Returns whether the page took it.
pub fn key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(recorder) = &mut s.recorder else { return false };
    if recorder.checking {
        if event.key == Key::Escape {
            recorder.toggle_checking();
        }
        return event.key == Key::Escape;
    }
    if event.is_command('v') {
        tx.read_clipboard(|s: &mut State, content, _| {
            if let Some(recorder) = s.recorder.as_ref().filter(|_| !content.text().is_empty()) {
                recorder.act(Act::Text(content.text().to_owned()));
            }
        });
        return true;
    }
    if event.is_command('a') {
        recorder.act(Act::SelectAll);
        return true;
    }
    let shift = event.mods.shift;
    let named = |name| Act::Key { name, shift };
    recorder.act(match &event.key {
        Key::Text(text) if text == " " => named("Space"),
        Key::Text(text) => Act::Text(text.clone()),
        Key::Enter => named("Enter"),
        Key::Backspace => named("Backspace"),
        Key::Escape => named("Escape"),
        Key::Tab => named("Tab"),
        Key::Left => named("ArrowLeft"),
        Key::Right => named("ArrowRight"),
        Key::Up => named("ArrowUp"),
        Key::Down => named("ArrowDown"),
        _ => return false,
    });
    true
}

impl State {
    /// Start recording in the combination on screen, or the first one there is.
    pub fn record_new(&mut self) {
        if self.project.is_none() || self.recorder.is_some() {
            return;
        }
        let case = self.selected.and_then(|i| self.cases.get(i)).or_else(|| self.cases.first());
        let first = || self.matrix.iter().filter_map(|(k, v)| Some((k.clone(), v.first()?.clone()))).collect();
        let dims = case.map_or_else(first, |c| c.dims.clone());
        let start = case.map_or("/", |c| c.start.as_str()).to_owned();
        self.playing = false;
        self.shared = None;
        self.note = None;
        self.recorder = Some(Recorder {
            id: 0,
            draft: Draft::new(&start),
            dims,
            start: TextEdit::new(&start),
            name: TextEdit::new(""),
            everywhere: self.matrix.is_empty(),
            checking: false,
            aim: None,
            notice: None,
            screen: [1280.0, 800.0],
            images: vec![],
            busy: Cell::new(false),
            acts: unbounded_channel().0,
        });
        self.start_over();
    }

    /// Open the start page fresh and forget the steps so far.
    pub fn start_over(&mut self) {
        let id = self.next_ticket();
        let Some(recorder) = &mut self.recorder else { return };
        let start = recorder.start.text.trim().to_owned();
        let start = if start.starts_with('/') { start } else { format!("/{start}") };
        let screen = self.cases.iter().find(|c| c.dims.get("screen") == recorder.dims.get("screen")).map(|c| c.screen);
        let (acts, inbox) = unbounded_channel();
        recorder.id = id;
        recorder.draft = Draft::new(&start);
        recorder.acts = acts;
        recorder.images.clear();
        recorder.screen = screen.unwrap_or([1280, 800]).map(|n| n as f32);
        recorder.notice = None;
        recorder.checking = false;
        recorder.aim = None;
        self.worker.send(Job::Live { id, dims: recorder.dims.clone(), start, acts: inbox });
    }

    pub fn record_as(&mut self, name: &str, value: &str) {
        if let Some(recorder) = &mut self.recorder {
            recorder.dims.insert(name.to_owned(), value.to_owned());
            self.start_over();
        }
    }

    pub fn cancel_recording(&mut self) {
        self.recorder = None;
    }

    /// Write the flow into the project, then run everything so it is played at once.
    pub fn save_recording(&mut self) -> Result<()> {
        let (Some(recorder), Some(project)) = (&self.recorder, &self.project) else { return Ok(()) };
        let spec = Spec::load(project)?;
        let name = recorder.name.text.trim().to_owned();
        recorder.draft.save(&spec, &name, (!recorder.everywhere).then_some(&recorder.dims))?;
        self.recorder = None;
        self.search = TextEdit::new("");
        self.wanted = Some(name);
        self.worker.send(Job::Load(project.clone()));
        self.run_all();
        Ok(())
    }
}

/// Let the live page react and draw. Only for snapshots.
pub fn settle(s: &mut State) {
    if let Some(recorder) = &s.recorder {
        recorder.busy.set(false);
    }
    let mut still = 0;
    // A blinking caret redraws twice a second, so stop at some point even if it is not still.
    for _ in 0..40 {
        if still == 6 {
            break;
        }
        still += 1;
        std::thread::sleep(Duration::from_millis(50));
        while let Some(news) = s.worker.take() {
            s.apply(news);
            still = 0;
        }
    }
    if let Some(image) = s.recorder.as_ref().and_then(|r| r.images.last()) {
        let _ = image.wait();
    }
}
