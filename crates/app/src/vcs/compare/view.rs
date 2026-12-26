use kelvin_app::canvas::CANVAS_MARK;
use kelvin_engine::vcs::diff::{Category, DocKind, Entry, Status};
use kelvin_engine::vcs::review::Pin;
use rune::{Color, Cursor, Cx, Drag, El, Key, KeyEvent, MagnifyEvent, Phase, PointerButton, Tx, WheelEvent, col, el, icon, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Kit, SegmentedControl, TextArea};

use super::{AFTER, BEFORE, CHANGES, Compare, End, Mode, NOTE_KEY, PANEL_W, Tab, colors, panel_width};
use crate::shell::chrome::{Cut, caps, group_label, icon_button, pill, surface};
use crate::shell::{State, icons};
use crate::theme::{self, Colors, kit, motion, radius, space, text as ty};

const PAD: f32 = 12.0;
const PIN: f32 = 22.0;
const CARD_W: f32 = 296.0;
const LISTED: usize = 300;
const MENU_W: f32 = 380.0;
const WIDE_HEADER: f32 = 1280.0;
const SHORT_HEADER: f32 = 1080.0;

fn tint(s: &State, status: Status) -> Color {
    theme::srgb(colors(s.theme.c.appearance).of(status))
}

fn surface_ground(s: &State) -> Color {
    theme::srgb(colors(s.theme.c.appearance).ground)
}

fn plate(s: &State, slot: usize) -> El {
    let placing = s.compare().is_some_and(|compare| compare.placing);
    rune::effect(CANVAS_MARK + slot as u32)
        .key(format!("compare-canvas-{slot}"))
        .w_full()
        .h_full()
        .label("Compared design")
        .cursor(if placing { Cursor::Crosshair } else { Cursor::Default })
        .pointer_buttons([PointerButton::Middle, PointerButton::Secondary])
        .on_wheel(|s: &mut State, event: WheelEvent, tx: &mut Tx| {
            s.compare_wheel(event, tx.clock());
            true
        })
        .on_magnify(|s: &mut State, event: MagnifyEvent, _: &mut Tx| {
            s.compare_magnify(event);
            true
        })
        .on_drag(|s: &mut State, drag: &mut Drag, tx: &mut Tx| s.compare_drag(drag, tx))
}

fn name_tag(c: &Colors, compare: &Compare, side: usize, detail: &str) -> El {
    let front = compare.focus.zip(compare.loaded.as_ref()).and_then(|(focus, loaded)| loaded.detail.as_ref()?.front(side, focus, &loaded.diff));
    pill(c)
        .h(space::ROW_H)
        .px(10.0)
        .gap(8.0)
        .child(text(if compare.clash.is_some() { ["Yours", "Theirs"] } else { ["Before", "After"] }[side]).font(ty::LABEL_STRONG).color(c.ink))
        .child(Cut::Tail.text(detail.to_owned()).font(ty::LABEL).color(c.ink_muted).max_w(220.0))
        .children(front.map(|layer| text(format!("{layer} in front")).font(ty::LABEL_STRONG).color(c.ink)))
}

fn split_at(compare: &Compare, size: [f32; 2]) -> f32 {
    compare.split.unwrap_or_else(|| (size[0] + panel_width(size[0]) + space::EDGE) / 2.0 / size[0].max(1.0))
}

const SWIPE_STEP: f32 = 0.05;
const SWIPE_EDGE: f32 = 0.02;

fn swipe_key(s: &mut State, event: &KeyEvent, tx: &mut Tx, size: [f32; 2]) -> bool {
    if event.mods.cmd || event.mods.ctrl || event.mods.alt {
        return false;
    }
    let Some(compare) = s.vcs.compare.as_mut() else { return false };
    let at = split_at(compare, size);
    compare.split = match &event.key {
        Key::Left => Some((at - SWIPE_STEP).max(SWIPE_EDGE)),
        Key::Right => Some((at + SWIPE_STEP).min(1.0 - SWIPE_EDGE)),
        Key::Enter => None,
        Key::Text(text) if text == " " => None,
        _ => return false,
    };
    tx.instant();
    true
}

