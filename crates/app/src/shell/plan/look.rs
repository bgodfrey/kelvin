// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/backplane/plan_view_item.cpp (ViewDraw, CorridorColor,
// PlaneColor, ProblemText): what the plan view draws, worked out once for each state of the board.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use kelvin_engine::core::Engine;
use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::board_bbox::board_edges_bbox;
use kelvin_engine::pcb::board_outline::board_polygon_outlines;
use kelvin_engine::pcb::design_settings::BoardDesignSettings;
use kelvin_engine::pcb::footprint_courtyard::courtyard;
use kelvin_engine::pcb::item_bbox::footprint_bbox;
use kelvin_engine::pcb::layer::{B_CRTYD, B_CU, F_CRTYD, PcbLayerId};
use kelvin_engine::pcb::net_settings::NetSettings;
use kelvin_engine::pcb::plan::{Audit, BoardPlan, Corridor, ItemProgress, Plane, Progress, TrackSpace};

use crate::shell::State;

const PALETTE: [[u8; 3]; 10] = [
    [0xe8, 0xa3, 0x3d],
    [0xd9, 0x53, 0x4f],
    [0x3b, 0x7d, 0xdd],
    [0x2b, 0xb3, 0xa3],
    [0x9a, 0xa3, 0xa3],
    [0x9b, 0x6b, 0xd3],
    [0x6d, 0xbf, 0x4b],
    [0xe3, 0x6f, 0xa7],
    [0xc0, 0x58, 0x3a],
    [0x5a, 0x8f, 0xd0],
];
const HASH_SEED: u64 = 0xc70f_6907;
const HASH_FACTOR: u64 = 0xc6a4_a793_5bd1_e995;

pub struct Part {
    pub reference: String,
    pub bounds: Box2I,
    pub rings: Vec<Vec<V2>>,
    pub done: f64,
}

pub struct Look {
    pub plan: Arc<BoardPlan>,
    pub audit: Audit,
    pub progress: Progress,
    pub edges: Box2I,
    pub outline: Vec<Vec<V2>>,
    pub holes: Vec<Vec<V2>>,
    pub parts: Vec<Part>,
    pub pads: HashMap<(String, String), Vec<V2>>,
}

fn part(board: &Board, progress: &Progress, footprint: &kelvin_engine::pcb::footprint::Footprint) -> Option<Part> {
    let court = courtyard(footprint, if footprint.layer == B_CU { B_CRTYD } else { F_CRTYD });
    let rings: Vec<Vec<V2>> = (0..court.outline_count()).map(|index| court.coutline(index).cpoints().to_vec()).collect();
    let bounds = if rings.is_empty() { footprint_bbox(board, footprint, false)? } else { court.bbox(0) };
    let done = progress.parts.get(footprint.reference()).filter(|count| count.all > 0).map_or(0.0, |count| f64::from(count.done) / f64::from(count.all));
    Some(Part { reference: footprint.reference().to_owned(), bounds, rings, done })
}

impl Look {
    fn new(engine: &Engine) -> Option<Look> {
        let (_, board) = engine.design().board.as_ref()?;
        let plan = Arc::clone(&board.plan);
        let project = engine.project.as_ref().map(|project| &project.file);
        let design = BoardDesignSettings::load(project, board);
        let space = TrackSpace::of(&NetSettings::load(project, &board.legacy), design.track_min_width, design.min_clearance);
        let audit = Audit::run(&plan, board, space);
        let progress = Progress::run(&plan, board, engine.design().connectivity(), &audit);
        let (_, outlines) = board_polygon_outlines(board, true);
        let outline = (0..outlines.outline_count()).map(|index| outlines.coutline(index).cpoints().to_vec()).collect();
        let holes = (0..outlines.outline_count()).flat_map(|index| (0..outlines.hole_count(index)).map(move |hole| (index, hole)));
        let holes = holes.map(|(index, hole)| outlines.chole(index, hole).cpoints().to_vec()).collect();
        let area = |part: &Part| part.bounds.width() as f64 * part.bounds.height() as f64;
        let mut parts: Vec<Part> = board.footprints.iter().filter_map(|footprint| part(board, &progress, footprint)).collect();
        parts.sort_by(|a, b| area(b).total_cmp(&area(a)));
        let mut pads: HashMap<(String, String), Vec<V2>> = HashMap::new();
        for footprint in &board.footprints {
            for pad in footprint.pads.iter().filter(|pad| pad.net > 0) {
                pads.entry((footprint.reference().to_owned(), board.net_name(pad.net).to_owned())).or_default().push(pad.pos);
            }
        }
        Some(Look { plan, audit, progress, edges: board_edges_bbox(board), outline, holes, parts, pads })
    }

