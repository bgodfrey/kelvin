// Port of KiCad 10.0.8 eeschema/dialogs/dialog_lib_symbol_properties_base.cpp: the tabs, fields grid and buttons of the dialog in Kelvin's look.

use rune::{El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize, SegmentedControl, TextInput};

use super::fields;
use super::{ATTRIBUTES, BODY, LibProperties, POWER, TITLE, Tab};
use crate::shell::State;
use crate::shell::chrome::{Cut, group_label};
use crate::shell::dialog_shell;
use crate::theme::{Colors, space, text as ty};
use kelvin_engine::sch::connectivity::design::letter_sub_reference;

const WIDTH: f32 = 1240.0;
const HEIGHT: f32 = 720.0;
const TABS_H: f32 = 52.0;
const ROW_H: f32 = 36.0;
const LABEL_W: f32 = 160.0;

fn input(p: &LibProperties, edit: &rune::TextEdit, key: String, label: &str, width: Option<f32>, on_edit: impl for<'a> Fn(&'a mut State) -> &'a mut rune::TextEdit + 'static) -> El {
    TextInput::new(edit).width(width).label(label.to_owned()).text_style(ty::FIGURE).height(28.0).on_edit(on_edit).build(&p.kit).key(key)
}

fn labelled(c: &Colors, label: &'static str, field: El) -> El {
    row().min_h(ROW_H).gap(12.0).items_center().child(text(label).font(ty::LABEL).color(c.ink).w(LABEL_W).shrink()).child(field)
}

fn flag(p: &LibProperties, on: bool, label: &'static str, key: &'static str, disabled: bool, press: impl Fn(&mut State) + 'static) -> El {
    Checkbox::new(on).label(label).disabled(disabled).on_toggle(press).build(&p.kit).key(key)
}

fn choice(p: &LibProperties, labels: &[&str], at: usize, key: &'static str, pick: impl Fn(&mut State, usize) + Clone + 'static) -> El {
    SegmentedControl::new(labels, Some(at)).label(key).fit().on_pick(move |s: &mut State, index, _| pick(s, index)).build(&p.kit).key(key)
}

fn general(p: &LibProperties, c: &Colors) -> El {
    let name = input(p, &p.name, "libprops-name".into(), "Symbol name", Some(420.0), super::name_edit);
    let parent = p.derived.then(|| labelled(c, "Derive from symbol", input(p, &p.parent, "libprops-parent".into(), "Derive from symbol", Some(420.0), super::parent_edit)));
    let keywords = input(p, &p.keywords, "libprops-keywords".into(), "Keywords", Some(420.0), super::keywords_edit);
    let power = choice(p, &POWER, p.power, "libprops-power", |s, index| s.lib_properties_power(index));
    let attributes = ATTRIBUTES.iter().enumerate().map(|(at, (label, key))| flag(p, p.exclude[at], label, key, p.is_power(), move |s: &mut State| s.lib_properties_exclude(at)));
    let offset = row().gap(8.0).items_center().child(flag(p, p.inside, "Place pin names inside", "libprops-inside", false, |s| s.lib_properties_flip("inside"))).children(p.inside.then(|| {
        row()
            .gap(8.0)
            .items_center()
            .child(text("Position offset").font(ty::LABEL).color(c.ink_muted))
            .child(input(p, &p.offset, "libprops-offset".into(), "Position offset", Some(90.0), super::offset_edit))
            .child(text(p.length_unit()).font(ty::LABEL).color(c.ink_muted))
    }));
    col()
        .gap(4.0)
        .px(24.0)
        .py(12.0)
        .child(labelled(c, "Symbol name", name))
        .children(parent)
        .child(labelled(c, "Keywords", keywords))
        .child(group_label(c, "Symbol type"))
        .child(row().px(0.0).child(power))
        .child(group_label(c, "Attributes"))
        .children(attributes)
        .children(p.is_power().then(|| text("A power symbol is excluded from all of these.").font(ty::MICRO).color(c.ink_muted)))
        .child(group_label(c, "Pin text options"))
        .child(flag(p, p.numbers, "Show pin numbers", "libprops-numbers", false, |s| s.lib_properties_flip("numbers")))
        .child(flag(p, p.names, "Show pin names", "libprops-names", false, |s| s.lib_properties_flip("names")))
        .child(offset)
}