fn divider(compare: &Compare, c: &Colors, size: [f32; 2]) -> El {
    let split = split_at(compare, size);
    let at = split * size[0];
    el().key("compare-divider")
        .absolute(at - 14.0, 0.0)
        .w(28.0)
        .h(size[1])
        .cursor(Cursor::ResizeColumn)
        .role("separator")
        .label("Swipe between before and after")
        .focusable(true)
        .focus_ring(2.0, 0.0, c.focus_ring)
        .preserve_focus_on_press(true)
        .on_key(move |s: &mut State, event: &KeyEvent, tx: &mut Tx| swipe_key(s, event, tx, size))
        .on_drag(move |s: &mut State, drag: &mut Drag, _: &mut Tx| {
            let Some(compare) = s.vcs.compare.as_mut() else { return };
            if drag.phase == Phase::Down {
                drag.data = split_at(compare, size);
            }
            compare.split = Some((drag.data + drag.dx / size[0].max(1.0)).clamp(SWIPE_EDGE, 1.0 - SWIPE_EDGE));
        })
        .child(el().absolute(13.25, 0.0).w(1.5).h(size[1]).fill(c.ink.alpha(0.7)))
        .child(
            row().absolute(0.0, size[1] * 0.8)
                .size(28.0, 28.0)
                .center()
                .radius(radius::FULL)
                .fill(c.overlay)
                .border(0.5, c.edge)
                .box_shadow(rune::Shadow { y: 4.0, blur: 14.0, color: c.shadow, ..rune::Shadow::default() })
                .child(icon(&icons::BACK, 10.0).color(c.ink))
                .child(icon(&icons::FORWARD, 10.0).color(c.ink)),
        )
}

fn side_names(compare: &Compare) -> (String, String) {
    match &compare.loaded {
        Some(loaded) => (loaded.before.clone(), loaded.after.clone()),
        None => (revision_label(compare, compare.from.as_deref(), "HEAD"), revision_label(compare, compare.to.as_deref(), "Working copy")),
    }
}

fn stage(s: &State, compare: &Compare, size: [f32; 2]) -> El {
    let c = &s.theme.c;
    let stage = el().key("compare-stage").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).fill(surface_ground(s)).clip_rounded(0.0);
    let below = space::EDGE + space::CONTROL + 10.0;
    let left = panel_width(size[0]) + 2.0 * space::EDGE;
    let (before, after) = side_names(compare);
    if compare.loaded.is_none() {
        return stage;
    }
    match compare.mode {
        Mode::Changes => stage.child(plate(s, CHANGES).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))),
        Mode::Before => stage
            .child(plate(s, BEFORE).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)))
            .child(name_tag(c, compare, 0, &before).absolute(left, below)),
        Mode::After => stage
            .child(plate(s, AFTER).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)))
            .child(name_tag(c, compare, 1, &after).absolute(left, below)),
        Mode::Swipe => {
            let at = split_at(compare, size) * size[0];
            stage
                .child(plate(s, AFTER).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)))
                .child(el().key("compare-before-clip").absolute(0.0, 0.0).w(at).h(size[1]).clip_rounded(0.0).child(plate(s, BEFORE).absolute(0.0, 0.0).w(size[0]).h(size[1])))
                .child(name_tag(c, compare, 0, &before).absolute(left, below))
                .child(row().pin(None, Some(below), Some(space::EDGE), None).child(name_tag(c, compare, 1, &after)))
                .child(divider(compare, c, size))
        }
    }
}

fn focus_frame(s: &State, compare: &Compare) -> Option<El> {
    if compare.mode == Mode::Changes {
        return None;
    }
    let marker = compare.marker(compare.focus?)?;
    let [ax, ay] = s.compare_screen([f64::from(marker.lo.x), f64::from(marker.lo.y)]);
    let [bx, by] = s.compare_screen([f64::from(marker.hi.x), f64::from(marker.hi.y)]);
    let (w, h) = ((bx - ax).max(18.0) + 16.0, (by - ay).max(18.0) + 16.0);
    let (cx, cy) = ((ax + bx) / 2.0, (ay + by) / 2.0);
    Some(el().key("compare-focus").a11y_hidden().absolute(cx - w / 2.0, cy - h / 2.0).w(w).h(h).radius(radius::ROW).border(2.0, tint(s, marker.status)))
}

fn pin_dot(c: &Colors, pin: &Pin, size: f32) -> El {
    row().size(size, size)
        .center()
        .radius(radius::FULL)
        .fill(if pin.resolved { c.overlay } else { c.primary_fill })
        .border(1.5, if pin.resolved { c.edge } else { c.overlay })
        .child(text(pin.id.to_string()).font(ty::MICRO).color(if pin.resolved { c.ink } else { c.primary_ink }))
}

