use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::screen::SchItem;

use super::{Draw, Kind, Unfold};
use crate::shell::State;
use crate::shell::palette::form::sheet_of;
use crate::shell::tools::Active;
use crate::shell::View;

pub fn find_bus(s: &State) -> Option<(Kiid, V2)> {
    use kelvin_engine::sch::items::{Line, LineLayer};
    let design = s.engine.as_ref()?.design();
    let doc = design.document(&sheet_of(s).0?).ok()?;
    let buses: Vec<&Line> = design.screen(doc).items.iter().filter_map(|item| match item {
        SchItem::Line(line) if line.layer == LineLayer::Bus => Some(line),
        _ => None,
    }).collect();
    let selected = s.shown_selection();
    let pointer = s.ui.pointer.map(|point| super::world(s, point));
    let margin = (8.0 * super::super::per_point(s)).round() as i32;
    let chosen = match (selected.as_slice(), pointer) {
        ([only], _) if buses.iter().any(|line| line.uuid == *only) => buses.iter().find(|line| line.uuid == *only),
        (_, Some(at)) => buses.iter().find(|line| kelvin_engine::sch::wires::line_hit_test(line, at, margin)),
        _ => None,
    }?;
    Some((chosen.uuid, pointer.unwrap_or(chosen.start)))
}

impl super::Draw {
    pub fn unfold_member(&self) -> Option<&str> {
        self.unfold.as_ref().map(|unfold| unfold.member.as_str())
    }

    pub fn unfold_bus_label(&self, s: &State) -> Option<String> {
        let unfold = self.unfold.as_ref()?;
        let document = sheet_of(s).0?;
        let design = s.engine.as_ref()?.design();
        let doc = design.document(&document).ok()?;
        let screen = design.screen(doc);
        let line = screen.items.iter().find_map(|item| match item {
            SchItem::Line(line) if line.uuid == unfold.bus => Some((line.start, line.end)),
            _ => None,
        })?;
        screen.items.iter().find_map(|item| match item {
            SchItem::Label(label) if label.text.pos == line.0 || label.text.pos == line.1 => Some(label.text.text.clone()),
            _ => None,
        })
    }

    pub fn unfold_status(&self, s: &State) -> Option<String> {
        let member = self.unfold_member()?;
        Some(match self.unfold_bus_label(s) {
            Some(bus) => format!("Unfold {bus} \u{b7} place the {member} label \u{b7} Esc cancels"),
            None => format!("Unfold from bus \u{b7} place the {member} label \u{b7} Esc cancels"),
        })
    }
}

pub(super) fn unfold_start(origin: V2, toward: V2) -> V2 {
    let delta = toward - origin;
    V2::new(origin.x + if delta.x < 0 { -super::BUS_ENTRY } else { super::BUS_ENTRY }, origin.y + if delta.y < 0 { -super::BUS_ENTRY } else { super::BUS_ENTRY })
}

pub fn start_unfold(s: &mut State, bus: Kiid, member: String, at: V2) {
    use kelvin_engine::geom::seg::Seg;
    use kelvin_engine::sch::items::LineLayer;
    use kelvin_engine::sch::screen::SchItem;
    if s.ui.view != View::Schematic || s.sheets.is_none() {
        return;
    }
    let origin = {
        let Some(engine) = s.engine.as_ref() else { return };
        let design = engine.design();
        let Some(doc) = sheet_of(s).0.and_then(|name| design.document(&name).ok()) else { return };
        let line = design.screen(doc).items.iter().find_map(|item| match item {
            SchItem::Line(line) if line.uuid == bus && line.layer == LineLayer::Bus => Some((line.start, line.end)),
            _ => None,
        });
        let Some((start, end)) = line else { return };
        Seg::new(start, end).nearest_point(at)
    };
    super::super::take_over(s);
    s.ui.inspector_open = false;
    let mut tool = Draw::new(Kind::Wire);
    tool.unfold = Some(Unfold { bus, member, at, origin });
    tool.cursor = Some((at, false));
    tool.track(at);
    s.tools.active = Some(Active::SheetDraw(tool));
}