fn field_row(p: &LibProperties, c: &Colors, at: usize) -> El {
    let draft = &p.fields[at];
    let name: El = if draft.mandatory {
        row().w(fields_w::NAME).shrink().items_center().px(space::ROW_PAD).child(Cut::Middle.text(draft.name.text.clone()).font(ty::LABEL).color(c.ink))
    } else {
        input(p, &draft.name, format!("libprops-field-name-{at}"), "Field name", Some(fields_w::NAME), move |s| fields::name_edit(s, at))
    };
    let value = input(p, &draft.text, format!("libprops-field-text-{at}"), "Field value", None, move |s| fields::text_edit(s, at)).grow(1.0).min_w(fields_w::VALUE_MIN);
    let tick = |on: bool, key: &'static str, label: &'static str, which: &'static str| {
        row().w(fields_w::FLAG).shrink().justify_center().child(Checkbox::new(on).label(label).hide_label().on_toggle(move |s: &mut State| s.lib_properties_field_flag(at, which)).build(&p.kit).key(format!("{key}-{at}")))
    };
    let align = |labels: &[&str], current: usize, vertical: bool, key: &'static str| {
        let pick = move |s: &mut State, index: usize, _: &mut rune::Tx| s.lib_properties_field_align(at, vertical, index);
        let help = if vertical { "Vertical alignment: top, centre or bottom" } else { "Horizontal alignment: left, centre or right" };
        row().w(fields_w::ALIGN).shrink().items_center().child(SegmentedControl::new(labels, Some(current)).label(key).fit().on_pick(pick).build(&p.kit).key(format!("{key}-{at}")).help(help))
    };
    let size = input(p, &draft.size, format!("libprops-field-size-{at}"), "Text size", Some(fields_w::SIZE), move |s| fields::size_edit(s, at));
    let actions = row().w(fields_w::ACTIONS).shrink().gap(2.0).items_center().children((!draft.mandatory).then(|| {
        let small = |label: &'static str, key: &'static str, press: fn(&mut State, usize)| Button::new(label).variant(ButtonVariant::Ghost).control_size(ControlSize::Regular).on_press(move |s: &mut State| press(s, at)).build(&p.kit).key(format!("{key}-{at}"));
        row()
            .gap(2.0)
            .child(small("Up", "libprops-field-up", |s, at| s.lib_properties_move_field(at, false)))
            .child(small("Down", "libprops-field-down", |s, at| s.lib_properties_move_field(at, true)))
            .child(small("Delete", "libprops-field-delete", |s, at| s.lib_properties_delete_field(at)))
    }));
    let changed = draft.original.is_none() || draft.changed(p.display);
    row()
        .key(format!("libprops-field-{at}"))
        .min_h(ROW_H)
        .px(12.0)
        .gap(6.0)
        .items_center()
        .fill(if changed { c.accent_wash } else { rune::Color::TRANSPARENT })
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(name)
        .child(value)
        .child(tick(draft.visible, "libprops-show", "Show", "visible"))
        .child(tick(draft.show_name, "libprops-show-name", "Show name", "show_name").w(fields_w::WIDE_FLAG))
        .child(align(&["Left", "Centre", "Right"], draft.h, false, "libprops-h"))
        .child(align(&["Top", "Centre", "Bottom"], draft.v, true, "libprops-v"))
        .child(tick(draft.italic, "libprops-italic", "Italic", "italic"))
        .child(tick(draft.bold, "libprops-bold", "Bold", "bold"))
        .child(tick(draft.vertical, "libprops-vertical", "Rotated to vertical", "vertical"))
        .child(size)
        .child(actions)
}

mod fields_w {
    pub const NAME: f32 = 124.0;
    pub const FLAG: f32 = 46.0;
    pub const WIDE_FLAG: f32 = 64.0;
    pub const ALIGN: f32 = 208.0;
    pub const SIZE: f32 = 64.0;
    pub const ACTIONS: f32 = 156.0;
    pub const VALUE_MIN: f32 = 144.0;
}

