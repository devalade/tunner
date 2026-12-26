# 1. Tunner is a desktop app built with Rune

Date: 2026-12-26. Status: accepted.

## Decisions

From the product owner:

- Tunner is a desktop app in which you can play flows. It is built with Rune (Anomaly's Rust UI framework).
- It must be extremely fast.
- It is a way to share an error flow between dev and QA.
- The apps it tests are web apps first, then desktop and mobile apps.

Chosen while building, open to change:

- The engine is a Rust library. The desktop app and the `tunner` command both use it, so agents and CI run exactly what people see.
- An error flow is shared as one file that holds everything needed to replay it: the combination, data, faults, steps, screens and error. No server or account is needed. A share link can come later.
- We do not use Blood. It is pre-alpha, has its own UI library, and we found no Rune bindings for it (checked 2026-12-26).

## Look of the app

Redesigned on 2026-12-26 at the owner's request, after looking at Playwright's UI mode, Cypress, Replay and Linear.

- The list shows flows, not cases. A strip under a flow marks each combination that needs a look, and the combination is picked above the page.
- The timeline is a film strip of the flow's own screens.
- Colour carries meaning only: red failed, amber changed, blue is the current step. Passing stays quiet.

## Open source

On 2026-12-26 the owner asked to make Tunner an open source project. It is public at `devalade/tunner`, under the MIT license (chosen while publishing, open to change). Flows and findings for real apps stay in `projects/`, which git ignores.
