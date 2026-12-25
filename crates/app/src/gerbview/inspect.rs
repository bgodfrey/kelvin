// Port of KiCad 10.0.8 gerbview/gerber_draw_item.cpp (GetMsgPanelInfo, ShowGBRShape) and gerbview/tools/gerbview_inspection_tool.cpp (ShowDCodes, with D_CODE::ShowApertureType of gerbview/dcode.cpp).

use kelvin_engine::gerber::{ApertureKind, DrawItem, GerberImage, NET_COMPONENT, NET_NET, NET_PAD, Shape};
use kelvin_engine::libeval::units::{EdaDataType, IuScale};
use kelvin_engine::properties::units::message_text_from_value;
use rune::{El, GrowthSpec, col, row, spacer, text};

use super::super::chrome::{face, group_label, icon_button, panel};
use super::super::keymap::Action;
use super::super::model::Units;
use super::super::{State, icons};
use super::net_attributes;
use crate::theme::{Colors, space, text as ty};

const NAME_WIDTH: f32 = 112.0;
const GERB_IU_PER_MM: f64 = 1e5;
const GERB_IU_PER_MILS: f64 = GERB_IU_PER_MM * 0.0254;
pub(super) const GERB_SCALE: IuScale = IuScale::new(GERB_IU_PER_MM);

fn shown(iu: i32, units: Units) -> String {
    message_text_from_value(&GERB_SCALE, units.eda(), f64::from(iu), false, EdaDataType::Distance)
}

fn show_gbr_shape(image: &GerberImage, item: &DrawItem) -> String {
    match &item.shape {
        Shape::Line { .. } => "Line".into(),
        Shape::Arc { .. } => "Arc".into(),
        Shape::Region { .. } => "polygon".into(),
        Shape::Flash { .. } => match image.apertures.get(&item.dcode) {
            Some(a) if a.kind == ApertureKind::Macro => {
                let name = a.macro_index.and_then(|i| image.macros.get(i)).map(|m| format!(" {}", m.name)).unwrap_or_default();
                format!("apt_macro{name}")
            }
            Some(a) => show_spot(a.kind).into(),
            None => "spot_circle".into(),
        },
    }
}

fn show_spot(kind: ApertureKind) -> &'static str {
    match kind {
        ApertureKind::Circle => "spot_circle",
        ApertureKind::Rect => "spot_rect",
        ApertureKind::Oval => "spot_oval",
        ApertureKind::Polygon => "spot_poly",
        ApertureKind::Macro => "apt_macro",
    }
}

fn show_aperture_type(kind: ApertureKind) -> &'static str {
    match kind {
        ApertureKind::Circle => "Round",
        ApertureKind::Rect => "Rect",
        ApertureKind::Oval => "Oval",
        ApertureKind::Polygon => "Poly",
        ApertureKind::Macro => "Macro",
    }
}

pub(super) fn scale(units: Units) -> (f64, &'static str) {
    match units {
        Units::Mm => (GERB_IU_PER_MM, "mm"),
        Units::Mil => (GERB_IU_PER_MILS, "mil"),
        Units::Inch => (GERB_IU_PER_MILS * 1000.0, "in"),
    }
}

pub fn msg_panel_info(s: &State, slot: usize, image: &GerberImage, item: &DrawItem) -> Vec<(String, String)> {
    let mut list = vec![("Type".to_owned(), show_gbr_shape(image, item))];
    let aperture = image.apertures.get(&item.dcode);
    let attribute = match &item.shape {
        Shape::Region { .. } => ("Attribute".to_owned(), item.aperture_function.clone()),
        _ => (format!("D Code {}", item.dcode), aperture.map(|a| a.function.clone()).unwrap_or_default()),
    };
    list.push((attribute.0, if attribute.1.is_empty() { "No attribute".to_owned() } else { attribute.1 }));
    list.push(("Layer".to_owned(), s.gerbview.role_name(slot)));
    let units = s.doc.cursor.units;
    let at = |p: kelvin_engine::geom::V2| format!("({}, {}) {}", shown(p.x, units), shown(p.y, units), units.short_name());
    match &item.shape {
        Shape::Flash { position } => list.push(("Position".to_owned(), at(*position))),
        Shape::Line { start, end } | Shape::Arc { start, end, .. } => {
            list.push(("Start".to_owned(), at(*start)));
            list.push(("End".to_owned(), at(*end)));
        }
        Shape::Region { outline } => {
            let first = outline.first().copied().unwrap_or_default();
            list.push(("Start".to_owned(), at(first)));
            list.push(("End".to_owned(), at(first)));
        }
    }
    let params = image.params_of(item);
    list.push(("Rotation".to_owned(), crate::shell::model::angle_text(params.rotation)));
    list.push(("Polarity".to_owned(), if item.clear { "Clear" } else { "Dark" }.to_owned()));
    let yes = |on: bool| if on { "Yes" } else { "No" };
    list.push(("Mirror".to_owned(), format!("A:{} B:{}", yes(params.mirror_a), yes(params.mirror_b))));
    list.push(("AB axis".to_owned(), if params.swap_axis { "A=Y B=X" } else { "A=X B=Y" }.to_owned()));
    let Some(net) = net_attributes(image, item).filter(|n| n.kind != 0) else { return list };
    let net_msg = if net.kind & NET_NET != 0 { format!("Net: {}", if net.net_name.is_empty() { "<no net>".to_owned() } else { crate::shell::net_name::display_net(&net.net_name) }) } else { String::new() };
    let cmp_pad_msg = if net.kind & NET_PAD != 0 {
        if net.pad_pin_function.is_empty() {
            format!("Cmp: {}  Pad: {}", net.component, net.pad_name)
        } else {
            format!("Cmp: {}  Pad: {}  Fct {}", net.component, net.pad_name, net.pad_pin_function)
        }
    } else if net.kind & NET_COMPONENT != 0 {
        format!("Cmp: {}", net.component)
    } else {
        String::new()
    };
    list.push((net_msg, cmp_pad_msg));
    list
}