fn pins_on_canvas(s: &State, compare: &Compare) -> Vec<El> {
    let c = &s.theme.c;
    let iu = compare.iu_per_mm();
    let file = compare.page_file();
    compare
        .pins()
        .filter(|pin| pin.file == file && (!pin.resolved || compare.pin == Some(pin.id)))
        .map(|pin| {
            let [x, y] = s.compare_screen([pin.x_mm * iu, pin.y_mm * iu]);
            let id = pin.id;
            pin_dot(c, pin, PIN)
                .key(format!("compare-pin-{id}"))
                .absolute(x - PIN / 2.0, y - PIN / 2.0)
                .box_shadow(rune::Shadow { y: 3.0, blur: 10.0, color: c.shadow, ..rune::Shadow::default() })
                .cursor(Cursor::Pointer)
                .role("button")
                .focusable(true)
                .preserve_focus_on_press(true)
                .label(format!("Review pin {id}: {}", pin.note))
                .help(&pin.note)
                .on_press(move |s: &mut State| s.compare_pin_show(id))
        })
        .collect()
}

fn ago(created: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let minutes = now.saturating_sub(created) / 60;
    match minutes {
        0 => "just now".to_owned(),
        1..=59 => format!("{minutes} min ago"),
        60..=1439 => format!("{} h ago", minutes / 60),
        _ => format!("{} d ago", minutes / 1440),
    }
}

fn pin_actions(pin: &Pin, k: &Kit, place: &str) -> El {
    let (id, resolved) = (pin.id, pin.resolved);
    if pin.finding.is_some() {
        return row().child(text("Dismiss this in Checks, under Chips.").key(format!("compare-{place}-finding-{id}")).font(ty::LABEL).wrap());
    }
    row().gap(6.0)
        .child(
            Button::new(if resolved { "Reopen" } else { "Resolve" })
                .variant(ButtonVariant::Neutral)
                .on_press(move |s: &mut State| s.compare_pin_resolve(id, !resolved))
                .build(k)
                .key(format!("compare-{place}-resolve-{id}")),
        )
        .child(Button::new("Delete").variant(ButtonVariant::Ghost).on_press(move |s: &mut State| s.compare_pin_remove(id)).build(k).key(format!("compare-{place}-delete-{id}")))
}

fn overlap(a: [f32; 4], b: [f32; 4]) -> f32 {
    (a[2].min(b[2]) - a[0].max(b[0])).max(0.0) * (a[3].min(b[3]) - a[1].max(b[1])).max(0.0)
}

fn marked(s: &State, compare: &Compare) -> Vec<[f32; 4]> {
    compare
        .markers()
        .iter()
        .filter(|marker| marker.category == Category::Part || marker.category == Category::Routing)
        .map(|marker| {
            let [ax, ay] = s.compare_screen([f64::from(marker.lo.x), f64::from(marker.lo.y)]);
            let [bx, by] = s.compare_screen([f64::from(marker.hi.x), f64::from(marker.hi.y)]);
            [ax - 8.0, ay - 8.0, bx + 8.0, by + 8.0]
        })
        .collect()
}

fn card_at(point: [f32; 2], size: [f32; 2], tall: f32, marked: &[[f32; 4]]) -> [f32; 2] {
    let (left, top) = (panel_width(size[0]) + 2.0 * space::EDGE, space::EDGE + space::CONTROL + 8.0);
    let (right, bottom) = ((size[0] - CARD_W - space::EDGE).max(left), (size[1] - tall - space::EDGE).max(top));
    let beside = [point[0] + 20.0, point[0] - 20.0 - CARD_W, point[0] - CARD_W / 2.0];
    let level = [point[1] - 16.0, point[1] + 20.0, point[1] - 20.0 - tall, point[1] - tall + 16.0];
    let covered = |[x, y]: [f32; 2]| {
        let card = [x, y, x + CARD_W, y + tall];
        let under = overlap(card, [point[0] - 14.0, point[1] - 14.0, point[0] + 14.0, point[1] + 14.0]);
        marked.iter().map(|&area| overlap(card, area)).sum::<f32>() + under * 8.0
    };
    beside
        .into_iter()
        .flat_map(|x| level.into_iter().map(move |y| [x.clamp(left, right), y.clamp(top, bottom)]))
        .map(|place| (covered(place), (place[0] - point[0]).abs() + (place[1] - point[1]).abs(), place))
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)))
        .map_or([left, top], |(_, _, place)| place)
}

