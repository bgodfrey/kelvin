// Port of KiCad 10.0.8 pcbnew/router/router_tool.cpp (TRACK_WIDTH_MENU: the starting width, the net class values, the
// track width and via size lists, and the custom values) and pcbnew/dialogs/dialog_track_via_size.cpp (the custom track
// width, via diameter and via drill, checked when applied).

use kelvin_engine::core::CommandError;
use kelvin_engine::router::pns_kicad_iface::SizeChoice;
use rune::{Color, Cursor, El, Key, KeyEvent, TextEdit, Tx, col, edit_access, el, icon, row, spacer, text, text_input};
use serde_json::json;

use super::super::chrome::{self, Cut, surface};
use super::super::model::{Units, field_length, length};
use super::super::palette::form::length_nm;
use super::super::{List, State, View};
use super::route;
use crate::theme::{motion, radius, space, text as ty};

const CARD_W: f32 = 300.0;
const VISIBLE_ROWS: f32 = 12.0;

#[derive(Clone, Copy, PartialEq)]
enum Field {
    Width,
    Diameter,
    Drill,
}

impl Field {
    const ALL: [Field; 3] = [Field::Width, Field::Diameter, Field::Drill];

    fn arg(self) -> &'static str {
        match self {
            Field::Width => "width",
            Field::Diameter => "via_diameter",
            Field::Drill => "via_drill",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Field::Width => "Track width",
            Field::Diameter => "Via diameter",
            Field::Drill => "Via drill",
        }
    }

    fn key(self) -> String {
        format!("size-{}", self.arg())
    }
}

pub struct SizeCard {
    entries: Vec<Entry>,
    effective: String,
    custom: bool,
    width: TextEdit,
    diameter: TextEdit,
    drill: TextEdit,
    error: Option<(Field, String)>,
    focus: bool,
    walk: Option<usize>,
}

impl SizeCard {
    fn edit(&mut self, field: Field) -> &mut TextEdit {
        match field {
            Field::Width => &mut self.width,
            Field::Diameter => &mut self.diameter,
            Field::Drill => &mut self.drill,
        }
    }
}

pub fn open(s: &mut State) {
    if s.ui.view != View::Board {
        return;
    }
    let Some(engine) = s.engine.as_ref() else { return };
    let Some((_, board)) = &engine.design().board else { return };
    let meter = match &s.tools.active {
        Some(super::Active::Route(r)) if r.routing() => r.hud.meter(),
        _ => None,
    };
    let net = meter.and_then(|m| m.nets.first().map(|n| n.code)).or(s.net)
        .or_else(|| { let pcb = s.pcb.as_ref()?; pcb.selection_nets(pcb.board(), &s.selected).first().copied() });
    let settings = kelvin_engine::pcb::net_settings::NetSettings::load(engine.project.as_ref().map(|p| &p.file), &board.legacy);
    let class = settings.effective_net_class(net.map_or("", |code| board.net_name(code)));
    let sizes = engine.route_sizes();
    let units = s.doc.cursor.units;
    let shown = |nm: i32| TextEdit::new(field_length(i64::from(nm), units));
    let nm = meter.map_or_else(|| sizes.current_track_width(&class), |m| m.width);
    let mut width = shown(nm);
    width.set_selection(0, width.text.len());
    let rows = Rows { sizes: &sizes, units };
    let mut entries = rows.entries(&class);
    let mut next_class = 2;
    for other in std::iter::once(&settings.default_net_class).chain(settings.net_classes.values()) {
        if other.name() == class.name() || !other.track_width.has() {
            continue;
        }
        let mut other = other.clone();
        other.add_missing_defaults(&settings.default_net_class);
        entries.insert(next_class, Entry {
            key: format!("size-class-{}", other.name()),
            label: format!("{}  {}", other.name(), rows.mm(other.track_width.get())),
            on: false,
            args: json!({ "choice": "custom", "width": other.track_width.get(), "via_diameter": other.via_diameter.get(), "via_drill": other.via_drill.get() }),
        });
        next_class += 1;
    }
    let diameter = shown(sizes.current_via_size(&class));
    let drill = shown(match sizes.current_via_drill(&class) { -1 => class.via_drill.get(), value => value });
    s.tools.pair_card = false;
    s.tools.via_card = None;
    s.tools.sizes = Some(SizeCard {
        entries, effective: rows.mm(nm), custom: sizes.use_custom_track_via,
        width, diameter, drill, error: None, focus: true, walk: None,
    });
}