fn fields_tab(p: &LibProperties, c: &Colors, room_w: f32, room_h: f32) -> El {
    let head = |title: &str, width: Option<f32>| {
        let cell = match width {
            Some(width) => row().w(width).shrink(),
            None => row().grow(1.0).min_w(fields_w::VALUE_MIN),
        };
        cell.child(Cut::Middle.text(title.to_owned()).font(ty::MICRO).color(c.ink_muted))
    };
    let heads = row()
        .h(28.0)
        .px(12.0)
        .gap(6.0)
        .items_center()
        .border_sides([0.0, 0.0, 0.5, 0.0], c.edge)
        .child(head("Name", Some(fields_w::NAME)))
        .child(head("Value", None))
        .child(head("Show", Some(fields_w::FLAG)))
        .child(head("Show name", Some(fields_w::WIDE_FLAG)))
        .child(head("Horizontal", Some(fields_w::ALIGN)))
        .child(head("Vertical", Some(fields_w::ALIGN)))
        .child(head("Italic", Some(fields_w::FLAG)))
        .child(head("Bold", Some(fields_w::FLAG)))
        .child(head("Rotated", Some(fields_w::FLAG)))
        .child(head(&format!("Size ({})", p.length_unit()), Some(fields_w::SIZE)))
        .child(el().w(fields_w::ACTIONS).shrink());
    let rows = crate::shell::chrome::scrolled(col().key("libprops-fields").grow(1.0).min_h(0.0)).children((0..p.fields.len()).map(|at| field_row(p, c, at)));
    let need = 24.0 + fields_w::NAME + fields_w::VALUE_MIN + fields_w::FLAG + fields_w::WIDE_FLAG + 2.0 * fields_w::ALIGN + 3.0 * fields_w::FLAG + fields_w::SIZE + fields_w::ACTIONS + 60.0;
    let area_h = (room_h - TABS_H - 48.0).max(28.0);
    let scrolled = col().w(room_w.max(need)).h(area_h).child(heads).child(rows);
    let add = row()
        .h(48.0)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .child(Button::new("Add field").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(|s: &mut State| s.lib_properties_add_field()).build(&p.kit).key("libprops-add-field"))
        .child(Button::new("Edit Simulation Model…").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(|s: &mut State| s.lib_properties_edit_sim_model()).build(&p.kit).key("libprops-sim-model"));
    col().grow(1.0).min_h(0.0).child(col().key("libprops-fields-scroll").scroll_x().scroll_edge_fade(24.0).w_full().h(area_h).child(scrolled)).child(add)
}

fn list(p: &LibProperties, c: &Colors, which: &'static str, edits: &[rune::TextEdit], label: &'static str, edit_of: fn(&mut State, usize) -> &mut rune::TextEdit, add_label: &'static str, hint: Option<&'static str>) -> El {
    let rows = edits.iter().enumerate().map(|(at, edit)| {
        row()
            .key(format!("libprops-{which}-{at}"))
            .gap(8.0)
            .items_center()
            .min_h(ROW_H)
            .child(input(p, edit, format!("libprops-{which}-edit-{at}"), label, Some(460.0), move |s| edit_of(s, at)))
            .child(Button::new("Delete").variant(ButtonVariant::Ghost).control_size(ControlSize::Regular).on_press(move |s: &mut State| s.lib_properties_list(which, false, at)).build(&p.kit).key(format!("libprops-{which}-delete-{at}")))
    });
    col()
        .gap(4.0)
        .px(24.0)
        .py(12.0)
        .children(hint.map(|hint| text(hint).font(ty::LABEL).color(c.ink_muted)))
        .children(rows)
        .child(row().py(6.0).child(Button::new(add_label).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(move |s: &mut State| s.lib_properties_list(which, true, 0)).build(&p.kit).key(format!("libprops-{which}-add"))))
}

fn units(p: &LibProperties, c: &Colors) -> El {
    if p.derived {
        return col().px(24.0).py(16.0).child(text("A derived symbol takes its units and body styles from its parent symbol.").font(ty::LABEL).color(c.ink_muted));
    }
    let count = TextInput::new(&p.unit_count)
        .width(Some(80.0))
        .label("Number of units".to_owned())
        .text_style(ty::FIGURE)
        .height(28.0)
        .on_edit(super::unit_count_edit)
        .on_change(|s: &mut State, _| s.lib_properties_unit_count())
        .build(&p.kit)
        .key("libprops-unit-count");
    let many = p.unit_names.len() > 1;
    let names = p.unit_names.iter().enumerate().map(|(at, edit)| {
        let letter = letter_sub_reference(at as i32 + 1, u32::from(b'A'));
        let field = TextInput::new(edit)
            .width(Some(320.0))
            .label(format!("Unit {letter} display name"))
            .placeholder(format!("Unit {letter}"))
            .text_style(ty::FIGURE)
            .height(28.0)
            .on_edit(move |s| super::unit_name_edit(s, at))
            .build(&p.kit)
            .key(format!("libprops-unit-name-{at}"));
        row()
            .gap(12.0)
            .items_center()
            .min_h(ROW_H)
            .child(text(format!("Unit {letter}")).font(ty::LABEL).color(c.ink_muted).w(LABEL_W).shrink())
            .child(field)
    });
    let styles = choice(p, &BODY, p.body, "libprops-body", |s, index| s.lib_properties_body(index));
    let custom = (p.body == 2).then(|| list(p, c, "body", &p.body_names, "Body style name", super::body_name_edit, "Add body style", Some("Each body style needs a name; two at least.")));
    col()
        .gap(4.0)
        .px(24.0)
        .py(12.0)
        .child(labelled(c, "Number of units", count))
        .child(flag(p, p.interchangeable, "All units are interchangeable", "libprops-interchangeable", !many, |s| s.lib_properties_flip("interchangeable")))
        .children(many.then(|| group_label(c, "Unit display names (optional)")))
        .children(many.then(|| col().gap(2.0).children(names)))
        .child(group_label(c, "Body styles"))
        .child(row().child(styles))
        .children(custom)
}