pub fn dcode_lines(s: &State) -> Vec<(bool, String)> {
    let g = &s.gerbview;
    let (_, unit) = scale(s.doc.cursor.units);
    let units = s.doc.cursor.units;
    let mut lines = Vec::new();
    for (slot, file) in g.slots.iter().enumerate() {
        let Some(file) = file else { continue };
        let image = &g.files[*file].image;
        let codes: Vec<_> = image.apertures.values().filter(|a| a.in_use || a.defined).collect();
        if codes.is_empty() {
            continue;
        }
        lines.push((true, if g.active == slot { format!("Active layer ({:02})", slot + 1) } else { format!("Layer {:02}", slot + 1) }));
        for a in codes {
            let mut line = format!(
                "D{}   V {} {unit}  H {} {unit}   {}  attribute '{}'",
                a.number,
                shown(a.size.y, units),
                shown(a.size.x, units),
                show_aperture_type(a.kind),
                if a.function.is_empty() { "none" } else { &a.function }
            );
            if !a.defined {
                line.push_str(" (not defined)");
            }
            if a.in_use {
                line.push_str(" (in use)");
            }
            lines.push((false, line));
        }
    }
    lines
}

fn title(c: &Colors, label: &str, key: &str, hide: El) -> El {
    row().key(key.to_owned()).h(space::CONTROL).pl(12.0).pr(4.0).gap(8.0).items_center().child(text(label.to_owned()).font(ty::LABEL_STRONG).color(c.ink)).child(spacer()).child(hide)
}

fn pair_row(c: &Colors, name: &str, value: &str) -> El {
    row().h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(8.0)
        .items_center()
        .child(text(name.to_owned()).font(ty::LABEL).color(c.ink_muted).w(NAME_WIDTH).truncate().help_when_truncated(name.to_owned()))
        .child(text(value.to_owned()).font(ty::LABEL).color(c.ink).truncate().help_when_truncated(value.to_owned()).min_w(0.0).shrink())
}

pub fn item_panel(s: &State) -> Option<El> {
    let c = &s.theme.c;
    let g = &s.gerbview;
    let (file, index) = g.selected?;
    let slot = g.slots.iter().position(|f| *f == Some(file))?;
    let image = &g.files[file].image;
    let pairs = msg_panel_info(s, slot, image, &image.items[index]);
    let hide = icon_button(c, "gerber-item-hide".into(), &icons::PANEL_HIDE, space::ROW_H, false).help("Clear Selection").on_press(|s: &mut State| s.run(Action::ClearSelection));
    Some(
        panel(c)
            .key("gerber-item")
            .w_full()
            .child(face(col(), "gerber-item-face").child(title(c, "Item", "gerber-item-title", hide)).child(col().px(4.0).pb(8.0).children(pairs.iter().map(|(k, v)| pair_row(c, k, v))))),
    )
}

pub fn dcode_panel(s: &State, room: f32) -> El {
    let c = &s.theme.c;
    let lines = dcode_lines(s);
    let hide = icon_button(c, "gerber-dcodes-hide".into(), &icons::PANEL_HIDE, space::ROW_H, false)
        .help("Hide D Codes")
        .help_keys(s.keymap.caps(Action::GerbShowDCodes))
        .on_press(|s: &mut State| s.run(Action::GerbShowDCodes));
    let count = lines.len();
    let rows = col().key("gerber-dcode-rows").growth(GrowthSpec::default()).virtual_rows(count, space::ROW_H, |_: &State, i| format!("gerber-dcode{i}").into(), move |s: &State, i| {
        let c = &s.theme.c;
        match lines.get(i) {
            Some((true, heading)) => group_label(c, heading),
            Some((false, line)) => row().h(space::ROW_H).px(space::ROW_PAD).items_center().child(text(line.clone()).font(ty::FIGURE).color(c.ink).truncate().help_when_truncated(line.clone())),
            None => row(),
        }
    });
    let list = crate::shell::chrome::scrolled(col().px(4.0).pb(4.0).child(rows).max_h((room - space::CONTROL).max(space::ROW_H)));
    panel(c)
        .key("gerber-dcodes")
        .w_full()
        .child(face(col(), "gerber-dcodes-face").child(title(c, "D Codes", "gerber-dcodes-title", hide)).child(list))
}

pub fn right(s: &State, room: f32) -> El {
    if let Some(export) = super::export::panel(s, room) {
        return col().child(export);
    }
    if let Some(draw) = super::draw_params::panel(s) {
        return col().child(draw);
    }
    if let Some(print) = super::print::panel(s) {
        return col().child(print);
    }
    let item = item_panel(s);
    let used = if item.is_some() { rune::memo::layout_size("gerber-item").map_or(space::CONTROL, |[_, h]| h) + 8.0 } else { 0.0 };
    col().children(item).children(s.gerbview.dcodes_open.then(|| dcode_panel(s, room - used)))
}