pub fn close(s: &mut State) {
    s.tools.sizes = None;
}

pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.tools.sizes.is_some() && ev.key == Key::Escape {
        tx.instant();
        close(s);
        return true;
    }
    walk_key(s, ev, tx)
}

struct Entry {
    key: String,
    label: String,
    on: bool,
    args: serde_json::Value,
}

fn walk_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(card) = s.tools.sizes.as_ref() else { return false };
    let walk = card.walk;
    let list = &card.entries;
    match ev.key {
        Key::Down | Key::Up if !list.is_empty() => {
            let next = match (walk, ev.key == Key::Down) {
                (None, true) => 0,
                (None, false) => list.len() - 1,
                (Some(at), true) => (at + 1) % list.len(),
                (Some(at), false) => (at + list.len() - 1) % list.len(),
            };
            tx.instant();
            tx.scroll_into_view(list[next].key.clone());
            if let Some(card) = s.tools.sizes.as_mut() {
                card.walk = Some(next);
            }
            true
        }
        Key::Enter => {
            let Some(entry) = walk.and_then(|at| list.get(at)) else { return false };
            let args = entry.args.clone();
            tx.instant();
            choose(s, args);
            true
        }
        _ => false,
    }
}

fn choose(s: &mut State, args: serde_json::Value) {
    match route::session_step(s, "route.set_sizes", args, "Track and via sizes") {
        Ok(()) => close(s),
        Err(error) => s.say_refusal("Track and via sizes", "route.set_sizes", &error),
    }
}

fn apply(s: &mut State) {
    let units = s.doc.cursor.units;
    let Some(card) = s.tools.sizes.as_mut() else { return };
    if card.error.is_some() {
        return;
    }
    let mut args = json!({ "choice": "custom" });
    for field in Field::ALL {
        match length_nm(&card.edit(field).text, units) {
            Some(nm) if (10_000..=i64::from(i32::MAX)).contains(&nm) => args[field.arg()] = json!(nm),
            _ => {
                card.error = Some((field, format!("{} must be 0.01 to 2147.483647 mm.", field.label())));
                return;
            }
        }
    }
    if let (Some(drill), Some(diameter)) = (args["via_drill"].as_i64(), args["via_diameter"].as_i64()) && drill >= diameter {
        card.error = Some((Field::Drill, format!("Drill size must be at least 0.01 mm and below {} mm.", field_length(diameter, Units::Mm))));
        return;
    }
    match route::session_step(s, "route.set_sizes", args, "Track and via sizes").map_err(CommandError::leading) {
        Ok(()) => close(s),
        Err(CommandError::Argument { name, reason }) => {
            if let Some(card) = s.tools.sizes.as_mut() {
                card.error = Field::ALL.into_iter().find(|f| f.arg() == name).map(|field| (field, reason.into_owned()));
            }
        }
        Err(error) => s.say_refusal("Track and via sizes", "route.set_sizes", &error),
    }
}

struct Rows<'a> {
    sizes: &'a SizeChoice,
    units: Units,
}