fn pin_card(s: &State, compare: &Compare, k: &Kit, size: [f32; 2]) -> Option<El> {
    let c = &s.theme.c;
    let id = compare.pin?;
    let pin = compare.pins().find(|pin| pin.id == id)?;
    if pin.file != compare.page_file() {
        return None;
    }
    let iu = compare.iu_per_mm();
    let [x, y] = card_at(s.compare_screen([pin.x_mm * iu, pin.y_mm * iu]), size, 150.0, &marked(s, compare));
    Some(
        surface(c)
            .key("compare-pin-card")
            .absolute(x, y)
            .w(CARD_W)
            .padding(PAD)
            .gap(8.0)
            .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
            .child(row().gap(8.0).items_center().child(pin_dot(c, pin, 18.0)).child(Cut::Middle.text(&pin.author).font(ty::LABEL_STRONG).color(c.ink)).child(spacer()).child(text(ago(pin.created)).font(ty::LABEL).color(c.ink_muted)))
            .child(text(&pin.note).font(ty::BODY).color(c.ink).wrap())
            .child(pin_actions(pin, k, "card")),
    )
}

fn draft_card(s: &State, compare: &Compare, k: &Kit, size: [f32; 2]) -> Option<El> {
    let c = &s.theme.c;
    let draft = compare.draft.as_ref()?;
    let point = s.compare_screen(draft.at);
    let [x, y] = card_at(point, size, 190.0, &marked(s, compare));
    let empty = draft.note.text.trim().is_empty();
    let field = TextArea::new(&draft.note)
        .label("Review note")
        .placeholder("What should change here?")
        .rows(3)
        .width(None)
        .on_edit(|s: &mut State| &mut s.vcs.compare.as_mut().expect("the draft shows while comparing").draft.as_mut().expect("the draft shows").note)
        .build(k)
        .key(NOTE_KEY);
    let spot = el().a11y_hidden().absolute(point[0] - 7.0, point[1] - 7.0).size(14.0, 14.0).radius(radius::FULL).fill(c.primary_fill).border(2.0, c.overlay);
    let card = surface(c)
        .key("compare-draft")
        .absolute(x, y)
        .w(CARD_W)
        .padding(PAD)
        .gap(8.0)
        .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
        .child(text("New review pin").font(ty::LABEL_STRONG).color(c.ink))
        .child(field)
        .child(
            row().gap(space::BUTTON_GAP)
                .items_center()
                .child(spacer())
                .child(Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(|s: &mut State| if let Some(compare) = s.vcs.compare.as_mut() { compare.draft = None }).build(k).key("compare-draft-cancel"))
                .child(Button::new("Pin note").variant(ButtonVariant::Submit).disabled(empty).on_press(|s: &mut State| s.compare_pin_add()).build(k).key("compare-draft-add")),
        );
    Some(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).child(spot).child(card))
}

fn revision_label(compare: &Compare, revision: Option<&str>, otherwise: &str) -> String {
    let Some(revision) = revision else { return otherwise.to_owned() };
    match compare.commits.iter().find(|commit| commit.id == revision) {
        Some(commit) => format!("{} {}", commit.id.get(..7).unwrap_or(&commit.id), commit.title),
        None => revision.to_owned(),
    }
}

fn picker(c: &Colors, key: &'static str, label: String, end: End, open: bool) -> El {
    row().key(key)
        .h(space::ROW_H)
        .px(8.0)
        .gap(6.0)
        .items_center()
        .min_w(0.0)
        .shrink()
        .radius(radius::ROW)
        .fill(if open { c.active } else { Color::TRANSPARENT })
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .role("button")
        .label(format!("{}: {label}", match end {
            End::From => "Older version",
            End::To => "Newer version",
        }))
        .focusable(true)
        .preserve_focus_on_press(true)
        .help(match end {
            End::From => "Choose the older version",
            End::To => "Choose the newer version",
        })
        .on_press(move |s: &mut State| {
            if let Some(compare) = s.vcs.compare.as_mut() {
                compare.menu = if compare.menu == Some(end) { None } else { Some(end) };
            }
        })
        .child(Cut::Tail.text(label).font(ty::LABEL_STRONG).color(c.ink).max_w(150.0))
        .child(icon(&rune_kit::glyphs::CHEVRON_DOWN, 10.0).color(c.ink_muted))
}

fn menu_row(c: &Colors, key: String, title: String, detail: String, chosen: bool, end: End, revision: Option<String>) -> El {
    row().key(key)
        .min_h(space::ROW_H)
        .px(space::ROW_PAD)
        .py(4.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if chosen { c.active } else { Color::TRANSPARENT })
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(format!("{title}, {detail}"))
        .checked(chosen)
        .focusable(true)
        .preserve_focus_on_press(true)
        .on_press(move |s: &mut State| s.compare_pick(end, revision.clone()))
        .child(Cut::Tail.text(title).font(ty::LABEL).color(c.ink).grow(1.0).min_w(0.0))
        .child(text(detail).font(ty::FIGURE).color(c.ink_muted))
}

