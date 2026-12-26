# Tunner

[![check](https://github.com/devalade/tunner/actions/workflows/check.yml/badge.svg)](https://github.com/devalade/tunner/actions/workflows/check.yml)

"It works for me." QA finds a bug, the developer can't make it happen, and an afternoon goes into screenshots and questions.

Tunner is a Mac app for web teams that plays your user flows in every combination of role, plan, data and screen size. When one fails, it saves the failure as a single file. A teammate opens that file and sees the same steps, screens, data and error.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/failed-dark.png">
  <img alt="Tunner showing a failed flow: the list of flows on the left, the page at the failing step in the middle, and the steps with the error on the right" src="docs/images/failed-light.png">
</picture>

The demo has 23 flows, which become 805 cases. They run in about 3.5 seconds on an M4 Pro.

## What it does

- **Tests every combination.** Write a flow once. Tunner plays it as an owner, a viewer, on the free plan, with no data, with messy data, and so on.
- **Shows where it broke.** See the screen at each step, the step that failed, and what was on the page instead.
- **Shares a failure as one file.** A `.tunner` file holds the steps, screens, data and error. There is no server and no account.
- **Records flows as you click.** Use your app inside Tunner and it writes the steps.
- **Needs no backend.** Tunner can stand in for your API with a real SQLite database, permissions, plan limits and planned failures.
- **Notices changed screens.** Approve your screens once, and Tunner tells you when what they say or offer changes.
- **Runs from the terminal too.** The `tunner` command uses the same engine, for scripts, CI and coding agents.

## Try it

Tunner is young and there is no download yet, so you build it yourself. You need a Mac, [Rust](https://rustup.rs) and [Bun](https://bun.sh).

```sh
git clone https://github.com/devalade/tunner
cd tunner
bun install
bunx playwright install chromium-headless-shell
bun run build
cargo build --release

./target/release/tunner run demo
```

To build and open the app:

```sh
desktop/bundle.sh
open target/Tunner.app
```

Then choose the `demo` folder.

## Record a flow

![Recording a flow in Tunner: the live page on the left and the recorded steps on the right](docs/images/recording.png)

1. Click **New flow** (⌘N) and pick the start page, role and data.
2. Use your app. Each click and each field you fill in becomes a step.
3. Click **Add a check**, then click something that should be on the page.
4. Name the flow and click **Save and play**.

## Write a flow

Recorded flows are plain YAML, and you can write them by hand. Steps name things the way a person sees them, not by CSS selector.

```yaml
- flow: create a project
  when: { role: [owner, admin], plan: [team, enterprise], data: [empty, one, typical] }
  steps:
    - open: /projects
    - click: button "New project"
    - fill: { field "Name": Apollo refit, field "Budget": 1250 }
    - click: button "Save"
    - see: [text "Project created", row "Apollo refit"]
    - not_see: dialog
    - db: { "SELECT budget FROM projects WHERE name = 'Apollo refit'": 1250 }
```

The steps are `open`, `click`, `fill`, `select`, `press`, `see`, `not_see`, `value` and `db`. Add `when` to a flow or a step to limit it to some combinations.

To see how your app copes when the API breaks, add a fault:

```yaml
- flow: projects fail to load
  faults: { GET /api/projects: 500 }
  steps:
    - open: /projects
    - see: button "Try again"
```

## Use it on your app

Tunner tests a built web app: a folder with an `index.html`. Make a folder with a `tunner.yaml` and a `flows` folder:

```yaml
# tunner.yaml
dist: ../my-app/dist
screens:
  phone: [390, 844]
  laptop: [1280, 800]
matrix:
  screen: [phone, laptop]
```

This is enough if your app has a demo mode or does not call an API. Otherwise, describe your tables and Tunner answers at `/api/<table>`. [`demo/tunner.yaml`](demo/tunner.yaml) is a full example with roles, plans, datasets and permissions.

## Commands

| Command | What it does |
| --- | --- |
| `tunner run <dir>` | Run every flow in every combination |
| `tunner run <dir> --only <text>` | Run only the cases whose name contains the text |
| `tunner run <dir> --update` | Approve the current screens |
| `tunner run <dir> --real-input` | Use real mouse and keyboard events |
| `tunner record <dir> <case>` | Play one case and save it as a `.tunner` file |
| `tunner serve <dir> [case]` | Open a case in your own browser |
| `tunner list <dir>` | List every case |

A `.tunner` file contains your flow's data and screenshots. Check it before you share it in public.

## What it can't do yet

- It tests web apps in Chromium only. It does not cover Safari, Firefox or mobile apps.
- It tests a build against its own API or your demo data, not your real server.
- The recorder skips dragging, file uploads, rich text editors and key combinations, and tells you when it does.
- It is built and tested on macOS only.

## How it works

The engine is written in Rust and drives headless Chromium directly. Each case gets its own page and its own in-memory database, and the page's clock is controlled, so nothing waits for real time. The app is built with [Rune](https://github.com/anomalyco/rune). The reasons behind the main choices are in [`docs/adr`](docs/adr).

## Work on Tunner

```sh
git config core.hooksPath .githooks   # check every commit
./check.sh                            # lint, types, build, tests and the demo
./check.sh --all                      # also plant 13 bugs in the demo and check each is caught
```

[`AGENTS.md`](AGENTS.md) explains where things are. Bug reports are welcome in [issues](https://github.com/devalade/tunner/issues), and a `.tunner` file helps a lot.

## License

[MIT](LICENSE)
