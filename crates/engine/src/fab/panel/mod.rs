mod build;
mod check;
mod features;
mod outline;
mod rules;
mod tabs;
#[cfg(test)]
mod tests;

pub use build::{Panel, build};
pub use check::{Added, Checked, Compared, compare_drc};
pub use outline::Turn;

use crate::kicad11::unplaceable;
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::pcb::board::Board;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::units::mm_to_iu;
use crate::project::project_file::ProjectFile;

use super::FabError;
use super::house::{Copper, House, Limits};
use outline::Prepared;

pub const MOST_BOARDS: u32 = 100;
const SCORE_OVERHANG: i32 = 3_000_000;
const END_MARGIN: i32 = 3_500_000;
const FIDUCIAL_STEP: i32 = 5_000_000;
pub const FIDUCIAL_COPPER: i32 = 1_000_000;
pub const FIDUCIAL_MASK: i32 = 2_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Separation {
    VScore,
    Tabs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rails {
    None,
    TopBottom,
    LeftRight,
    Frame,
}

impl Rails {
    fn top_bottom(self) -> bool {
        matches!(self, Rails::TopBottom | Rails::Frame)
    }

    fn left_right(self) -> bool {
        matches!(self, Rails::LeftRight | Rails::Frame)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    pub columns: u32,
    pub separation: Separation,
    pub gap: i32,
    pub rails: Rails,
    pub rail: i32,
    pub tabs_per_side: u32,
    pub tab_width: i32,
    pub bite_drill: i32,
    pub bite_pitch: i32,
    pub fiducials: bool,
    pub tooling_drill: i32,
    pub quarters: u32,
    pub alternate: bool,
    pub house: House,
}

impl Default for Spec {
    fn default() -> Spec {
        Spec {
            columns: 2,
            separation: Separation::Tabs,
            gap: mm_to_iu(2.0),
            rails: Rails::TopBottom,
            rail: mm_to_iu(5.0),
            tabs_per_side: 2,
            tab_width: mm_to_iu(3.0),
            bite_drill: mm_to_iu(0.5),
            bite_pitch: mm_to_iu(0.8),
            fiducials: true,
            tooling_drill: mm_to_iu(2.0),
            quarters: 0,
            alternate: false,
            house: House::Jlcpcb,
        }
    }
}

pub struct Source<'a> {
    pub name: String,
    pub board: &'a Board,
    pub project: Option<&'a ProjectFile>,
    pub rules: Option<&'a str>,
    pub copies: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    Fail,
    Warn,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub weight: Weight,
    pub text: String,
    pub at: Option<V2>,
}

#[derive(Debug, Clone)]
pub struct Placement {
    pub source: usize,
    pub turn: Turn,
    pub outline: ShapePolySet,
    pub bbox: Box2I,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tab {
    pub board: usize,
    pub other: Option<usize>,
    pub side: Side,
    pub rect: Box2I,
    pub bites: Vec<V2>,
}

pub struct Plan {
    pub placements: Vec<Placement>,
    pub frame: Vec<Box2I>,
    pub tabs: Vec<Tab>,
    pub material: ShapePolySet,
    pub panel: Box2I,
    pub scores: Vec<(V2, V2)>,
    pub fiducials: Vec<V2>,
    pub tooling: Vec<V2>,
    pub back_fiducials: bool,
    pub clearance: i32,
    pub bite_pitch: i32,
    pub limits: Limits,
    pub problems: Vec<Problem>,
}

fn invalid<T>(message: impl Into<String>) -> Result<T, FabError> {
    Err(FabError::Invalid(message.into()))
}

fn millimetres(iu: i64) -> String {
    let text = format!("{:.2}", iu as f64 / 1e6);
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn checked(sources: &[Source], spec: &Spec) -> Result<u32, FabError> {
    let total: u32 = sources.iter().map(|source| source.copies).sum();
    if sources.is_empty() || sources.iter().any(|source| source.copies == 0) {
        return invalid("every board of a panel needs at least one copy");
    }
    if !(1..=MOST_BOARDS).contains(&total) {
        return invalid(format!("a panel takes 1 to {MOST_BOARDS} boards, not {total}"));
    }
    if spec.columns == 0 || spec.columns > total {
        return invalid(format!("{total} boards do not fill {} columns", spec.columns));
    }
    if spec.separation == Separation::Tabs {
        if spec.gap < mm_to_iu(0.5) || spec.gap > mm_to_iu(20.0) {
            return invalid("the routed gap is between 0.5 and 20 mm");
        }
        if spec.tabs_per_side == 0 || spec.tabs_per_side > 8 {
            return invalid("a board side takes 1 to 8 tabs");
        }
        if spec.tab_width < mm_to_iu(1.0) || spec.tab_width > mm_to_iu(20.0) {
            return invalid("a tab is between 1 and 20 mm wide");
        }
        if spec.bite_drill <= 0 || spec.bite_pitch <= 0 {
            return invalid("mouse bite holes need a drill and a pitch above zero");
        }
    }
    if spec.bite_drill > mm_to_iu(10.0) || spec.tooling_drill > mm_to_iu(10.0) {
        return invalid("a drill is at most 10 mm");
    }
    if spec.bite_pitch > mm_to_iu(100.0) {
        return invalid("a bite pitch is at most 100 mm");
    }
    if spec.tooling_drill < 0 {
        return invalid("a tooling drill is not negative");
    }
    if spec.rails != Rails::None && (spec.rail < mm_to_iu(2.0) || spec.rail > mm_to_iu(50.0)) {
        return invalid("a rail is between 2 and 50 mm wide");
    }
    let copper = sources[0].board.copper_layer_count;
    if let Some(other) = sources.iter().find(|source| source.board.copper_layer_count != copper) {
        return invalid(format!("{} has {} copper layers and {} has {copper}: boards of one panel share one stackup", other.name, other.board.copper_layer_count, sources[0].name));
    }
    Ok(total)
}

struct Cell {
    source: usize,
    quarters: u32,
}

fn rows(sources: &[Source], spec: &Spec) -> Vec<Vec<Cell>> {
    let mut rows = Vec::new();
    for (index, source) in sources.iter().enumerate() {
        let mut left = source.copies;
        while left > 0 {
            let count = left.min(spec.columns);
            left -= count;
            rows.push((0..count).map(|column| Cell { source: index, quarters: (spec.quarters + if spec.alternate && column % 2 == 1 { 2 } else { 0 }) % 4 }).collect());
        }
    }
    rows
}

pub fn plan(sources: &[Source], spec: &Spec) -> Result<Plan, FabError> {
    checked(sources, spec)?;
    if let Some(message) = sources.iter().find_map(|source| unplaceable(&source.board.unread(), "this board to a panel")) {
        return Err(FabError::Invalid(message));
    }
    let first = sources[0].board;
    let settings: Vec<BoardDesignSettings> = sources.iter().map(|source| BoardDesignSettings::load(source.project, source.board)).collect();
    let prepared: Vec<Prepared> = sources.iter().map(Prepared::of).collect::<Result<_, _>>()?;
    let limits = spec.house.limits(Copper::of(first));
    let clearance = settings.iter().map(|design| design.copper_edge_clearance).max().unwrap_or(0).max(limits.edge.advised);
    let mut problems = Vec::new();
    let vscore = spec.separation == Separation::VScore;
    let gap = if vscore { 0 } else { spec.gap };
    let layout = rows(sources, spec);
    if vscore {
        if let Some(index) = prepared.iter().position(|board| !board.rectangular) {
            return invalid(format!("V-score cuts straight across the panel and {} does not have a rectangular outline: use tabs", sources[index].name));
        }
        if layout.iter().any(|row| row.len() != spec.columns as usize) {
            return invalid("V-score needs a full grid: every row holds the same number of boards");
        }
    }
    let origin = prepared[0].turned_bbox(spec.quarters % 4).origin();
    let mut placements = Vec::new();
    let mut spans: Vec<(i32, i32, i32)> = Vec::new();
    let mut y = i64::from(origin.y);
    for row in &layout {
        let mut x = i64::from(origin.x);
        let mut height = 0;
        for cell in row {
            let board = &prepared[cell.source];
            let turned = board.turned_bbox(cell.quarters);
            let target = V2::new(coordinate(x)?, coordinate(y)?);
            let turn = Turn { quarters: cell.quarters, delta: target - turned.origin() };
            let outline = turn.poly(&board.outline);
            let bbox = Box2I::new(target, turned.size());
            placements.push(Placement { source: cell.source, turn, outline, bbox });
            x += turned.width() + i64::from(gap);
            height = height.max(turned.height());
        }
        spans.push((coordinate(y)?, coordinate(y + height)?, coordinate(x - i64::from(gap))?));
        y += height + i64::from(gap);
    }
    let grid_right = spans.iter().map(|span| span.2).max().unwrap_or(origin.x);
    let grid_bottom = coordinate(y - i64::from(gap))?;
    if vscore {
        let columns = spec.columns as usize;
        let uneven = placements.iter().enumerate().any(|(index, placement)| {
            let above = &placements[index % columns];
            placement.bbox.left() != above.bbox.left() || placement.bbox.right() != above.bbox.right()
        });
        if uneven {
            return invalid("V-score needs boards of the same width in a column: use tabs for this mix");
        }
    }
    let rail = if spec.rails == Rails::None { 0 } else { spec.rail };
    let reach = |present: bool| if present { gap + rail } else { 0 };
    let left = coordinate(i64::from(origin.x) - i64::from(reach(spec.rails.left_right())))?;
    let right = coordinate(i64::from(grid_right) + i64::from(reach(spec.rails.left_right())))?;
    let top = coordinate(i64::from(origin.y) - i64::from(reach(spec.rails.top_bottom())))?;
    let bottom = coordinate(i64::from(grid_bottom) + i64::from(reach(spec.rails.top_bottom())))?;
    let panel = Box2I::by_corners(V2::new(left, top), V2::new(right, bottom));
    let mut frame = Vec::new();
    if spec.rails.top_bottom() {
        frame.push(Box2I::by_corners(V2::new(left, top), V2::new(right, top + rail)));
        frame.push(Box2I::by_corners(V2::new(left, bottom - rail), V2::new(right, bottom)));
    }
    if spec.rails.left_right() {
        frame.push(Box2I::by_corners(V2::new(left, top), V2::new(left + rail, bottom)));
        frame.push(Box2I::by_corners(V2::new(right - rail, top), V2::new(right, bottom)));
    }
    if !vscore {
        for &(row_top, row_bottom, row_right) in &spans {
            if grid_right - row_right >= gap + mm_to_iu(3.0) {
                frame.push(Box2I::by_corners(V2::new(row_right + gap, row_top), V2::new(grid_right, row_bottom)));
            }
        }
    }
    let pitch = spec.bite_pitch.max(spec.bite_drill.saturating_add(settings[0].hole_to_hole_min).saturating_add(50_000));
    if !vscore && pitch != spec.bite_pitch {
        problems.push(Problem { weight: Weight::Warn, text: format!("mouse bite pitch widened to {} mm to keep the board's {} mm between holes", millimetres(pitch.into()), millimetres(settings[0].hole_to_hole_min.into())), at: None });
    }
    let tabs = if vscore { Vec::new() } else { tabs::place(&placements, &prepared, &frame, spec, pitch, clearance, settings[0].hole_to_hole_min, &mut problems) };
    let material = features::material(&placements, &frame, &tabs);
    let scores = if vscore { scores(&placements, &panel)? } else { Vec::new() };
    let (fiducials, tooling) = marks(spec, &panel, &mut problems);
    let back_fiducials = !fiducials.is_empty() && prepared.iter().any(|board| board.back_parts);
    let mut plan = Plan { placements, frame, tabs, material, panel, scores, fiducials, tooling, back_fiducials, clearance, bite_pitch: pitch, limits, problems };
    check::mechanical(&mut plan, &prepared, sources, spec);
    Ok(plan)
}

fn coordinate(value: i64) -> Result<i32, FabError> {
    i32::try_from(value).ok().filter(|value| value.unsigned_abs() < 2_000_000_000).ok_or_else(|| FabError::Invalid("the panel is larger than a board file can hold".to_string()))
}

fn scores(placements: &[Placement], panel: &Box2I) -> Result<Vec<(V2, V2)>, FabError> {
    let mut across: Vec<i32> = placements.iter().flat_map(|placement| [placement.bbox.left(), placement.bbox.right()]).filter(|&x| x > panel.left() && x < panel.right()).collect();
    let mut down: Vec<i32> = placements.iter().flat_map(|placement| [placement.bbox.top(), placement.bbox.bottom()]).filter(|&y| y > panel.top() && y < panel.bottom()).collect();
    for list in [&mut across, &mut down] {
        list.sort_unstable();
        list.dedup();
    }
    let cut = placements.iter().any(|placement| across.iter().any(|&x| x > placement.bbox.left() && x < placement.bbox.right()) || down.iter().any(|&y| y > placement.bbox.top() && y < placement.bbox.bottom()));
    if cut {
        return invalid("a V-score line would cut through a board: use tabs for this mix");
    }
    Ok(across
        .into_iter()
        .map(|x| (V2::new(x, panel.top() - SCORE_OVERHANG), V2::new(x, panel.bottom() + SCORE_OVERHANG)))
        .chain(down.into_iter().map(|y| (V2::new(panel.left() - SCORE_OVERHANG, y), V2::new(panel.right() + SCORE_OVERHANG, y))))
        .collect())
}

fn marks(spec: &Spec, panel: &Box2I, problems: &mut Vec<Problem>) -> (Vec<V2>, Vec<V2>) {
    let wanted = spec.fiducials || spec.tooling_drill > 0;
    if !wanted {
        return (Vec::new(), Vec::new());
    }
    if spec.rails == Rails::None {
        problems.push(Problem { weight: Weight::Warn, text: "fiducials and tooling holes go on rails, and this panel has none".to_string(), at: None });
        return (Vec::new(), Vec::new());
    }
    let upright = !spec.rails.top_bottom();
    let (long_from, long_to, near, far) = if upright { (panel.top(), panel.bottom(), panel.left(), panel.right()) } else { (panel.left(), panel.right(), panel.top(), panel.bottom()) };
    let point = |along: i32, across: i32| if upright { V2::new(across, along) } else { V2::new(along, across) };
    let (near, far) = (near + spec.rail / 2, far - spec.rail / 2);
    let (start, end) = (long_from + END_MARGIN, long_to - END_MARGIN);
    if i64::from(long_to) - i64::from(long_from) < i64::from(2 * (END_MARGIN + FIDUCIAL_STEP) + FIDUCIAL_STEP) {
        problems.push(Problem { weight: Weight::Warn, text: "the rails are too short for fiducials and tooling holes".to_string(), at: None });
        return (Vec::new(), Vec::new());
    }
    let mut tooling = Vec::new();
    if spec.tooling_drill > 0 {
        if spec.rail < spec.tooling_drill.saturating_add(mm_to_iu(1.0)) {
            problems.push(Problem { weight: Weight::Fail, text: format!("a {} mm tooling hole needs a rail of at least {} mm", millimetres(spec.tooling_drill.into()), millimetres(spec.tooling_drill.saturating_add(mm_to_iu(1.0)).into())), at: None });
        } else {
            tooling = vec![point(start, near), point(end, near), point(start, far), point(end, far)];
        }
    }
    let mut fiducials = Vec::new();
    if spec.fiducials {
        if spec.rail < FIDUCIAL_MASK + mm_to_iu(1.0) {
            problems.push(Problem { weight: Weight::Fail, text: format!("fiducials need a rail of at least {} mm", millimetres((FIDUCIAL_MASK + mm_to_iu(1.0)).into())), at: None });
        } else {
            fiducials = vec![point(start + FIDUCIAL_STEP, near), point(end - FIDUCIAL_STEP, near), point(start + FIDUCIAL_STEP, far)];
        }
    }
    (fiducials, tooling)
}
