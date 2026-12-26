use crate::{recorder::Recorder, work::{Job, News, Verdict, Worker}};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use rune::{FileDialogOptions, Image, ImageCache, TextEdit, Tx, Waker};
use std::{collections::BTreeMap, path::{Path, PathBuf}, sync::Arc, time::Duration};
use tunner::{recording::{self, Recording}, spec::Case};

/// How long each step stays on screen while playing.
const STEP: Duration = Duration::from_millis(650);

pub struct Played {
    pub recording: Arc<Recording>,
    pub images: Vec<Image>,
    pub ms: u128,
}

/// A flow and every combination it runs in.
pub struct Flow {
    pub name: String,
    pub cases: Vec<usize>,
}

pub struct State {
    pub worker: Worker,
    pub cache: ImageCache,
    pub project: Option<PathBuf>,
    pub cases: Vec<Case>,
    pub verdicts: Vec<Verdict>,
    pub flows: Vec<Flow>,
    pub search: TextEdit,
    pub selected: Option<usize>,
    /// A flow someone sent us. While set, it is what the stage shows.
    pub shared: Option<(String, Arc<Recording>)>,
    /// The shared flow was run again on this machine's app.
    pub reran: bool,
    pub played: Option<Played>,
    pub step: usize,
    pub playing: bool,
    pub waiting: bool,
    pub running: Option<(usize, usize)>,
    pub seconds: Option<f64>,
    pub note: Option<String>,
    pub stage: [f32; 4],
    /// Every value of every dimension, also those no flow uses.
    pub matrix: BTreeMap<String, Vec<String>>,
    /// While set, the window is for recording a new flow.
    pub recorder: Option<Recorder>,
    /// A flow to show as soon as the project has been read again.
    pub wanted: Option<String>,
    ticket: u64,
}

impl State {
    pub fn new() -> Self {
        Self {
            worker: Worker::start(),
            cache: ImageCache::new(Arc::new(|| {})),
            project: None,
            cases: vec![],
            verdicts: vec![],
            flows: vec![],
            search: TextEdit::new(""),
            selected: None,
            shared: None,
            reran: false,
            played: None,
            step: 0,
            playing: false,
            waiting: false,
            running: None,
            seconds: None,
            note: None,
            stage: [0.0; 4],
            matrix: BTreeMap::new(),
            recorder: None,
            wanted: None,
            ticket: 0,
        }
    }

    pub fn setup(&mut self, waker: Waker) {
        self.worker.set_waker(waker.clone());
        self.cache = ImageCache::new(waker);
        for arg in rune::extra_args() {
            self.open(Path::new(&arg));
        }
    }

