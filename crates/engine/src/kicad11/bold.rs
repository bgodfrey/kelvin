// Port of KiCad 11.0.0-rc1 common/eda_text.cpp (GetEffectiveTextPenWidth, MigrateLegacyBoldStrokeWidth).

use crate::sexpr::{List, Node};

use super::view::{self, Kind};

pub(super) const VERSION: i32 = 20260826;
const MULTIPLIER: f64 = 1.6;

pub(super) fn bake(source: &str, kind: Kind) -> String {
    let mark = matches!(kind, Kind::Board | Kind::Footprint);
    rewrite(source, kind, |base| (f64::from(base) * MULTIPLIER).round() as i32, mark)
}

pub(super) fn unbake(source: &str, kind: Kind) -> String {
    rewrite(source, kind, base_width, false)
}

pub(crate) fn base_width(widened: i32) -> i32 {
    ((f64::from(widened) / MULTIPLIER).round() as i32).max(2)
}

fn rewrite(source: &str, kind: Kind, width: impl Fn(i32) -> i32, mark: bool) -> String {
    let root = view::tree(source).expect("the text was parsed before");
    let mut edits = Vec::new();
    collect(&root, kind, &width, mark, &mut edits);
    view::apply(source, edits)
}

fn collect(list: &List, kind: Kind, width: &impl Fn(i32) -> i32, mark: bool, edits: &mut Vec<(std::ops::Range<usize>, String)>) {
    let stroke_bold = list.name() == "font" && list.child("bold").and_then(|bold| bold.atom(0)).is_some_and(|atom| atom.raw == "yes") && list.child("face").is_none();
    if stroke_bold && let Some(thickness) = list.child("thickness").and_then(|child| child.atom(0)) {
        let scale = match kind {
            Kind::Board | Kind::Footprint => 1e6,
            Kind::Schematic | Kind::SymbolLib => 1e4,
        };
        if let Some(value) = thickness.f64().map(|mm| (mm * scale).round() as i32).filter(|value| *value > 1) {
            let text = match kind {
                Kind::Board | Kind::Footprint => crate::pcb::units::format_internal_units(width(value)),
                Kind::Schematic | Kind::SymbolLib => crate::sch::format::format_iu(width(value)),
            };
            edits.push((thickness.span(), text));
            if mark && let Some(bold) = list.child("bold").and_then(|bold| bold.atom(0)) {
                edits.push((bold.span(), "widened".to_owned()));
            }
        }
    }
    for node in &list.items {
        if let Node::List(child) = node {
            collect(child, kind, width, mark, edits);
        }
    }
}
