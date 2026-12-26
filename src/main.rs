use anyhow::{Result, anyhow, bail};
use serde_json::json;
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
    process::ExitCode,
    time::Instant,
};
use tunner::{
    baseline::{self, Baseline},
    emulator::Emulator,
    runner::{self, Engine},
    spec::{Case, Spec},
};

const HELP: &str = "\
tunner run <dir>            run every flow in every combination
  --only <text>             only cases whose name contains <text>
  --update                  approve the current screens as the baseline
  --real-input              send trusted mouse and keyboard events (slower)
  --workers <n>             pages in parallel (default: CPU count)
  --browsers <n>            browser processes (default: one per 4 workers)
tunner list <dir>           print every case name
tunner record <dir> <case>  play one case and save it as a .tunner file to share
tunner serve <dir> [case]   open one case's world in your own browser, or every
                            world at http://c<number>.localhost:<port>
  --port <n>                (default 4477)";

struct Args {
    command: String,
    dir: PathBuf,
    case: Option<String>,
    only: Option<String>,
    update: bool,
    real_input: bool,
    workers: usize,
    browsers: Option<usize>,
    port: u16,
}

fn args() -> Result<Args> {
    let mut words = std::env::args().skip(1);
    let cpus = std::thread::available_parallelism().map_or(4, usize::from);
    let mut args = Args {
        command: words.next().unwrap_or_default(),
        dir: PathBuf::new(),
        case: None,
        only: None,
        update: false,
        real_input: false,
        workers: cpus,
        browsers: None,
        port: 4477,
    };
    let mut positional = vec![];
    while let Some(word) = words.next() {
        let mut value = || words.next().ok_or_else(|| anyhow!("{word} needs a value"));
        match word.as_str() {
            "--only" => args.only = Some(value()?),
            "--update" => args.update = true,
            "--real-input" => args.real_input = true,
            "--workers" => args.workers = value()?.parse::<usize>()?.max(1),
            "--browsers" => args.browsers = Some(value()?.parse::<usize>()?.max(1)),
            "--port" => args.port = value()?.parse()?,
            flag if flag.starts_with("--") => bail!("unknown option {flag}\n\n{HELP}"),
            _ => positional.push(word),
        }
    }
    let mut positional = positional.into_iter();
    args.dir = positional.next().ok_or_else(|| anyhow!("{HELP}"))?.into();
    args.case = positional.next();
    Ok(args)
}

#[tokio::main]
async fn main() -> ExitCode {
    match start().await {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(2)
        }
    }
}

async fn start() -> Result<bool> {
    let args = args()?;
    let spec = Spec::load(&args.dir)?;
    match args.command.as_str() {
        "run" => run(&args, &spec).await,
        "list" => {
            for case in &spec.cases {
                println!("{}", case.id);
            }
            Ok(true)
        }
        "record" => record(&args, &spec).await,
        "serve" => serve(&args, &spec).await,
        other => bail!("unknown command `{other}`\n\n{HELP}"),
    }
}

fn wanted<'a>(args: &Args, spec: &'a Spec) -> Result<&'a Case> {
    let text = args.case.as_deref().ok_or_else(|| anyhow!("name a case; see `tunner list`"))?;
    let case = spec.cases.iter().find(|c| c.id.contains(text));
    case.ok_or_else(|| anyhow!("no case contains `{text}`"))
}

async fn record(args: &Args, spec: &Spec) -> Result<bool> {
    let case = wanted(args, spec)?;
    let engine = Engine::launch(1).await?;
    let recording = engine.record(spec, case).await;
    engine.close().await;
    let recording = recording?;
    recording.save(recording.file_name().as_ref())?;
    println!("{}: {}", recording.file_name(), recording.error.as_deref().unwrap_or("passed"));
    Ok(recording.error.is_none())
}

async fn serve(args: &Args, spec: &Spec) -> Result<bool> {
    let emulator = Emulator::new(spec)?;
    let server = if args.case.is_some() {
        let case = wanted(args, spec)?;
        emulator.reset("localhost", case)?;
        let server = emulator.serve(args.port).await?;
        println!("{}\nhttp://localhost:{}{}", case.id, server.port, case.start);
        server
    } else {
        for case in &spec.cases {
            emulator.reset(&format!("c{}.localhost", case.serial), case)?;
        }
        std::fs::create_dir_all(".tunner")?;
        std::fs::write(".tunner/cases.json", serde_json::to_vec(&spec.cases)?)?;
        let server = emulator.serve(args.port).await?;
        println!("serving {} worlds on port {}", spec.cases.len(), server.port);
        server
    };
    tokio::signal::ctrl_c().await?;
    drop(server);
    Ok(true)
}