fn menu(s: &State, compare: &Compare, left: f32, room: f32) -> Option<El> {
    let c = &s.theme.c;
    let end = compare.menu?;
    let current = match end {
        End::From => &compare.from,
        End::To => &compare.to,
    };
    let first = match end {
        End::From => menu_row(c, "compare-menu-head".into(), "HEAD".into(), "last commit".into(), current.is_none(), end, None),
        End::To => menu_row(c, "compare-menu-working".into(), "Working copy".into(), "saved files".into(), current.is_none(), end, None),
    };
    let commits = compare.commits.iter().map(|commit| {
        let short = commit.id.get(..7).unwrap_or(&commit.id).to_owned();
        let day = commit.when.split(' ').next().unwrap_or_default().to_owned();
        menu_row(c, format!("compare-menu-{short}"), format!("{short}  {}", commit.title), day, current.as_deref() == Some(commit.id.as_str()), end, Some(commit.id.clone()))
    });
    Some(
        surface(c)
            .key("compare-menu")
            .absolute(left, space::EDGE + space::CONTROL + 6.0)
            .w(MENU_W)
            .max_h(room)
            .padding(radius::INSET)
            .clip_rounded(radius::PANEL)
            .transition(motion::rise(motion::MODERATE, motion::MODERATE_EXIT, -6.0))
            .child(crate::shell::chrome::scrolled(col().child(first).children(commits))),
    )
}

fn documents(compare: &Compare, k: &Kit) -> Option<El> {
    (compare.kinds.len() > 1).then(|| {
        let selected = usize::from(compare.kind == DocKind::Board);
        SegmentedControl::new(&["Schematic", "Board"], Some(selected))
            .label("Document")
            .fit()
            .on_pick(|s: &mut State, index, _| s.compare_kind(if index == 0 { DocKind::Schematic } else { DocKind::Board }))
            .build(k)
            .key("compare-kind")
    })
}

fn header(s: &State, compare: &Compare, k: &Kit, lead: f32, width: f32) -> El {
    let c = &s.theme.c;
    let (from, to) = (revision_label(compare, compare.from.as_deref(), "HEAD"), revision_label(compare, compare.to.as_deref(), "Working copy"));
    let versions = pill(c)
        .key("compare-versions")
        .pl(4.0)
        .pr(4.0)
        .gap(2.0)
        .min_w(0.0)
        .shrink()
        .child(picker(c, "compare-from", from, End::From, compare.menu == Some(End::From)))
        .child(icon(&icons::FORWARD, 12.0).color(c.ink_muted).a11y_hidden())
        .child(picker(c, "compare-to", to, End::To, compare.menu == Some(End::To)));
    let modes = pill(c).px(4.0).child(
        SegmentedControl::new(&Mode::NAMES, Some(compare.mode.index()))
            .label("View")
            .fit()
            .on_pick(|s: &mut State, index, _| s.compare_set_mode(Mode::ALL[index]))
            .build(k)
            .key("compare-mode"),
    );
    let placed: Vec<usize> = (0..compare.entries().len()).filter(|&at| compare.entries()[at].area.is_some()).collect();
    let now = compare.focus.and_then(|focus| placed.iter().position(|&at| at == focus));
    let counter = match now {
        Some(at) => format!("{} of {}", at + 1, placed.len()),
        None if placed.len() == 1 => "1 place".to_string(),
        None => format!("{} places", placed.len()),
    };
    let steps = (!placed.is_empty()).then(|| pill(c)
        .key("compare-steps")
        .px(4.0)
        .gap(2.0)
        .child(icon_button(c, "compare-previous".into(), &icons::BACK, space::ROW_H, false).help("Previous change (K or up)").label("Previous change").on_press(|s: &mut State| s.compare_step(-1)))
        .child(row().min_w(76.0).center().child(text(counter).font(ty::FIGURE).color(c.ink_muted)))
        .child(icon_button(c, "compare-next".into(), &icons::FORWARD, space::ROW_H, false).help("Next change (J or down)").label("Next change").on_press(|s: &mut State| s.compare_step(1))));
    let add = (width >= SHORT_HEADER).then(|| {
        Button::new("Add pin")
            .variant(if compare.placing { ButtonVariant::Neutral } else { ButtonVariant::Ghost })
            .help("Place a review note on the canvas (P)")
            .on_press(|s: &mut State| s.compare_place())
            .build(k)
            .key("compare-place")
    });
    let actions = pill(c)
        .px(4.0)
        .gap(4.0)
        .children(add)
        .child(Button::new("Done").variant(ButtonVariant::Submit).help("Close the comparison (Escape)").on_press(|s: &mut State| s.compare_done()).build(k).key("compare-done"));
    row().key("compare-header")
        .pin(Some(lead), Some((crate::shell::frame::BAR_H - space::CONTROL) / 2.0), Some(space::EDGE), None)
        .gap(8.0)
        .items_center()
        .child(versions)
        .children(documents(compare, k).filter(|_| width >= WIDE_HEADER).map(|control| pill(c).px(4.0).child(control)))
        .child(spacer())
        .child(modes)
        .child(spacer())
        .children(steps)
        .child(actions)
}

