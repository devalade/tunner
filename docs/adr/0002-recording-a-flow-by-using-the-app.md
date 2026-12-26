# 2. A flow is recorded by using the app inside Tunner

Date: 2026-12-26. Status: accepted.

The product owner asked for click-to-record, so that people who do not write YAML can add flows.

Chosen while building, open to change:

- The page is live inside Tunner's own window, in the same browser that plays flows. What you record is what gets played, at the same screen size and with the same data. No extension or second window is needed.
- Steps name things by what a person sees (`button "Save"`), never by position. A button in a table row also names its row. When something has no name of its own, Tunner says so and records nothing, instead of guessing.
- Checks are placed by hand with "Add a check". Tunner does not invent them.
- A recorded flow runs only in the combination it was recorded in, unless the person picks "Every combination". Combinations where it fails are never dropped silently, because that would hide bugs.
- Each recorded flow is a new file in the project's `flows` folder. Existing files are never changed.

Not recorded yet, and said on screen when it matters: dragging, choosing files, rich text editors, and key combinations.