async fn run(args: &Args, spec: &Spec) -> Result<bool> {
    let started = Instant::now();
    let selected = |c: &&Case| args.only.as_ref().is_none_or(|text| c.id.contains(text));
    let cases: Vec<Case> = spec.cases.iter().filter(selected).cloned().collect();
    if cases.is_empty() {
        bail!("no case matches");
    }
    let options = runner::Options {
        workers: args.workers,
        browsers: args.browsers.unwrap_or(args.workers.div_ceil(4)),
        real_input: args.real_input,
    };
    let engine = Engine::launch(options.browsers).await?;
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    let result = tokio::select! {
        result = engine.run(spec, cases.clone(), options, |_| {}) => result,
        _ = tokio::signal::ctrl_c() => Err(anyhow!("interrupted")),
        _ = terminate.recv() => Err(anyhow!("terminated")),
    };
    engine.close().await;
    let outcomes = result?;

    // Group by flow, step and message: one bug usually breaks many combinations.
    let mut problems: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    let mut add = |id: &str, line: u64, text: String| {
        let flow = id.split(" [").next().unwrap_or(id);
        problems.entry((format!("{flow}, step {line}"), text)).or_default().push(id.to_owned());
    };
    for (case, outcome) in cases.iter().zip(&outcomes) {
        if let Some(failure) = &outcome.failure {
            add(&case.id, failure.line, failure.error.clone());
        }
    }
    let failed = outcomes.iter().filter(|o| o.failure.is_some()).count();

    let path = spec.dir.join("baseline.json");
    let stored = Baseline::load(&path)?;
    let (mut changed, mut notes) = (0, vec![]);
    if args.update {
        if failed > 0 {
            notes.push("Baseline not updated: fix the failures first.".to_owned());
        } else {
            let mut baseline = stored.unwrap_or_default();
            baseline.retain(&spec.cases);
            baseline.record(&cases, &outcomes);
            baseline.save(&path)?;
            notes.push(format!("Baseline updated: {}", path.display()));
        }
    } else if let Some(baseline) = stored {
        for (case, outcome) in cases.iter().zip(&outcomes) {
            if let Some(change) = baseline.change(case, outcome) {
                changed += 1;
                add(&case.id, change.line, format!("screen changed\n{}", change.diff));
            }
        }
        for id in baseline.missing(&spec.cases) {
            changed += 1;
            add(&id, 0, "approved case no longer exists".into());
        }
        let new = baseline.unapproved(&cases);
        if new > 0 {
            notes.push(format!("{new} cases have no approved screens yet; approve with --update"));
        }
    } else {
        notes.push("No baseline yet; approve the current screens with --update".into());
    }

    for ((place, text), ids) in &problems {
        println!("FAIL {place}\n  {}", text.replace('\n', "\n  "));
        println!("  in {} combination(s), first: {}\n", ids.len(), ids[0]);
    }
    let mut issues: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (case, outcome) in cases.iter().zip(&outcomes) {
        for issue in &outcome.issues {
            issues.entry(issue).or_default().push(&case.id);
        }
    }
    for (issue, ids) in &issues {
        println!("NOTE {issue}\n  in {} case(s), first: {}\n", ids.len(), ids[0]);
    }
    let screens: Vec<_> = outcomes.iter().flat_map(|o| &o.outlines).collect();
    let distinct = screens.iter().map(|s| baseline::hash(s)).collect::<HashSet<_>>().len();
    let mut times: Vec<f64> = outcomes.iter().map(|o| o.ms).collect();
    times.sort_by(f64::total_cmp);
    let seconds = started.elapsed().as_secs_f64();
    for note in &notes {
        println!("{note}");
    }
    println!(
        "{} flows x combinations = {} cases, {} screens checked ({distinct} distinct)\n\
         {} passed, {failed} failed, {changed} changed in {seconds:.2} s (median case {:.0} ms, slowest {:.0} ms)",
        spec.flows, cases.len(), screens.len(),
        cases.len() - failed - changed.min(cases.len() - failed),
        times[times.len() / 2], times[times.len() - 1],
    );
    let report = json!({
        "seconds": seconds, "cases": cases.len(), "screens": screens.len(), "distinct": distinct,
        "failed": failed, "changed": changed,
        "notes": issues,
        "problems": problems.iter().map(|((place, text), ids)| json!({
            "where": place, "problem": text, "cases": ids,
        })).collect::<Vec<_>>(),
    });
    std::fs::create_dir_all(".tunner")?;
    std::fs::write(".tunner/report.json", serde_json::to_string_pretty(&report)?)?;
    Ok(problems.is_empty() && !(args.update && failed > 0))
}