fn chip(s: &State, status: Status) -> El {
    row().size(16.0, 16.0)
        .center()
        .radius(radius::KEYCAP)
        .fill(tint(s, status))
        .child(text(status.mark()).font(ty::MICRO).color(surface_ground(s)))
}

fn entry_row(s: &State, compare: &Compare, at: usize, entry: &Entry, rail: bool) -> El {
    let c = &s.theme.c;
    let focused = compare.focus == Some(at);
    let sheet = (compare.pages() > 1 || compare.kind == DocKind::Schematic)
        .then(|| compare.loaded.as_ref().and_then(|loaded| loaded.pages.iter().find(|page| page.sheet == entry.sheet)).map(|page| &page.title))
        .flatten()
        .filter(|_| compare.pages() > 1);
    let unsaid = focused && entry.details.iter().any(|line| !entry.headline.contains(line.as_str()));
    let details = unsaid.then(|| col().pt(4.0).gap(2.0).children(entry.details.iter().map(|line| text(line).font(ty::LABEL).color(c.ink_muted).wrap())));
    let headline = (focused || !rail).then(|| text(&entry.headline).font(ty::LABEL).color(if focused { c.ink } else { c.ink_muted }));
    row().key(format!("compare-entry-{at}"))
        .px(PAD - space::ROW_PAD)
        .child(
            row().grow(1.0)
                .min_w(0.0)
                .px(space::ROW_PAD)
                .py(6.0)
                .gap(8.0)
                .radius(radius::ROW)
                .fill(if focused { c.active } else { Color::TRANSPARENT })
                .hover(if focused { c.active } else { c.hover })
                .press(c.pressed)
                .cursor(Cursor::Pointer)
                .motion(motion::FAST)
                .role("button")
                .focusable(true)
                .preserve_focus_on_press(true)
                .label(format!("{} {}: {}", entry.status.word(), entry.name, entry.headline))
                .on_press(move |s: &mut State| s.compare_focus(at, true))
                .child(chip(s, entry.status))
                .child(
                    col().grow(1.0)
                        .min_w(0.0)
                        .child(
                            row().gap(8.0)
                                .child(Cut::Middle.text(&entry.name).font(ty::LABEL_STRONG).color(c.ink).grow(1.0).min_w(0.0))
                                .children(sheet.map(|sheet| Cut::Middle.text(sheet).font(ty::LABEL).color(c.ink_muted).max_w(100.0))),
                        )
                        .children(headline.map(|headline| if focused { headline.wrap() } else { headline.max_lines(2) }))
                        .children(details),
                ),
        )
}

fn changes_list(s: &State, compare: &Compare, rail: bool) -> El {
    let c = &s.theme.c;
    let entries = compare.entries();
    if entries.is_empty() {
        return col().px(PAD).pt(8.0).pb(PAD).child(text("The two versions hold the same items. Choose another version above.").font(ty::LABEL).color(c.ink_muted).wrap());
    }
    let mut list = col().pb(8.0);
    let mut shown = 0;
    for category in Category::ALL {
        let group: Vec<usize> = (0..entries.len()).filter(|&at| entries[at].category == category).collect();
        if group.is_empty() || shown >= LISTED {
            continue;
        }
        list = list.child(col().px(PAD - space::ROW_PAD).pt(6.0).child(group_label(c, &format!("{}  {}", category.title(), group.len()))));
        for at in group.into_iter().take(LISTED - shown) {
            list = list.child(entry_row(s, compare, at, &entries[at], rail));
            shown += 1;
        }
    }
    if entries.len() > shown {
        list = list.child(col().px(PAD).pt(8.0).child(text(format!("{} more changes. Step through them with J and K.", entries.len() - shown)).font(ty::LABEL).color(c.ink).wrap()));
    }
    crate::shell::chrome::scrolled(list.key("compare-changes").grow(1.0).min_h(0.0))
}