    /// Open a project folder or a shared flow.
    pub fn open(&mut self, path: &Path) {
        self.note = None;
        self.recorder = None;
        if path.is_dir() {
            self.project = Some(path.to_owned());
            self.selected = None;
            self.verdicts.clear();
            self.wanted = None;
            self.seconds = None;
            // A dev may open a shared flow first and then the project to run it on.
            if self.shared.is_none() {
                self.played = None;
            }
            self.worker.send(Job::Load(path.to_owned()));
            self.run_all();
            return;
        }
        match Recording::open(path) {
            Ok(recording) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let recording = Arc::new(recording);
                self.ticket += 1;
                self.waiting = false;
                self.shared = Some((name, recording.clone()));
                self.reran = false;
                self.show(recording, 0);
            }
            Err(e) => self.note = Some(format!("{e:#}")),
        }
    }

    pub fn run_all(&mut self) {
        if self.project.is_some() && self.running.is_none() {
            self.running = Some((0, 0));
            self.note = None;
            self.worker.send(Job::RunAll);
        }
    }

    pub fn select(&mut self, index: usize) {
        let Some(case) = self.cases.get(index) else { return };
        let case = Box::new(case.clone());
        self.selected = Some(index);
        self.shared = None;
        self.request(case, None);
    }

    /// Run the shared flow against the app on this machine.
    pub fn rerun_shared(&mut self) {
        if let Some((_, recording)) = &self.shared {
            let recording = recording.clone();
            self.request(Box::new(recording.case.clone()), Some(recording));
        }
    }

    fn request(&mut self, case: Box<Case>, shared: Option<Arc<Recording>>) {
        self.ticket += 1;
        self.waiting = true;
        self.playing = false;
        self.note = None;
        self.worker.send(Job::Play { ticket: self.ticket, case, shared });
    }

    fn show(&mut self, recording: Arc<Recording>, ms: u128) {
        let decode = |f: &recording::Frame| BASE64_STANDARD.decode(&f.image).unwrap_or_default();
        let images = recording.frames.iter().map(|f| self.cache.load(decode(f))).collect::<Vec<_>>();
        let failed = recording.error.is_some();
        self.step = if failed { images.len().saturating_sub(1) } else { 0 };
        self.played = Some(Played { recording, images, ms });
        self.playing = false;
        if !failed {
            self.toggle_play();
        }
    }

    pub fn last_step(&self) -> usize {
        self.played.as_ref().map_or(0, |p| p.images.len().saturating_sub(1))
    }

    pub fn seek(&mut self, step: usize) {
        self.step = step.min(self.last_step());
        self.playing = false;
    }

    /// Go to a step and bring it into view.
    pub fn go(&mut self, step: usize, tx: &mut Tx) {
        self.seek(step);
        self.reveal(tx);
    }

    fn reveal(&self, tx: &mut Tx) {
        tx.scroll_into_view(format!("seek-{}", self.step));
        tx.scroll_into_view(format!("step-{}", self.step));
    }

    pub fn toggle_play(&mut self) {
        if self.played.is_none() {
            return;
        }
        self.playing = !self.playing;
        if self.playing {
            if self.step == self.last_step() {
                self.step = 0;
            }
            self.tick();
        }
    }

    pub fn next_ticket(&mut self) -> u64 {
        self.ticket += 1;
        self.ticket
    }

    fn tick(&mut self) {
        self.ticket += 1;
        self.worker.send(Job::Tick { ticket: self.ticket, after: STEP });
    }

    /// How bad a result is. Zero needs no attention.
    pub fn severity(&self, case: usize) -> u8 {
        match self.verdicts.get(case) {
            Some(Verdict::Failed(_)) => 3,
            Some(Verdict::Changed(_)) => 2,
            Some(Verdict::Noted(_)) => 1,
            _ => 0,
        }
    }

    /// The worst result among a flow's combinations.
    pub fn worst(&self, flow: &Flow) -> u8 {
        flow.cases.iter().map(|&i| self.severity(i)).max().unwrap_or(0)
    }

    fn finds(&self, case: usize) -> bool {
        let id = self.cases[case].id.to_lowercase();
        self.search.text.to_lowercase().split_whitespace().all(|word| id.contains(word))
    }

    /// Flows that match the search, the ones that need a look first.
    pub fn listed(&self) -> Vec<usize> {
        let mut list: Vec<_> =
            (0..self.flows.len()).filter(|&f| self.flows[f].cases.iter().any(|&c| self.finds(c))).collect();
        list.sort_by_key(|&f| std::cmp::Reverse(self.worst(&self.flows[f])));
        list
    }

    pub fn problems(&self) -> usize {
        self.flows.iter().filter(|f| self.worst(f) > 0).count()
    }

    pub fn current_flow(&self) -> Option<usize> {
        let case = self.selected?;
        self.flows.iter().position(|f| f.cases.contains(&case))
    }

    /// Show a flow in its worst combination, among those the search asks for.
    pub fn select_flow(&mut self, flow: usize) {
        let Some(flow) = self.flows.get(flow) else { return };
        let found = flow.cases.iter().copied().filter(|&c| self.finds(c));
        if let Some(case) = found.min_by_key(|&c| (std::cmp::Reverse(self.severity(c)), c)) {
            self.select(case);
        }
    }

    /// The case to show when `name` becomes `value`: the one that keeps most of the other choices.
    pub fn with_choice(&self, name: &str, value: &str) -> Option<usize> {
        let now = &self.cases.get(self.selected?)?.dims;
        let flow = &self.flows[self.current_flow()?];
        let fits = flow.cases.iter().copied().filter(|&c| self.cases[c].dims.get(name).is_some_and(|v| v == value));
        fits.max_by_key(|&c| {
            let same = self.cases[c].dims.iter().filter(|(k, v)| now.get(*k) == Some(*v)).count();
            (same, std::cmp::Reverse(c))
        })
    }

    pub fn move_selection(&mut self, by: isize, tx: &mut Tx) {
        let list = self.listed();
        let at = self.current_flow().and_then(|f| list.iter().position(|&i| i == f));
        let next = at.map_or(0, |at| at.saturating_add_signed(by).min(list.len().saturating_sub(1)));
        if let Some(&flow) = list.get(next) {
            self.select_flow(flow);
            tx.scroll_into_view(format!("flow-{flow}"));
        }
    }

    pub fn share(&mut self, tx: &mut Tx) {
        let Some(played) = &self.played else { return };
        let recording = played.recording.clone();
        let options = FileDialogOptions {
            title: "Share flow".into(),
            file_name: Some(recording.file_name()),
            filters: vec![("Tunner flow".into(), vec![recording::EXTENSION.into()])],
            ..FileDialogOptions::default()
        };
        tx.save_file(options, move |s: &mut Self, answer, _| match answer {
            Ok(Some(path)) => {
                s.note = Some(match recording.save(&path) {
                    Ok(()) => format!("Saved {}", path.file_name().unwrap_or_default().to_string_lossy()),
                    Err(e) => format!("{e:#}"),
                });
            }
            Ok(None) => {}
            Err(e) => s.note = Some(e.to_string()),
        });
    }

    pub fn choose_project(tx: &mut Tx) {
        let options = FileDialogOptions { title: "Open project".into(), ..FileDialogOptions::default() };
        tx.open_folder(options, |s: &mut Self, answer, _| {
            if let Ok(Some(path)) = answer {
                s.open(&path);
            }
        });
    }

    pub fn choose_flow(tx: &mut Tx) {
        let options = FileDialogOptions {
            title: "Open shared flow".into(),
            filters: vec![("Tunner flow".into(), vec![recording::EXTENSION.into()])],
            ..FileDialogOptions::default()
        };
        tx.open_file(options, |s: &mut Self, answer, _| {
            if let Ok(Some(path)) = answer {
                s.open(&path);
            }
        });
    }

    /// Apply finished background work. Returns whether anything visible changed.
    pub fn poll(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        // Scripted time does not wait for a real browser, so wait here.
        if cfg!(feature = "tooling") && self.recorder.as_ref().is_some_and(|r| r.busy.get()) {
            crate::recorder::settle(self);
            changed = true;
        }
        while let Some(news) = self.worker.take() {
            self.apply(news);
            changed = true;
        }
        if changed && self.played.is_some() && self.recorder.is_none() {
            self.reveal(tx);
        }
        changed
    }

    pub fn apply(&mut self, news: News) {
        match news {
            News::Loaded(cases, matrix) => {
                self.matrix = matrix;
                let selected = self.selected.and_then(|i| self.cases.get(i)).map(|c| c.id.clone());
                self.selected = selected.and_then(|id| cases.iter().position(|c| c.id == id));
                if cases.len() != self.verdicts.len() {
                    self.verdicts = vec![Verdict::Untested; cases.len()];
                }
                self.flows.clear();
                for (i, case) in cases.iter().enumerate() {
                    match self.flows.iter_mut().find(|f| f.name == case.flow()) {
                        Some(flow) => flow.cases.push(i),
                        None => self.flows.push(Flow { name: case.flow().to_owned(), cases: vec![i] }),
                    }
                }
                self.cases = cases;
                if let Some(name) = self.wanted.take() {
                    match self.flows.iter().find(|f| f.name == name).map(|f| f.cases[0]) {
                        Some(case) => self.select(case),
                        None => self.wanted = Some(name),
                    }
                }
            }
            News::Live { id, news } => {
                if let Some(recorder) = self.recorder.as_mut().filter(|r| r.id == id) {
                    recorder.hear(news, &self.cache);
                }
            }
            News::LiveEnded { id, problem } => {
                if let Some(recorder) = self.recorder.as_mut().filter(|r| r.id == id) {
                    recorder.notice = Some(problem);
                }
            }
            News::Progress(done, failed) => {
                if self.running.is_some() {
                    self.running = Some((done, failed));
                }
            }
            // A flow was added while this run was going, so its results belong to the old list.
            News::Finished { verdicts, .. } if verdicts.len() != self.cases.len() => {
                self.running = None;
                self.run_all();
            }
            News::Finished { verdicts, seconds } => {
                self.verdicts = verdicts;
                self.seconds = Some(seconds);
                self.running = None;
                if self.selected.is_none() && self.shared.is_none() && self.recorder.is_none() {
                    if let Some(&first) = self.listed().first() {
                        self.select_flow(first);
                    }
                }
            }
            News::Played { ticket, result, ms } if ticket == self.ticket => {
                self.waiting = false;
                match result {
                    Ok(recording) => {
                        self.reran = self.shared.is_some();
                        self.show(Arc::new(recording), ms);
                    }
                    Err(e) => self.note = Some(format!("{e:#}")),
                }
            }
            News::Tick(ticket) if ticket == self.ticket && self.playing => {
                if self.step < self.last_step() {
                    self.step += 1;
                }
                self.playing = self.step < self.last_step();
                if self.playing {
                    self.tick();
                }
            }
            News::Played { .. } | News::Tick(_) => {}
            News::Problem(text) => {
                self.running = None;
                self.note = Some(text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait_until(s: &mut State, done: impl Fn(&State) -> bool) {
        while !done(s) {
            let news = s.worker.wait().expect("the worker answers");
            s.apply(news);
        }
    }

    /// Record a click on a copy of the demo, save it, and see it play.
    #[test]
    fn a_recorded_flow_is_saved_and_played() {
        let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../demo");
        let dir = std::env::temp_dir().join(format!("tunner-record-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("flows")).unwrap();
        let config = std::fs::read_to_string(demo.join("tunner.yaml")).unwrap();
        let absolute = |path: &str| demo.join(path).canonicalize().unwrap().display().to_string();
        let config = config.replace("dist: dist", &format!("dist: {}", absolute("dist")))
            .replace("data/", &format!("{}/", absolute("data")));
        std::fs::write(dir.join("tunner.yaml"), config).unwrap();
        std::fs::copy(demo.join("flows/workspace.yaml"), dir.join("flows/workspace.yaml")).unwrap();

        let mut s = State::new();
        s.open(&dir);
        finish(&mut s);
        s.record_new();
        let recorder = s.recorder.as_mut().unwrap();
        recorder.start = TextEdit::new("/projects");
        recorder.dims = [("data", "typical"), ("plan", "team"), ("role", "owner")].map(|(k, v)| (k.into(), v.into())).into();
        s.start_over();
        wait_until(&mut s, |s| s.recorder.as_ref().unwrap().shown().is_some());
        s.recorder.as_ref().unwrap().act(tunner::live::Act::Key { name: "Tab", shift: false });
        wait_until(&mut s, |s| s.recorder.as_ref().unwrap().draft.steps.len() > 1);
        assert_eq!(s.save_recording().unwrap_err().to_string(), "Give the flow a name first");
        s.recorder.as_mut().unwrap().name = TextEdit::new("Tab around");
        s.save_recording().unwrap();
        assert!(s.recorder.is_none());
        wait_until(&mut s, |s| s.current_flow().is_some_and(|f| s.flows[f].name == "Tab around"));
        finish(&mut s);
        std::fs::remove_dir_all(&dir).unwrap();
        let played = s.played.as_ref().unwrap();
        assert_eq!((played.recording.case.flow(), &played.recording.error), ("Tab around", &None));
        assert_eq!(s.flows.iter().find(|f| f.name == "Tab around").unwrap().cases.len(), 1);
    }

    fn finish(s: &mut State) {
        while s.running.is_some() || s.waiting {
            let news = s.worker.wait().expect("the worker answers");
            s.apply(news);
        }
    }

    #[test]
    fn a_choice_keeps_the_other_choices() {
        let mut s = State::new();
        s.open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../demo"));
        finish(&mut s);
        assert_eq!(s.flows.iter().map(|f| f.cases.len()).sum::<usize>(), s.cases.len());
        s.select_flow(0);
        let before = s.cases[s.selected.unwrap()].dims.clone();
        let other = s.flows[0].cases.iter().map(|&c| &s.cases[c].dims["role"]).find(|r| **r != before["role"]);
        let next = s.with_choice("role", other.unwrap()).unwrap();
        assert_eq!(&s.cases[next].dims["role"], other.unwrap());
        assert_eq!((&s.cases[next].dims["plan"], &s.cases[next].dims["data"]), (&before["plan"], &before["data"]));
    }

    #[test]
    fn a_shared_flow_survives_opening_the_project_and_runs_on_it() {
        let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../demo");
        let mut sender = State::new();
        sender.open(&demo);
        finish(&mut sender);
        sender.select(0);
        finish(&mut sender);
        let sent = sender.played.as_ref().expect("the flow played").recording.clone();
        let file = std::env::temp_dir().join(format!("tunner-test-{}.tunner", std::process::id()));
        sent.save(&file).unwrap();

        let mut dev = State::new();
        dev.open(&file);
        std::fs::remove_file(&file).unwrap();
        dev.open(&demo);
        finish(&mut dev);
        assert!(dev.shared.is_some() && dev.played.is_some());
        dev.rerun_shared();
        finish(&mut dev);
        assert!(dev.reran && dev.note.is_none());
        assert_eq!(dev.played.unwrap().recording.case.id, sent.case.id);
    }
}