    pub fn problem(&self, item: &ItemProgress) -> String {
        let count = item.problem_count();
        if let Some(warning) = item.problems.first().and_then(|index| self.audit.warnings.get(*index)) {
            let more = if count > 1 { format!(" (+{} more)", count - 1) } else { String::new() };
            return format!("{}{more}", warning.text);
        }
        if item.drc > 0 {
            return format!("{} DRC errors on its nets", item.drc);
        }
        if item.unrouted > 0 { format!("{} nets still unrouted", item.unrouted) } else { String::new() }
    }

    pub fn corridor_color(&self, corridor: &Corridor) -> [f32; 3] {
        let key = if corridor.group.is_empty() { &corridor.id } else { &corridor.group };
        self.plan.group(&corridor.group).and_then(|group| parsed(&group.color)).unwrap_or_else(|| picked(key))
    }
}

pub fn plane_color(plane: &Plane) -> [f32; 3] {
    parsed(&plane.color).unwrap_or_else(|| picked(&plane.net))
}

fn unit(color: [u8; 3]) -> [f32; 3] {
    color.map(|part| f32::from(part) / 255.0)
}

fn parsed(hex: &str) -> Option<[f32; 3]> {
    let digits = hex.strip_prefix('#').filter(|digits| digits.len() == 6)?;
    let [_, red, green, blue] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
    Some(unit([red, green, blue]))
}

fn picked(key: &str) -> [f32; 3] {
    unit(PALETTE[(string_hash(key.as_bytes()) % PALETTE.len() as u64) as usize])
}

fn string_hash(bytes: &[u8]) -> u64 {
    let mix = |value: u64| value ^ (value >> 47);
    let words = bytes.chunks_exact(8);
    let rest = words.remainder();
    let mut hash = HASH_SEED ^ (bytes.len() as u64).wrapping_mul(HASH_FACTOR);
    for word in words {
        let word = u64::from_le_bytes(word.try_into().expect("eight bytes"));
        hash = (hash ^ mix(word.wrapping_mul(HASH_FACTOR)).wrapping_mul(HASH_FACTOR)).wrapping_mul(HASH_FACTOR);
    }
    if !rest.is_empty() {
        let word = rest.iter().rev().fold(0, |word, byte| (word << 8) | u64::from(*byte));
        hash = (hash ^ word).wrapping_mul(HASH_FACTOR);
    }
    mix(mix(hash).wrapping_mul(HASH_FACTOR))
}

thread_local! {
    static KEPT: RefCell<Option<(u64, Arc<Board>, Arc<Look>)>> = const { RefCell::new(None) };
}

pub fn look(s: &State) -> Option<Arc<Look>> {
    let engine = s.engine.as_ref()?;
    let board = engine.design().board_snapshot()?;
    let revision = engine.revision();
    KEPT.with_borrow_mut(|kept| {
        if let Some((of, held, look)) = kept && *of == revision && Arc::ptr_eq(held, &board) {
            return Some(Arc::clone(look));
        }
        let look = Arc::new(Look::new(engine)?);
        *kept = Some((revision, board, Arc::clone(&look)));
        Some(look)
    })
}

pub fn layer_name(s: &State) -> String {
    PcbLayerId(i32::from(s.doc.active_layer.0)).standard_name()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_takes_the_colour_that_the_c_library_s_hash_gives_it() {
        let hashes = [("g-1", 17_853_663_776_140_685_878), ("GND", 7_381_616_630_775_041_732), ("/DDR/DQ_LANE0", 14_984_756_056_182_719_133), ("abcdefgh", 8_664_279_048_047_335_611)];
        for (name, hash) in hashes {
            assert_eq!(string_hash(name.as_bytes()), hash, "{name}");
        }
    }
}
