//! QA records a failure, a dev opens the file and runs it on a fixed app. Needs `bun run build`.
use std::path::{Path, PathBuf};
use tunner::{recording::Recording, runner::Engine, spec::Spec};

fn broken_copy(dist: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for name in ["index.html", "style.css", "main.js"] {
        let text = std::fs::read_to_string(dist.join(name)).unwrap();
        std::fs::write(to.join(name), text.replace("No matching projects", "Nothing here")).unwrap();
    }
}

#[tokio::test]
async fn a_shared_failure_replays_and_passes_once_the_app_is_fixed() {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("demo");
    let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("share");
    broken_copy(&demo.join("dist"), &scratch.join("dist"));

    let good = Spec::load(&demo).unwrap();
    let mut bad = Spec::load(&demo).unwrap();
    bad.app.dist = scratch.join("dist");
    let case = good.cases.iter().find(|c| c.id == "search and filter [messy free viewer]").unwrap();
    let engine = Engine::launch(1).await.unwrap();

    let sent = engine.record(&bad, case).await.unwrap();
    assert!(sent.error.as_ref().unwrap().contains("No matching projects"), "{:?}", sent.error);
    let file = scratch.join(sent.file_name());
    sent.save(&file).unwrap();

    let opened = Recording::open(&file).unwrap();
    assert_eq!(opened.frames.len(), sent.frames.len());
    assert!(opened.frames.iter().all(|f| f.image.len() > 1000), "every step has a picture");

    let same = engine.record(&bad.with_source(&opened.source), &opened.case).await.unwrap();
    assert_eq!(same.error, opened.error, "the same app fails the same way");
    let fixed = engine.record(&good.with_source(&opened.source), &opened.case).await.unwrap();
    assert_eq!(fixed.error, None);
    assert_eq!(fixed.frames.len(), case.steps.len());
    engine.close().await;
}