impl Rows<'_> {
    fn by_index(&self) -> bool {
        !self.sizes.use_connected_track_width && !self.sizes.use_custom_track_via
    }

    fn mm(&self, nm: i32) -> String {
        let (number, unit) = length(i64::from(nm), self.units);
        format!("{number} {unit}")
    }

    fn entries(&self, class: &kelvin_engine::pcb::netclass::NetClass) -> Vec<Entry> {
        let sizes = self.sizes;
        let by_index = self.by_index();
        let mut list = vec![
            Entry { key: "size-auto".into(), label: "Use starting track width".into(), on: sizes.use_connected_track_width && !sizes.use_custom_track_via, args: json!({ "choice": "auto" }) },
            Entry { key: "size-net-class".into(), label: format!("{}  {}", class.human_readable_name(), self.mm(class.track_width.get())), on: by_index && sizes.track_width_index == 0 && sizes.via_size_index == 0, args: json!({ "choice": "net_class" }) },
        ];
        for (i, &width) in sizes.track_widths.iter().enumerate() {
            let label = if i == 0 { format!("{} width  {}", class.name(), self.mm(class.track_width.get())) } else { format!("Track  {}", self.mm(width)) };
            list.push(Entry { key: format!("size-track-{i}"), label, on: by_index && sizes.track_width_index == i, args: json!({ "choice": "list", "track_width_index": i }) });
        }
        for (i, via) in sizes.via_dimensions.iter().enumerate() {
            let (diameter, drill) = if i == 0 { (class.via_diameter.get(), class.via_drill.get()) } else { (via.diameter, via.drill) };
            let label = if drill > 0 { format!("Via  {} · drill {}", self.mm(diameter), self.mm(drill)) } else { format!("Via  {}", self.mm(diameter)) };
            list.push(Entry { key: format!("size-via-{i}"), label, on: by_index && sizes.via_size_index == i, args: json!({ "choice": "list", "via_size_index": i }) });
        }
        list
    }
}

pub(super) fn menu_row(s: &State, key: String, label: String, on: bool, press: impl Fn(&mut State) + 'static) -> El {
    let c = &s.theme.c;
    row()
        .key(key)
        .h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if on { c.active } else { Color::TRANSPARENT })
        .press(c.pressed).focusable(true)
        .motion(motion::FAST)
        .cursor(Cursor::Pointer)
        .role("menuitem")
        .on_press(press)
        .child(el().w(16.0).children(on.then(|| icon(&rune_kit::glyphs::CHECK, 14.0).color(c.ink))))
        .child(Cut::Tail.text(label).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink))
        .child(spacer())
}

pub(super) fn heading(s: &State, label: &str) -> El {
    let c = &s.theme.c;
    row().h(space::ROW_H).px(space::ROW_PAD).items_center().child(text(label).font(ty::LABEL).color(c.ink_muted))
}

fn field_row(s: &State, card: &SizeCard, field: Field) -> El {
    let c = &s.theme.c;
    let units = s.doc.cursor.units;
    let invalid = card.error.as_ref().is_some_and(|(f, _)| *f == field);
    let input = text_input(match field {
        Field::Width => &card.width,
        Field::Diameter => &card.diameter,
        Field::Drill => &card.drill,
    }, ty::BODY)
    .color(c.ink)
    .key(field.key())
    .label(field.label())
    .invalid(invalid)
    .single_line()
    .grow(1.0)
    .min_w(0.0)
    .caret(c.accent, c.text_selection)
    .on_edit(edit_access(move |s: &mut State| match s.tools.sizes.as_mut() {
        Some(card) => card.edit(field),
        None => &mut s.palette.spare,
    }))
    .on_input_change(move |s: &mut State, _| {
        if let Some(card) = s.tools.sizes.as_mut() {
            card.error = None;
            card.walk = None;
        }
    })
    .on_input_key(|s: &mut State, ev, tx| match ev.key {
        Key::Enter | Key::Down | Key::Up if walk_key(s, ev, tx) => true,
        Key::Enter => {
            tx.instant();
            apply(s);
            true
        }
        Key::Escape => {
            tx.instant();
            close(s);
            true
        }
        _ => false,
    });
    let box_ = row()
        .h(space::FIELD_H)
        .grow(1.0).min_w(0.0)
        .px(8.0)
        .gap(6.0)
        .items_center()
        .fill(c.hover)
        .radius(radius::ROW)
        .border(0.5, if invalid { c.error } else { Color::TRANSPARENT })
        .focus_within_ring(1.0, -1.0, c.accent)
        .child(input)
        .child(text(length(0, units).1).font(ty::LABEL).color(c.ink_muted));
    let label = text(field.label()).font(ty::LABEL).color(c.ink_muted).w(90.0);
    crate::shell::parts::field_row(label, box_, false).h(space::ROW_H).px(space::ROW_PAD)
}