fn pins_list(s: &State, compare: &Compare, k: &Kit) -> El {
    let c = &s.theme.c;
    let add = row().px(PAD).pt(4.0).pb(8.0).child(
        Button::new("Add pin")
            .variant(ButtonVariant::Neutral)
            .on_press(|s: &mut State| s.compare_place())
            .build(k)
            .key("compare-pins-add"),
    );
    let mut pins: Vec<&Pin> = compare.pins().collect();
    pins.sort_by_key(|pin| (pin.resolved, pin.id));
    if pins.is_empty() {
        return col().child(add).child(col().px(PAD).pb(PAD).child(text("No review pins yet. A pin keeps a note at one place of the design, in a file beside the project that KiCad ignores.").font(ty::LABEL).color(c.ink_muted).wrap()));
    }
    let rows = pins.into_iter().map(|pin| {
        let id = pin.id;
        let open = compare.pin == Some(id);
        row().key(format!("compare-review-{id}"))
            .px(PAD - space::ROW_PAD)
            .child(
                row().grow(1.0)
                    .min_w(0.0)
                    .px(space::ROW_PAD)
                    .py(6.0)
                    .gap(8.0)
                    .radius(radius::ROW)
                    .fill(if open { c.active } else { Color::TRANSPARENT })
                    .hover(if open { c.active } else { c.hover })
                    .press(c.pressed)
                    .cursor(Cursor::Pointer)
                    .motion(motion::FAST)
                    .role("button")
                    .label(format!("Review pin {id}: {}", pin.note))
                    .focusable(true)
                    .preserve_focus_on_press(true)
                    .on_press(move |s: &mut State| s.compare_pin_show(id))
                    .child(pin_dot(c, pin, 18.0))
                    .child(
                        col().grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(text(&pin.note).font(ty::LABEL).color(if pin.resolved { c.ink_muted } else { c.ink }).wrap())
                            .child(text(format!("{} \u{b7} {}{}", pin.author, ago(pin.created), if pin.resolved { " \u{b7} resolved" } else { "" })).font(ty::MICRO).color(c.ink_muted)),
                    ),
            )
    });
    col().grow(1.0).min_h(0.0).child(add).child(crate::shell::chrome::scrolled(col().key("compare-pin-list").pb(8.0).children(rows).grow(1.0).min_h(0.0)))
}

fn summary(s: &State, compare: &Compare) -> El {
    let c = &s.theme.c;
    let (title, detail) = match (compare.diff(), compare.loading()) {
        (_, true) => ("Comparing\u{2026}".to_owned(), None),
        (Some(diff), _) => {
            let counts = Status::ALL.into_iter().filter(|&status| diff.count(status) > 0).map(|status| {
                row().gap(6.0).items_center().child(chip(s, status)).child(text(format!("{} {}", diff.count(status), status.word())).font(ty::FIGURE).color(c.ink))
            });
            let title = match diff.entries.len() {
                0 => "Nothing changed".to_owned(),
                1 => "1 change".to_owned(),
                n => format!("{n} changes"),
            };
            (title, Some(row().gap(10.0).flex_wrap().children(counts)))
        }
        (None, _) => ("No comparison".to_owned(), None),
    };
    let sheet = (compare.kind == DocKind::Schematic)
        .then(|| compare.loaded.as_ref().and_then(|loaded| loaded.pages.get(compare.page)))
        .flatten()
        .map(|page| match compare.pages() {
            1 => format!("Sheet {}", page.title),
            pages => format!("Sheet {} \u{b7} {} of {pages} changed", page.title, compare.page + 1),
        })
        .map(|line| Cut::Tail.text(line).font(ty::LABEL).color(c.ink_muted));
    let unsaved = compare.unsaved.then(|| text("Unsaved edits are not compared. Close the comparison, save, then compare again.").font(ty::LABEL).color(c.warning).wrap());
    let waiting = compare.note_waiting().then(|| text("A review note is waiting. Pin it or cancel it before you close.").key("compare-note-waiting").font(ty::LABEL).color(c.ink).wrap());
    let problem = compare.error.clone().or_else(|| compare.review_error.clone()).map(|error| text(error).font(ty::LABEL).color(c.error).wrap());
    col().px(PAD).pt(10.0).pb(8.0).gap(8.0).child(text(title).font(ty::BODY_STRONG).color(c.ink)).children(sheet).children(detail).children(unsaved).children(waiting).children(problem)
}