fn tab_body(s: &State, p: &LibProperties, c: &Colors, w: f32, h: f32) -> El {
    match p.tab {
        Tab::General => crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0)).child(general(p, c)),
        Tab::Fields => fields_tab(p, c, w, h),
        Tab::Units => crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0)).child(units(p, c)),
        Tab::Filters => crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0)).child(list(p, c, "filters", &p.filters, "Footprint filter", super::filter_edit, "Add filter", Some("A filter limits the footprints that the chooser offers for this symbol. * and ? match.")).child(el())),
        Tab::Jumpers => crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0)).child(
            col().child(row().px(24.0).py(12.0).child(flag(p, p.jumpers, "All pins with duplicate numbers are jumpers", "libprops-jumpers", false, |s| s.lib_properties_flip("jumpers")))).child(list(
                p,
                c,
                "groups",
                &p.groups,
                "Jumper pin group",
                super::group_edit,
                "Add group",
                Some("Explicit jumper pin groups: the pin numbers of one group, separated by commas."),
            )),
        ),
        Tab::Simulation => match p.sim.as_deref() {
            Some(sim) => col().grow(1.0).min_h(0.0).child(crate::sim_model_dialog::content(s, sim)).children(sim.error.clone().map(|error| row().px(24.0).py(8.0).child(text(error).font(ty::LABEL).color(c.error).wrap()))),
            None => col().grow(1.0).min_h(0.0).px(24.0).py(12.0).gap(12.0).child(text("The simulation model could not be opened.").font(ty::BODY).color(c.ink_muted)).child(row().child(Button::new("Edit Simulation Model…").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(|s: &mut State| s.lib_properties_edit_sim_model()).build(&p.kit).key("libprops-sim-model-retry"))),
        },
    }
}

pub fn view(s: &State, p: &LibProperties, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let labels: Vec<&str> = Tab::ALL.iter().map(|tab| match tab {
        Tab::Units if window[0] < WIDTH => "Units and styles",
        Tab::Filters if window[0] < WIDTH => "Filters",
        _ => tab.label(),
    }).collect();
    let at = Tab::ALL.iter().position(|tab| *tab == p.tab).unwrap_or(0);
    let tabs = row().h(TABS_H).px(16.0).items_center().border_sides([0.0, 0.0, 0.5, 0.0], c.rule).child(
        SegmentedControl::new(&labels, Some(at)).label("Symbol properties section").fit().on_pick(|s: &mut State, index, _| s.lib_properties_tab(Tab::ALL[index])).build(&p.kit).key("libprops-tabs"),
    );
    let width = dialog_shell::Width::Fixed(WIDTH);
    let (w, body_max) = dialog_shell::fit(window, &width, space::HEADER_H, space::DIALOG_FOOTER_H);
    let h = (HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H).min(body_max);
    let content = col().w_full().h_full().min_h(0.0).child(tabs).child(tab_body(s, p, c, w, h));
    let spec = dialog_shell::Spec {
        key: "lib-properties",
        scrim: "lib-properties-scrim",
        content: "lib-properties-content",
        subject: Some(format!("{} \u{b7} {}", p.library, p.symbol)),
        width,
        height_hint: Some(h),
        ..crate::dialogs::sheet_spec(TITLE, State::close_lib_properties)
    };
    let (summary, error) = match &p.status {
        Some((message, error)) => (Some(message.clone()), *error),
        None => (None, false),
    };
    let footer = dialog_shell::Footer::Actions {
        summary,
        error,
        extra: Vec::new(),
        cancel: Some(("Cancel", State::close_lib_properties)),
        primary: dialog_shell::Primary::Ready { key: "libprops-ok".to_owned(), label: "Save properties".to_owned(), press: State::lib_properties_ok },
    };
    dialog_shell::dialog(s, window, spec, dialog_shell::Body::Fill(content), footer)
}
