use crate::{recorder::{self, Recorder}, state::{Played, State}, work::Verdict};
use rune::{Color, Cursor, Cx, El, GrowthSpec, Icon, ScrollSpec, SurfaceFit, TextStyle, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant, Kit, PaletteSeed, TextInput};
use std::{path::PathBuf, rc::Rc};


static PLAY: Icon = Icon { name: "play", view: 16.0, body: r#"<path d="M5 3.2V12.8L12.6 8Z" fill="currentColor"/>"# };
static PAUSE: Icon = Icon { name: "pause", view: 16.0, body: r#"<path d="M4.5 3.5H6.8V12.5H4.5ZM9.2 3.5H11.5V12.5H9.2Z" fill="currentColor"/>"# };
static BACK: Icon = Icon { name: "back", view: 16.0, body: r#"<path d="M10 3.5L5.5 8L10 12.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"# };
static NEXT: Icon = Icon { name: "next", view: 16.0, body: r#"<path d="M6 3.5L10.5 8L6 12.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"# };

static REMOVE: Icon = Icon { name: "remove", view: 16.0, body: r#"<path d="M4.5 4.5L11.5 11.5M11.5 4.5L4.5 11.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" fill="none"/>"# };

const SIDEBAR: f32 = 288.0;
const DETAILS: f32 = 316.0;
const THUMB: f32 = 58.0;

// Colour only ever says something about the flow: red failed, amber changed, blue is where you are.
fn kit(dark: bool) -> Kit {
    let color = |s: &str| rune::hex(s).expect("a valid colour");
    let accent = color(if dark { "#5b93ff" } else { "#2563eb" });
    let mut kit = Kit::from_palette(if dark {
        PaletteSeed { bg: color("#17181a"), fg: color("#ececee"), accent }
    } else {
        PaletteSeed { bg: color("#ffffff"), fg: color("#17181a"), accent }
    });
    kit.c.bg_deep = color(if dark { "#0d0e0f" } else { "#eceef0" });
    kit
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let k = &kit(cx.system_dark());
    let inset = cx.titlebar_inset();
    let window = if let Some(recorder) = &s.recorder {
        row().w_full().h_full().child(recording(s, recorder, k, inset)).child(line_down(k)).child(draft(recorder, k))
    } else if s.project.is_none() && s.shared.is_none() {
        welcome(s, k)
    } else {
        let mut window = row().w_full().h_full();
        if s.project.is_some() {
            window = window.child(sidebar(s, k)).child(line_down(k));
        }
        let inset = if s.project.is_some() { 0.0 } else { inset };
        window = window.child(player(s, k, inset));
        // Nothing to say about a flow until one has played.
        if s.played.is_some() || s.note.is_some() {
            window = window.child(line_down(k)).child(details(s, k));
        }
        window
    };
    col().key("window").w_full().h_full().fill(k.c.bg_base).child(window)
        .on_drop_files(|s: &mut State, files: &[PathBuf], _: &mut Tx| {
            if let Some(path) = files.first() {
                s.open(path);
            }
        })
}

fn line_down(k: &Kit) -> El {
    el().w(1.0).h_full().fill(k.c.border_muted)
}

fn label(value: impl Into<String>, k: &Kit) -> El {
    text(value.into()).font(k.ty.ui).color(k.c.text_base)
}

fn quiet(value: impl Into<String>, k: &Kit) -> El {
    text(value.into()).font(k.ty.text_xsmall).color(k.c.text_muted)
}

fn title(size: f32, line: f32, k: &Kit) -> TextStyle {
    TextStyle { size, ..k.ty.body_medium }.lh(line)
}

fn count(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

fn welcome(s: &State, k: &Kit) -> El {
    let mut card = col().w(440.0).gap(8.0)
        .child(text("Open a project").font(title(26.0, 32.0, k)).color(k.c.text_base))
        .child(text("Tunner runs every flow in it and shows you the ones that break.").font(k.ty.body).color(k.c.text_muted).wrap())
        .child(row().gap(8.0).pt(14.0)
            .child(Button::new("Open project").variant(ButtonVariant::Contrast)
                .on_press(|_: &mut State, tx: &mut Tx| State::choose_project(tx)).build(k).key("welcome-project"))
            .child(Button::new("Open a flow someone sent").shortcut("⌘O")
                .on_press(|_: &mut State, tx: &mut Tx| State::choose_flow(tx)).build(k).key("welcome-flow")))
        .child(quiet("You can also drop a folder or a .tunner file on this window.", k).pt(6.0));
    if let Some(note) = &s.note {
        card = card.child(notice("Could not open it", note, k));
    }
    col().w_full().h_full().center().fill(k.c.bg_deep).child(card)
}

// --- Flows ---

fn sidebar(s: &State, k: &Kit) -> El {
    let name = s.project.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
    let run = Button::new(if s.running.is_some() { "Running" } else { "Run all" }).shortcut("⌘R")
        .disabled(s.running.is_some()).on_press(State::run_all).build(k).key("run-all");
    col().key("sidebar").w(SIDEBAR).h_full()
        // Room for the window's own buttons.
        .child(row().w_full().h(52.0).pl(88.0).pr(12.0).gap(6.0).items_center().child(el().grow(1.0))
            .child(Button::new("New flow").variant(ButtonVariant::Ghost).shortcut("⌘N")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.record_new();
                    tx.focus_when_shown("live", false);
                }).build(k).key("new-flow"))
            .child(run))
        .child(col().w_full().px(16.0).pt(6.0).pb(12.0).gap(2.0)
            .child(text(name.unwrap_or_default()).font(title(20.0, 26.0, k)).color(k.c.text_base).truncate())
            .child(summary(s, k)))
        .child(row().w_full().px(12.0).pb(8.0)
            .child(TextInput::new(&s.search).placeholder("Search flows").label("Search flows")
                .on_edit(|s: &mut State| &mut s.search).build(k).key("search").w_full()))
        .child(flows(s, k))
}

fn summary(s: &State, k: &Kit) -> El {
    let total = s.cases.len();
    if let Some((done, failed)) = s.running {
        let part = if total == 0 { 0.0 } else { done as f32 / total as f32 };
        let tone = if failed > 0 { k.c.danger.icon } else { k.c.bg_accent };
        let said = if failed > 0 { format!("{done} of {total}, {failed} failing") } else { format!("{done} of {total}") };
        return col().key("summary").w_full().gap(8.0).child(quiet(said, k))
            .child(row().w_full().h(3.0).radius(1.5).fill(k.c.layer_03)
                .child(el().w_frac(part).h(3.0).radius(1.5).fill(tone)));
    }
    let said = match (s.seconds, s.problems()) {
        (None, _) => String::new(),
        (Some(seconds), 0) => format!("Everything passed in {seconds:.1} s"),
        (Some(seconds), _) => format!("{} tested in {seconds:.1} s", count(total, "case")),
    };
    quiet(said, k).key("summary")
}

#[derive(Clone, Copy)]
enum Line {
    Title(&'static str, usize),
    Flow(usize),
}

fn flows(s: &State, k: &Kit) -> El {
    let (bad, good): (Vec<_>, Vec<_>) = s.listed().into_iter().partition(|&f| s.worst(&s.flows[f]) > 0);
    if bad.is_empty() && good.is_empty() {
        let why = if s.flows.is_empty() { "Loading flows" } else { "No flow matches" };
        return row().w_full().px(16.0).py(12.0).child(quiet(why, k));
    }
    let rest = if s.seconds.is_some() { "Passing" } else { "Flows" };
    let mut lines = vec![];
    for (title, flows) in [("Need a look", bad), (rest, good)] {
        if !flows.is_empty() {
            lines.push(Line::Title(title, flows.len()));
            lines.extend(flows.into_iter().map(Line::Flow));
        }
    }
    let lines = Rc::new(lines);
    let (keys, items, sizes, k) = (lines.clone(), lines.clone(), lines.clone(), k.clone());
    col().key("flows").w_full().grow(1.0).min_h(0.0).px(8.0).scroll(ScrollSpec { stick_bottom: false })
        .growth(GrowthSpec::default())
        .virtual_rows(lines.len(), 32.0,
            move |_: &State, i| match keys[i] {
                Line::Title(title, _) => title.into(),
                Line::Flow(flow) => format!("flow-{flow}").into(),
            },
            move |s: &State, i| match items[i] {
                Line::Title(title, n) => row().w_full().h(34.0).px(8.0).pb(6.0).gap(6.0).items_end()
                    .child(text(title).font(k.ty.text_xsmall_medium).color(k.c.text_base))
                    .child(quiet(n.to_string(), &k)),
                Line::Flow(flow) => flow_row(s, flow, &k),
            })
        .virtual_row_heights(move |s: &State, i| Some(match sizes[i] {
            Line::Title(..) => 34.0,
            Line::Flow(flow) if s.flows.get(flow).is_some_and(|f| s.worst(f) > 0) => 50.0,
            Line::Flow(_) => 30.0,
        }))
}

fn tone(severity: u8, k: &Kit) -> Color {
    match severity {
        3 => k.c.danger.icon,
        2 => k.c.warning.icon,
        1 => k.c.info.icon,
        _ => k.c.border_strong,
    }
}

fn flow_row(s: &State, index: usize, k: &Kit) -> El {
    let Some(flow) = s.flows.get(index) else { return el() };
    let worst = s.worst(flow);
    let selected = s.shared.is_none() && s.selected.is_some_and(|c| flow.cases.contains(&c));
    let bad = flow.cases.iter().filter(|&&c| s.severity(c) > 0).count();
    let state = if bad > 0 { format!("{bad} of {} need a look", flow.cases.len()) } else { count(flow.cases.len(), "case") };
    let line = col().w_full().px(8.0).gap(7.0).radius(6.0).justify_center()
        .fill(if selected { k.c.layer_03 } else { Color::TRANSPARENT }).hover(k.c.hover)
        .role("button").label(format!("{}, {state}", flow.name)).focusable(true).cursor(Cursor::Pointer)
        .on_press(move |s: &mut State| s.select_flow(index));
    let color = if worst > 0 || selected { k.c.text_base } else { k.c.text_muted };
    let name = text(sentence(&flow.name)).font(k.ty.ui).color(color).truncate().help_when_truncated(sentence(&flow.name));
    if worst == 0 {
        return line.h(30.0).child(name.w_full());
    }
    // One mark per combination, so a flow that breaks only for some of them stands out.
    let marks = flow.cases.iter().map(|&c| el().grow(1.0).max_w(28.0).h(4.0).radius(1.0).fill(tone(s.severity(c), k)));
    line.h(50.0)
        .child(row().w_full().gap(8.0).items_center().child(name.grow(1.0).shrink())
            .child(quiet(if bad == flow.cases.len() { "all".into() } else { format!("{bad} of {}", flow.cases.len()) }, k)))
        .child(row().w_full().gap(if flow.cases.len() > 24 { 1.0 } else { 2.0 }).children(marks))
}

// --- The page ---

fn player(s: &State, k: &Kit, inset: f32) -> El {
    let mut stage = col().key("stage").w_full().grow(1.0).min_h(0.0).center()
        .on_layout(|s: &mut State, rect| s.stage = rect);
    stage = match &s.played {
        Some(played) => stage.child(faded(picture(s, played, k), s)),
        None if s.waiting => stage.child(quiet("Playing the flow", k)),
        None if s.running.is_some() => stage.child(quiet("Running every flow", k)),
        None => stage.child(quiet("Pick a flow to play it", k)),
    };
    col().key("player").grow(1.0).min_w(0.0).h_full()
        .child(header(s, k, inset))
        .child(el().w_full().h(1.0).fill(k.c.border_muted))
        .child(col().w_full().grow(1.0).min_h(0.0).padding(24.0).fill(k.c.bg_deep).child(stage))
        .child(el().w_full().h(1.0).fill(k.c.border_muted))
        .child(film(s, k))
}

fn header(s: &State, k: &Kit, inset: f32) -> El {
    let name = match (&s.shared, s.current_flow()) {
        (Some((_, recording)), _) => recording.case.flow().to_owned(),
        (None, Some(flow)) => s.flows[flow].name.clone(),
        (None, None) => String::new(),
    };
    let mut top = row().w_full().h(52.0).pl(inset.max(20.0)).pr(12.0).gap(8.0).items_center()
        .child(text(sentence(&name)).font(title(15.0, 20.0, k)).color(k.c.text_base).truncate().grow(1.0).shrink())
        .child(Button::new("Open flow").variant(ButtonVariant::Ghost).shortcut("⌘O")
            .on_press(|_: &mut State, tx: &mut Tx| State::choose_flow(tx)).build(k).key("open-flow"));
    if s.shared.is_none() && s.played.is_some() {
        top = top.child(share(ButtonVariant::Contrast, k));
    }
    let mut header = col().key("header").w_full().child(top);
    if let Some((name, _)) = &s.shared {
        header = header.child(shared_bar(s, name, k));
    } else if s.selected.is_some() {
        header = header.child(choices(s, k));
    }
    header
}

fn share(variant: ButtonVariant, k: &Kit) -> El {
    Button::new("Share").variant(variant).shortcut("⌘S")
        .on_press(|s: &mut State, tx: &mut Tx| s.share(tx)).build(k).key("share")
}

fn group(k: &Kit) -> El {
    row().h(26.0).padding(2.0).gap(1.0).radius(7.0).fill(k.c.layer_02).items_center()
}

fn option(name: &str, value: &str, chosen: bool, severity: u8, k: &Kit) -> El {
    let color = if chosen { k.c.text_base } else { k.c.text_muted };
    let mut option = row().key(format!("{name}-{value}")).h(22.0).px(9.0).gap(6.0).radius(5.0).items_center()
        .role("radio").checked(chosen).label(format!("{name} {value}")).focusable(true).cursor(Cursor::Pointer)
        .child(text(value.to_owned()).font(k.ty.text_xsmall_medium).color(color));
    option = if chosen { option.fill(k.c.bg_base).shadow(1.0, 2.0, Color::BLACK.alpha(0.12)) } else { option.hover(k.c.hover) };
    if severity > 0 {
        option = option.child(el().size(6.0, 6.0).radius(3.0).fill(tone(severity, k)));
    }
    option
}

/// Every way this flow runs. Picking one plays the flow that way.
fn choices(s: &State, k: &Kit) -> El {
    let mut bar = row().key("choices").w_full().px(20.0).pb(12.0).gaps(8.0, 16.0).flex_wrap();
    let (Some(flow), Some(case)) = (s.current_flow(), s.selected.and_then(|c| s.cases.get(c))) else { return bar };
    let cases = &s.flows[flow].cases;
    for (name, now) in &case.dims {
        let mut values: Vec<&String> = vec![];
        for &c in cases {
            if let Some(value) = s.cases[c].dims.get(name).filter(|v| !values.contains(v)) {
                values.push(value);
            }
        }
        let mut group = group(k);
        for value in values {
            let Some(target) = s.with_choice(name, value) else { continue };
            group = group.child(option(name, value, value == now, s.severity(target), k)
                .on_press(move |s: &mut State| s.select(target)));
        }
        bar = bar.child(row().gap(8.0).items_center().child(quiet(name.clone(), k)).child(group));
    }
    bar
}

fn shared_bar(s: &State, name: &str, k: &Kit) -> El {
    let failed = s.played.as_ref().is_some_and(|p| p.recording.error.is_some());
    let status = match (s.reran, failed) {
        (true, true) => "Still fails on your app",
        (true, false) => "Passes on your app now",
        (false, true) => "Someone sent you this failure",
        (false, false) => "Someone sent you this flow",
    };
    let action = if s.project.is_some() {
        Button::new(if s.waiting { "Running" } else { "Run on my app" }).variant(ButtonVariant::Contrast)
            .disabled(s.waiting).on_press(State::rerun_shared)
    } else {
        Button::new("Open project to run it").variant(ButtonVariant::Contrast)
            .on_press(|_: &mut State, tx: &mut Tx| State::choose_project(tx))
    };
    row().key("shared").w_full().pl(20.0).pr(12.0).pb(12.0).gap(10.0).items_center()
        .child(label(status, k).font(k.ty.ui_medium))
        .child(quiet(name, k).truncate().grow(1.0).shrink())
        .child(action.build(k).key("rerun"))
}

/// What is on screen belongs to the last flow until the next one has played.
fn faded(part: El, s: &State) -> El {
    if s.waiting { part.layer_opacity(0.35) } else { part }
}

/// The page as it looked after this step, with a ring where the step acted.
fn picture(s: &State, played: &Played, k: &Kit) -> El {
    let [width, height] = played.recording.case.screen.map(|n| n as f32);
    let scale = (s.stage[2] / width).min(s.stage[3] / height).clamp(0.05, 1.0);
    let (w, h) = (width * scale, height * scale);
    // Keep the previous picture up until the next one is decoded, so nothing flashes.
    let image = played.images[..=s.step].iter().rev().find(|i| i.is_ready());
    let mut frame = el().key("picture").size(w, h).radius(6.0).fill(k.c.layer_01).shadow(6.0, 24.0, Color::BLACK.alpha(0.16));
    if let Some(image) = image {
        frame = frame.child(el().absolute(0.0, 0.0).size(w, h).radius(6.0).pixels_fit(image.pixels(), SurfaceFit::Fit));
    }
    frame = frame.child(el().absolute(0.0, 0.0).size(w, h).radius(6.0).border(1.0, k.c.border_base));
    if let Some([x, y, tw, th]) = played.recording.frames.get(s.step).and_then(|f| f.target) {
        let pad = 4.0;
        frame = frame.child(el().key("target").absolute(x * w - pad, y * h - pad)
            .size(tw * w + pad * 2.0, th * h + pad * 2.0).radius(7.0).border(2.0, k.c.bg_accent)
            .motion(rune::tok::motion::SNAPPY));
    }
    frame
}

/// The flow as a strip of its own screens.
fn film(s: &State, k: &Kit) -> El {
    let ready = s.played.is_some();
    let (icon, name) = if s.playing { (&PAUSE, "Pause") } else { (&PLAY, "Play") };
    let button = |icon: &'static Icon, name: &'static str, variant| {
        IconButton::new(icon).variant(variant).label(name).disabled(!ready)
    };
    let quiet_button = IconButtonVariant::GhostMuted;
    let controls = row().gap(2.0).items_center()
        .child(button(&BACK, "Previous step", quiet_button).on_press(|s: &mut State, tx: &mut Tx| s.go(s.step.saturating_sub(1), tx)).build(k).key("previous"))
        .child(button(icon, name, quiet_button).on_press(State::toggle_play).build(k).key("play"))
        .child(button(&NEXT, "Next step", quiet_button).on_press(|s: &mut State, tx: &mut Tx| s.go(s.step + 1, tx)).build(k).key("next"));
    let mut strip = row().key("strip").grow(1.0).min_w(0.0).h_full().px(4.0).gap(8.0).items_center().scroll_x();
    if let Some(played) = &s.played {
        let [width, height] = played.recording.case.screen.map(|n| n as f32);
        let wide = (THUMB * width / height).round();
        for (i, image) in played.images.iter().enumerate() {
            let bad = played.recording.error.is_some() && i + 1 == played.images.len();
            let ring = if i == s.step { k.c.bg_accent } else { Color::TRANSPARENT };
            let mut thumb = el().size(wide, THUMB).radius(4.0).fill(k.c.layer_02);
            if image.is_ready() {
                thumb = thumb.pixels_fit(image.pixels(), SurfaceFit::Fit);
            }
            thumb = thumb.child(el().absolute(0.0, 0.0).size(wide, THUMB).radius(4.0).border(1.0, k.c.border_base));
            if bad {
                thumb = thumb.child(el().absolute(wide - 12.0, 4.0).size(8.0, 8.0).radius(4.0).fill(k.c.danger.icon)
                    .border(1.0, Color::WHITE));
            }
            strip = strip.child(el().key(format!("seek-{i}")).size(wide + 6.0, THUMB + 6.0).padding(3.0).radius(7.0)
                .border(2.0, ring).cursor(Cursor::Pointer).role("button")
                .label(format!("Step {}: {}", i + 1, played.recording.case.describe(i)))
                .on_press(move |s: &mut State, tx: &mut Tx| s.go(i, tx)).child(thumb));
        }
    }
    row().key("film").w_full().h(THUMB + 26.0).px(12.0).gap(12.0).items_center().child(controls).child(strip)
}

// --- What happened ---

fn notice(title: &str, detail: &str, k: &Kit) -> El {
    col().w_full().padding(12.0).gap(4.0).radius(8.0).fill(k.c.danger.bg)
        .child(text(title.to_owned()).font(k.ty.ui_medium).color(k.c.danger.fg))
        .child(text(detail.to_owned()).font(k.ty.text_xsmall).color(k.c.text_base).wrap().selectable(true))
}

fn details(s: &State, k: &Kit) -> El {
    let mut side = col().key("details").w(DETAILS).h_full();
    if let Some(played) = &s.played {
        side = side.child(faded(verdict(s, played, k), s)).child(faded(steps(s, played, k), s));
    } else {
        side = side.child(el().grow(1.0));
    }
    if let Some(note) = &s.note {
        side = side.child(row().w_full().padding(16.0).child(quiet(note.clone(), k).key("note").wrap()));
    }
    side
}

fn sentence(words: &str) -> String {
    let mut letters = words.chars();
    let start = letters.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    start + letters.as_str()
}

/// What went wrong, and the hint that follows it.
fn headline(error: &str) -> (String, Option<&str>) {
    let (first, rest) = error.split_once("; ").map_or((error, None), |(a, b)| (a, Some(b)));
    (sentence(first), rest)
}

fn verdict(s: &State, played: &Played, k: &Kit) -> El {
    let recording = &played.recording;
    let known = s.shared.is_none().then(|| s.selected.and_then(|i| s.verdicts.get(i))).flatten();
    let (state, color, said, detail) = match (&recording.error, known) {
        (Some(error), _) => {
            let (title, rest) = headline(error);
            (format!("Failed at step {}", recording.frames.len()), k.c.danger.fg, title, rest.map(sentence))
        }
        (None, Some(Verdict::Changed(diff))) =>
            ("Looks different".into(), k.c.warning.fg, "The screen changed since it was approved".into(), Some(diff.clone())),
        (None, Some(Verdict::Noted(notes))) => ("Passed, with a note".into(), k.c.info.fg, headline(notes).0, None),
        _ => (if played.ms > 0 { format!("Passed in {} ms", played.ms) } else { "Passed".into() }, k.c.text_muted, count(recording.case.steps.len(), "step") + " went as expected", None),
    };
    let mut card = col().key("verdict").w_full().px(20.0).pt(16.0).pb(18.0).gap(4.0)
        .child(text(state).font(k.ty.text_xsmall_medium).color(color))
        .child(text(said).font(title(15.0, 21.0, k)).color(k.c.text_base).wrap().selectable(true));
    if let Some(detail) = detail {
        card = card.child(text(detail).font(k.ty.text_xsmall).color(k.c.text_muted).wrap().max_lines(8).selectable(true).pt(4.0));
    }
    card
}

/// A step as a verb and what it is done to.
fn step_words(step: &serde_json::Value) -> (&'static str, String) {
    let action = step["do"].as_str().unwrap_or_default();
    let said = tunner::spec::describe(step);
    let object = said.get(action.len()..).unwrap_or_default().trim().to_owned();
    let verb = match action {
        "open" => "Open",
        "click" => "Click",
        "fill" => "Fill",
        "select" => "Select",
        "press" => "Press",
        "see" => "See",
        "not_see" => "Not see",
        "value" => "Value",
        "db" => "Data",
        _ => "Do",
    };
    (verb, object)
}

fn steps(s: &State, played: &Played, k: &Kit) -> El {
    let recording = &played.recording;
    let mut list = col().key("step-list").w_full().grow(1.0).min_h(0.0).px(12.0).pb(16.0).gap(1.0)
        .scroll(ScrollSpec { stick_bottom: false });
    for i in 0..recording.case.steps.len() {
        let reached = i < recording.frames.len();
        let bad = recording.error.is_some() && i + 1 == recording.frames.len();
        let here = i == s.step;
        let (verb, object) = step_words(&recording.case.steps[i]);
        let color = if bad { k.c.danger.fg } else if reached { k.c.text_base } else { k.c.text_faint };
        let fill = if bad { k.c.danger.bg } else if here { k.c.layer_03 } else { Color::TRANSPARENT };
        let mut line = row().key(format!("step-{i}")).w_full().px(8.0).py(6.0).gap(8.0).radius(6.0).fill(fill)
            .child(text(verb).font(k.ty.ui).color(if bad { color } else { k.c.text_muted }).w(58.0))
            .child(text(object).font(k.ty.ui).color(color).wrap().grow(1.0).shrink());
        if here {
            line = line.child(el().absolute(0.0, 8.0).size(3.0, 16.0).radius(1.5).fill(k.c.bg_accent));
        }
        if reached {
            line = line.hover(k.c.hover).cursor(Cursor::Pointer).role("button").on_press(move |s: &mut State, tx: &mut Tx| s.go(i, tx));
        }
        list = list.child(line);
    }
    list
}

// --- Recording ---

fn recording(s: &State, r: &Recorder, k: &Kit, inset: f32) -> El {
    let check = Button::new(if r.checking { "Stop checking" } else { "Add a check" })
        .on_press(|s: &mut State| if let Some(r) = &mut s.recorder { r.toggle_checking() }).build(k).key("check");
    let top = row().w_full().h(52.0).pl(inset.max(20.0)).pr(12.0).gap(8.0).items_center()
        .child(text("New flow").font(title(15.0, 20.0, k)).color(k.c.text_base).grow(1.0))
        .child(Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(State::cancel_recording).build(k).key("cancel"))
        .child(check);
    let mut world = row().key("world").w_full().min_h(48.0).px(20.0).pb(12.0).gaps(8.0, 16.0).flex_wrap().items_center();
    if r.begun() {
        // Changing the world now would throw the steps away, so that takes a button of its own.
        let place = std::iter::once(&r.start.text).chain(r.dims.values()).cloned().collect::<Vec<_>>().join(", ");
        world = world.child(quiet(place, k).truncate().shrink())
            .child(Button::new("Start over").variant(ButtonVariant::Ghost).on_press(State::start_over).build(k).key("start-over"));
    } else {
        world = world.child(row().gap(8.0).items_center().child(quiet("start at", k))
            .child(TextInput::new(&r.start).label("Start page").on_edit(|s: &mut State| start_field(s))
                .on_action(|s: &mut State, _: &mut Tx| s.start_over()).build(k).key("start").w(200.0)));
        for (name, values) in &s.matrix {
            let now = r.dims.get(name);
            let mut group = group(k);
            for value in values {
                let (name, picked) = (name.clone(), value.clone());
                group = group.child(option(&name.clone(), value, Some(value) == now, 0, k)
                    .on_press(move |s: &mut State| s.record_as(&name, &picked)));
            }
            world = world.child(row().gap(8.0).items_center().child(quiet(name.clone(), k)).child(group));
        }
    }
    let stage = col().key("stage").w_full().grow(1.0).min_h(0.0).center()
        .on_layout(|s: &mut State, rect| s.stage = rect).child(live(s, r, k));
    let (hint, color) = match (&r.notice, r.checking) {
        (Some(notice), _) => (notice.as_str(), k.c.warning.fg),
        (None, true) => ("Click what should be on the page. Escape to go back to using it.", k.c.text_base),
        (None, false) => ("Use the app as you normally would. Every click and every word you type becomes a step.", k.c.text_muted),
    };
    col().key("player").grow(1.0).min_w(0.0).h_full().child(top).child(world)
        .child(el().w_full().h(1.0).fill(k.c.border_muted))
        .child(col().w_full().grow(1.0).min_h(0.0).padding(24.0).fill(k.c.bg_deep).child(stage))
        .child(el().w_full().h(1.0).fill(k.c.border_muted))
        .child(row().key("hint").w_full().min_h(44.0).px(20.0).py(10.0).items_center()
            .child(text(hint.to_owned()).font(k.ty.ui).color(color).wrap().grow(1.0).shrink()))
}

fn start_field(s: &mut State) -> &mut rune::TextEdit {
    match &mut s.recorder {
        Some(r) => &mut r.start,
        None => &mut s.search,
    }
}

fn name_field(s: &mut State) -> &mut rune::TextEdit {
    match &mut s.recorder {
        Some(r) => &mut r.name,
        None => &mut s.search,
    }
}

/// The page itself. Everything done here goes to the browser.
fn live(s: &State, r: &Recorder, k: &Kit) -> El {
    let [width, height] = r.screen;
    let scale = (s.stage[2] / width).min(s.stage[3] / height).clamp(0.05, 1.0);
    let (w, h) = (width * scale, height * scale);
    let mut page = el().key("live").size(w, h).radius(6.0).fill(k.c.layer_01).shadow(6.0, 24.0, Color::BLACK.alpha(0.16))
        .role("group").label("The app being recorded").focusable(true)
        .cursor(if r.checking { Cursor::Crosshair } else { Cursor::Default })
        .on_key(recorder::key)
        .on_drag(|s: &mut State, drag, _: &mut Tx| if let Some(r) = &mut s.recorder { r.drag(drag) })
        .on_pointer_move_local(|s: &mut State, at, _: &mut Tx| {
            if let Some(r) = s.recorder.as_ref().filter(|_| !at.pressing) {
                r.hover(at.x, at.y, at.w, at.h);
            }
        })
        .on_wheel(move |s: &mut State, wheel, _: &mut Tx| {
            if let Some(r) = &s.recorder {
                r.wheel([wheel.x, wheel.y, w, h], wheel.dx, wheel.dy);
            }
            true
        });
    if let Some(image) = r.shown() {
        page = page.child(el().absolute(0.0, 0.0).size(w, h).radius(6.0).pixels_fit(image.pixels(), SurfaceFit::Fit));
    } else {
        page = page.child(row().size(w, h).center().child(quiet("Opening the app", k)));
    }
    page = page.child(el().absolute(0.0, 0.0).size(w, h).radius(6.0).border(1.0, k.c.border_base));
    if let Some([x, y, tw, th]) = r.aim {
        let pad = 4.0;
        page = page.child(el().key("aim").absolute(x * w - pad, y * h - pad).size(tw * w + pad * 2.0, th * h + pad * 2.0)
            .radius(7.0).border(2.0, k.c.bg_accent).fill(k.c.bg_accent.alpha(0.10)));
    }
    page
}

/// The steps so far, and what is needed to keep them.
fn draft(r: &Recorder, k: &Kit) -> El {
    let mut list = col().key("draft-steps").w_full().grow(1.0).min_h(0.0).px(12.0).pb(16.0).gap(1.0)
        .scroll(ScrollSpec { stick_bottom: true });
    for (i, step) in r.draft.steps.iter().enumerate() {
        let (verb, object) = step_words(step);
        let mut line = row().key(format!("draft-{i}")).w_full().px(8.0).py(6.0).gap(8.0).radius(6.0).hover(k.c.hover)
            .child(text(verb).font(k.ty.ui).color(k.c.text_muted).w(58.0))
            .child(text(object).font(k.ty.ui).color(k.c.text_base).wrap().grow(1.0).shrink());
        if i > 0 {
            line = line.child(IconButton::new(&REMOVE).variant(IconButtonVariant::GhostMuted).label(format!("Remove step {}", i + 1))
                .on_press(move |s: &mut State| if let Some(r) = &mut s.recorder { r.draft.remove(i) }).build(k).size(20.0, 20.0));
        }
        list = list.child(line);
    }
    let everywhere = |on: bool| move |s: &mut State| if let Some(r) = &mut s.recorder { r.everywhere = on };
    let mut keep = col().w_full().px(20.0).py(16.0).gap(10.0)
        .child(TextInput::new(&r.name).placeholder("Name this flow").label("Flow name").on_edit(name_field)
            .on_action(|s: &mut State, _: &mut Tx| save(s)).build(k).key("flow-name").w_full());
    if !r.dims.is_empty() {
        let combination = r.dims.values().cloned().collect::<Vec<_>>().join(", ");
        keep = keep.child(col().gap(4.0)
            .child(quiet("Run it for", k))
            .child(choice("only", &format!("Only {combination}"), !r.everywhere, k).on_press(everywhere(false)))
            .child(choice("every", "Every combination", r.everywhere, k).on_press(everywhere(true))));
    }
    keep = keep.child(Button::new("Save and play").variant(ButtonVariant::Contrast).disabled(!r.begun())
        .on_press(save).build(k).key("save-flow").w_full());
    col().key("draft").w(DETAILS).h_full()
        .child(row().w_full().h(52.0).px(20.0).gap(6.0).items_center()
            .child(text("Steps").font(k.ty.ui_medium).color(k.c.text_base))
            .child(quiet(r.draft.steps.len().to_string(), k)))
        .child(list)
        .child(el().w_full().h(1.0).fill(k.c.border_muted))
        .child(keep)
}

fn choice(key: &str, said: &str, chosen: bool, k: &Kit) -> El {
    let dot = el().size(14.0, 14.0).radius(7.0).border(if chosen { 4.0 } else { 1.0 }, if chosen { k.c.bg_accent } else { k.c.border_strong });
    row().key(key.to_owned()).w_full().h(28.0).gap(8.0).items_center().role("radio").checked(chosen).label(said.to_owned())
        .focusable(true).cursor(Cursor::Pointer).child(dot)
        .child(text(said.to_owned()).font(k.ty.ui).color(k.c.text_base).truncate().grow(1.0).shrink())
}

fn save(s: &mut State) {
    if let Err(e) = s.save_recording() {
        if let Some(r) = &mut s.recorder {
            r.notice = Some(format!("{e:#}"));
        }
    }
}
