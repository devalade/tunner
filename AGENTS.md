# Tunner

A desktop app (Rune, Rust) for playing UI flows and sharing failing ones between dev and QA.
Read `docs/adr/` before changing direction.

- `src/`: engine and the `tunner` command. `web/`: driver that runs inside the tested page.
- `src/live.rs`, `src/draft.rs`, `web/record.ts`: recording a flow by using the page.
- `desktop/`: the app. `state.rs` holds state, `recorder.rs` a flow being recorded, `view.rs` draws, `work.rs` runs slow jobs off the window's thread.
- `projects/<app>/`: flows for real apps. They read the app's existing build and never write to its folder. Git ignores this folder: Tunner is public, these are not.
- `demo/`: a small React app and its flows (`demo/flows`), used to test Tunner itself.

Build: `bun install`, `bun run build` (driver and demo), `cargo build --release`, `desktop/bundle.sh` (Tunner.app).
Run the driver build before cargo: the driver is compiled into the binary.

Check: `./check.sh` runs before every commit (turn it on once per clone: `git config core.hooksPath .githooks`).
`./check.sh --all` also plants bugs, and is what CI runs. The parts:

- `./target/release/tunner run demo`: every flow. Add `--real-input` for trusted mouse and keyboard events.
  Screens are compared with `demo/baseline.json`; approve intended changes with `--update`.
- `bun bench/mutate.ts`: plants bugs in the demo and checks each is caught.
- `cargo test --release --workspace`, `bun run lint`, `bun run typecheck`.
- `tests/record.rs` uses an app by hand the way its flows say and checks the recorder writes them down.
  `TUNNER_PROJECT=projects/<app>` points it at another project.
- `./target/release/tunner record <dir> <case>`: save one case as a `.tunner` file.
- App screens: build with `--features tooling`, then `tunner-desktop --snap out.png --scene ran --settle`.
  Scenes: `welcome`, `running`, `ran`, `playing`, `shared`, `recording`. `TUNNER_PROJECT` picks the project, `--theme light|dark` the look, `--script` clicks through it.