fn custom_button(s: &State, blocked: bool) -> El {
    let button = crate::shell::chrome::button_if(&s.theme.kit, "size-custom-apply", "Use custom values", crate::shell::chrome::Weight::Primary, !blocked);
    if blocked { button } else { button.on_press(apply) }
}

pub fn view(s: &State, card: &SizeCard) -> Option<El> {
    if s.ui.view != View::Board {
        return None;
    }
    let c = &s.theme.c;
    let rows = card.entries.iter().enumerate().map(|(k, entry)| {
        let args = entry.args.clone();
        let row = menu_row(s, entry.key.clone(), entry.label.clone(), entry.on, move |s: &mut State| choose(s, args.clone()));
        if card.walk == Some(k) { row.fill(c.active).border(1.0, c.focus_ring) } else { row }
    });
    let height = (s.ui.window_size[1] - crate::shell::frame::CANVAS_TOP - crate::shell::frame::ABOVE_PALETTE - 272.0).clamp(space::ROW_H, space::ROW_H * VISIBLE_ROWS);
    let list = chrome::glide(List::RouteSizes, chrome::hovered(s, List::RouteSizes), space::ROW_H, card.entries.len(), rows, c);
    let list = chrome::scrolled(col().child(list).shrink().min_h(0.0).max_h(height));
    let error = card.error.as_ref().map(|(_, message)| col().px(space::ROW_PAD).child(text(message).font(ty::LABEL).color(c.error).w_full().wrap()));
    let custom = col()
        .gap(2.0)
        .child(heading(s, if card.custom { "Custom values (in use)" } else { "Custom values" }))
        .children(Field::ALL.into_iter().map(|field| field_row(s, card, field)))
        .children(error)
        .child(row().px(space::ROW_PAD).py(4.0).child(custom_button(s, card.error.is_some())));
    let panel = surface(c)
        .key("size-card")
        .w(CARD_W)
        .padding(space::ROW_PAD)
        .role("menu")
        .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
        .child(row().h(space::ROW_H).px(space::ROW_PAD).items_center().child(text("Track width").font(ty::LABEL_STRONG).color(c.ink)).child(spacer()).child(text(card.effective.clone()).font(ty::FIGURE).color(c.ink)))
        .child(el().h(1.0).mx(space::ROW_PAD).my(4.0).fill(c.rule))
        .child(list)
        .child(el().h(1.0).mx(space::ROW_PAD).my(4.0).fill(c.rule))
        .child(custom);
    Some(row().key("size-card-row").pin(Some(0.0), Some(crate::shell::frame::CANVAS_TOP), Some(0.0), None).justify_center().child(panel))
}

pub fn scene(s: &mut State, kind: &str) {
    s.ui.view = View::Board;
    open(s);
    if kind == "walk" {
        if let Some(card) = s.tools.sizes.as_mut() {
            card.walk = Some(3.min(card.entries.len() - 1));
        }
    }
    if kind == "error" {
        if let Some(card) = s.tools.sizes.as_mut() {
            card.drill = TextEdit::new(&card.diameter.text);
        }
        apply(s);
    }
}

pub fn poll(s: &mut State, tx: &mut Tx) {
    if let Some(card) = s.tools.sizes.as_mut()
        && std::mem::take(&mut card.focus)
    {
        tx.focus_when_shown(Field::Width.key(), true);
    }
}
