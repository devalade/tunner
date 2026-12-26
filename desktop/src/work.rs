//! Everything slow happens here, off the window's thread.
use anyhow::Result;
use rune::Waker;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};
use tokio::sync::{OnceCell, mpsc as queue};
use tunner::{
    baseline::Baseline,
    live::{Act, LiveNews},
    recording::Recording,
    runner::{Engine, Options},
    spec::{Case, Dims, Spec},
};

pub enum Job {
    Load(PathBuf),
    RunAll,
    /// Play a case from the project, or a shared one with the data it came with.
    Play { ticket: u64, case: Box<Case>, shared: Option<Arc<Recording>> },
    Tick { ticket: u64, after: Duration },
    /// Open a page to use by hand. It closes when the sender of `acts` is dropped.
    Live { id: u64, dims: Dims, start: String, acts: queue::UnboundedReceiver<Act> },
}

#[derive(Clone, PartialEq)]
pub enum Verdict {
    Untested,
    Passed,
    Failed(String),
    Changed(String),
    /// Passed, with something wrong on the screen itself.
    Noted(String),
}

pub enum News {
    /// The cases, and every value of every dimension.
    Loaded(Vec<Case>, BTreeMap<String, Vec<String>>),
    /// Cases finished so far, and how many failed.
    Progress(usize, usize),
    Finished { verdicts: Vec<Verdict>, seconds: f64 },
    Played { ticket: u64, result: Result<Recording>, ms: u128 },
    Tick(u64),
    Live { id: u64, news: LiveNews },
    /// The live page could not open or broke.
    LiveEnded { id: u64, problem: String },
    Problem(String),
}

pub struct Worker {
    jobs: queue::UnboundedSender<Job>,
    news: mpsc::Receiver<News>,
    waker: Arc<Mutex<Option<Waker>>>,
}

#[derive(Clone)]
struct Outbox {
    news: mpsc::Sender<News>,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl Outbox {
    fn send(&self, news: News) {
        let _ = self.news.send(news);
        if let Some(wake) = &*self.waker.lock().unwrap() {
            wake();
        }
    }
}

impl Worker {
    pub fn start() -> Self {
        let (jobs, inbox) = queue::unbounded_channel();
        let (sender, news) = mpsc::channel();
        let waker = Arc::new(Mutex::new(None));
        let outbox = Outbox { news: sender, waker: waker.clone() };
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Runtime::new().expect("the async runtime starts");
            runtime.block_on(serve(inbox, outbox));
        });
        Self { jobs, news, waker }
    }

    pub fn set_waker(&self, waker: Waker) {
        *self.waker.lock().unwrap() = Some(waker);
    }

    pub fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    pub fn take(&self) -> Option<News> {
        self.news.try_recv().ok()
    }

    /// Block for the next message. Only for snapshots and tests.
    pub fn wait(&self) -> Option<News> {
        self.news.recv_timeout(Duration::from_secs(60)).ok()
    }
}

async fn serve(mut inbox: queue::UnboundedReceiver<Job>, outbox: Outbox) {
    let cpus = std::thread::available_parallelism().map_or(4, usize::from);
    let options = Options { workers: cpus, browsers: cpus.div_ceil(4), real_input: false };
    let engine: Arc<OnceCell<Engine>> = Arc::default();
    let mut folder = PathBuf::new();
    // Start the browsers before anyone asks, so the first play is quick too.
    tokio::spawn(warm(engine.clone(), options.browsers, outbox.clone()));
    while let Some(job) = inbox.recv().await {
        let (engine, outbox) = (engine.clone(), outbox.clone());
        if let Job::Load(path) = &job {
            folder.clone_from(path);
        }
        let folder = folder.clone();
        tokio::spawn(async move {
            match job {
                Job::Load(_) => match Spec::load(&folder) {
                    Ok(spec) => outbox.send(News::Loaded(spec.cases, spec.app.matrix)),
                    Err(e) => outbox.send(News::Problem(format!("{e:#}"))),
                },
                Job::RunAll => {
                    if let Err(e) = run_all(&engine, &folder, options, &outbox).await {
                        outbox.send(News::Problem(format!("{e:#}")));
                    }
                }
                Job::Play { ticket, case, shared } => {
                    let started = Instant::now();
                    let result = play(&engine, options.browsers, &folder, &case, shared).await;
                    outbox.send(News::Played { ticket, result, ms: started.elapsed().as_millis() });
                }
                Job::Live { id, dims, start, acts } => {
                    let told = outbox.clone();
                    let page = async {
                        let engine = engine.get_or_try_init(|| Engine::launch(options.browsers)).await?;
                        let spec = Spec::load(&folder)?;
                        engine.live(&spec, &dims, &start, acts, move |news| told.send(News::Live { id, news })).await
                    };
                    if let Err(e) = page.await {
                        outbox.send(News::LiveEnded { id, problem: format!("{e:#}") });
                    }
                }
                Job::Tick { ticket, after } => {
                    tokio::time::sleep(after).await;
                    outbox.send(News::Tick(ticket));
                }
            }
        });
    }
    if let Some(engine) = engine.get() {
        engine.close().await;
    }
}

async fn warm(engine: Arc<OnceCell<Engine>>, browsers: usize, outbox: Outbox) {
    if let Err(e) = engine.get_or_try_init(|| Engine::launch(browsers)).await {
        outbox.send(News::Problem(format!("{e:#}")));
    }
}

/// The project is read again each time, so edits to flows and the app count at once.
async fn run_all(
    engine: &OnceCell<Engine>, folder: &std::path::Path, options: Options, outbox: &Outbox,
) -> Result<()> {
    let engine = engine.get_or_try_init(|| Engine::launch(options.browsers)).await?;
    let started = Instant::now();
    let spec = Spec::load(folder)?;
    outbox.send(News::Loaded(spec.cases.clone(), spec.app.matrix.clone()));
    let count = Mutex::new((0, 0));
    let progress = outbox.clone();
    let outcomes = engine
        .run(&spec, spec.cases.clone(), options, move |outcome| {
            let mut count = count.lock().unwrap();
            count.0 += 1;
            count.1 += usize::from(outcome.failure.is_some());
            // A message per case would redraw far more often than anyone can see.
            if count.0 % 16 == 0 {
                progress.send(News::Progress(count.0, count.1));
            }
        })
        .await?;
    let seconds = started.elapsed().as_secs_f64();
    let baseline = Baseline::load(&spec.dir.join("baseline.json"))?;
    let judge = |(case, outcome): (&Case, &tunner::runner::Outcome)| {
        if let Some(failure) = &outcome.failure {
            return Verdict::Failed(failure.error.clone());
        }
        let change = baseline.as_ref().and_then(|b| b.change(case, outcome));
        if let Some(change) = change {
            return Verdict::Changed(change.diff);
        }
        if outcome.issues.is_empty() {
            return Verdict::Passed;
        }
        Verdict::Noted(outcome.issues.iter().cloned().collect::<Vec<_>>().join("\n"))
    };
    let verdicts = spec.cases.iter().zip(&outcomes).map(judge).collect();
    outbox.send(News::Finished { verdicts, seconds });
    Ok(())
}

async fn play(
    engine: &OnceCell<Engine>, browsers: usize, folder: &std::path::Path, case: &Case,
    shared: Option<Arc<Recording>>,
) -> Result<Recording> {
    let engine = engine.get_or_try_init(|| Engine::launch(browsers)).await?;
    let mut spec = Spec::load(folder)?;
    if let Some(shared) = shared {
        spec = spec.with_source(&shared.source);
    }
    engine.record(&spec, case).await
}