fn panel(s: &State, compare: &Compare, k: &Kit, height: f32, width: f32) -> El {
    let c = &s.theme.c;
    let wide = panel_width(width);
    let rail = wide < PANEL_W;
    let pins = match compare.open_pins() {
        0 => "Pins".to_owned(),
        n => format!("Pins {n}"),
    };
    let tabs = ["Changes", pins.as_str()];
    let tab = row().px(PAD).pb(6.0).child(
        SegmentedControl::new(&tabs, Some(usize::from(compare.tab == Tab::Pins)))
            .label("List")
            .width(Some(wide - 2.0 * PAD))
            .on_pick(|s: &mut State, index, _| {
                if let Some(compare) = s.vcs.compare.as_mut() {
                    compare.tab = if index == 0 { Tab::Changes } else { Tab::Pins };
                }
            })
            .build(k)
            .key("compare-tab"),
    );
    let body = match compare.tab {
        Tab::Changes => changes_list(s, compare, rail),
        Tab::Pins => pins_list(s, compare, k),
    };
    let keys = |cap: &[&str], label: &str| {
        row().gap(6.0).items_center().child(caps(c, &cap.iter().map(|cap| (*cap).to_owned()).collect::<Vec<_>>())).child(text(label.to_owned()).font(ty::MICRO).color(c.ink_muted))
    };
    let hints = row().px(PAD).h(space::CONTROL).gap(12.0).items_center().child(keys(&["J", "K"], "step")).children((!rail).then(|| keys(&["1\u{2013}4"], "views"))).children((!rail).then(|| keys(&["Space"], "flip"))).child(keys(&["P"], "pin"));
    surface(c)
        .key("compare-panel")
        .absolute(space::EDGE, space::EDGE + space::CONTROL + 8.0)
        .w(wide)
        .h(height)
        .clip_rounded(radius::PANEL)
        .children(documents(compare, k).filter(|_| width < WIDE_HEADER).map(|control| row().px(PAD).pt(PAD).child(control)))
        .child(summary(s, compare))
        .child(tab)
        .child(el().h(0.5).w_full().fill(c.rule))
        .child(col().grow(1.0).min_h(0.0).child(body))
        .child(el().h(0.5).w_full().fill(c.rule))
        .child(hints)
}

pub fn view(s: &State, cx: &mut Cx<State>) -> Option<El> {
    let compare = s.compare()?;
    let c = &s.theme.c;
    let k = kit(c);
    let size = cx.layout_size("compare").unwrap_or([1440.0, 900.0]);
    let lead = space::EDGE.max(crate::shell::titlebar::leading(cx) + 8.0);
    let height = size[1] - 2.0 * space::EDGE - space::CONTROL - 8.0;
    let mut root = el()
        .key("compare")
        .w_full()
        .h_full()
        .fill(c.ground)
        .child(stage(s, compare, size))
        .children(focus_frame(s, compare))
        .children(compare.loaded.is_some().then(|| pins_on_canvas(s, compare)).into_iter().flatten())
        .children(compare.clash.as_deref().map(|clashes| super::super::clash::card(s, clashes, &k, size[0])))
        .children(compare.clash.is_none().then(|| panel(s, compare, &k, height, size[0])))
        .child(el().key("compare-drag").pin(Some(0.0), Some(0.0), Some(0.0), None).h(crate::shell::frame::BAR_H).window_drag())
        .child(match compare.clash {
            Some(_) => super::super::clash::header(s, compare.mode, &k, lead),
            None => header(s, compare, &k, lead, size[0]),
        })
        .children(super::super::clash::ring(s, compare))
        .children(pin_card(s, compare, &k, size))
        .children(draft_card(s, compare, &k, size));
    if let Some(left) = compare.menu.map(|end| lead + if end == End::From { 0.0 } else { 170.0 }) {
        root = root.children(menu(s, compare, left, size[1] * 0.7));
    }
    if compare.loaded.is_none() {
        let (title, line) = match &compare.error {
            Some(error) => ("The comparison did not run".to_owned(), error.clone()),
            None => ("Comparing the two versions".to_owned(), "Git reads the older files, then both versions are drawn.".to_owned()),
        };
        root = root.child(
            row().pin(Some(panel_width(size[0]) + 2.0 * space::EDGE), Some(0.0), Some(0.0), Some(0.0))
                .center()
                .child(col().max_w(420.0).gap(6.0).items_center().child(text(title).font(ty::BODY_STRONG).color(c.ink)).child(text(line).font(ty::LABEL).color(c.ink_muted).wrap())),
        );
    }
    Some(root)
}
