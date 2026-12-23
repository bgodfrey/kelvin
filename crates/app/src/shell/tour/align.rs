use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;

use crate::shell::{BOARD, SHEET, State};

const SHEET_IU_NM: f64 = 100.0;
const MAX_POINTS_PER_NM: f64 = 20.0;

#[derive(Clone, Debug)]
pub struct Anchors {
    pub pads: [Kiid; 2],
    pub board: [[f64; 2]; 2],
    pub sheet: [[f64; 2]; 2],
    pub shift: [f64; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub board_per_nm: f64,
    pub window: [[f64; 2]; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Insets {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

pub fn resolve(s: &State) -> Result<Anchors, String> {
    let board = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).map(|(_, board)| board).ok_or("the practice board has no board")?;
    let mut found = Vec::new();
    for reference in ["R1", "D1"] {
        let component = s.doc.components.iter().find(|component| component.reference == reference).ok_or_else(|| format!("{reference} is missing"))?;
        let footprint = component.footprint_id.ok_or_else(|| format!("{reference} has no footprint"))?;
        let pad = board
            .footprints
            .iter()
            .find(|candidate| candidate.uuid == footprint)
            .and_then(|footprint| footprint.pads.iter().find(|pad| pad.number == "2"))
            .ok_or_else(|| format!("{reference} has no pad 2"))?;
        let (pin, _) = s.pin_of(reference, "2").ok_or_else(|| format!("{reference} has no pin 2 on the schematic"))?;
        let at = s.focus_position(pin).ok_or_else(|| format!("{reference} pin 2 is not on a sheet"))?;
        found.push((pad.uuid, [f64::from(pad.pos.x), f64::from(pad.pos.y)], at));
    }
    let [(r1, board_r1, sheet_r1), (d1, board_d1, sheet_d1)] = [found[0], found[1]];
    let shift = [board_r1[0] - sheet_r1[0] * SHEET_IU_NM, board_r1[1] - sheet_r1[1] * SHEET_IU_NM];
    let residual = [board_d1[0] - (sheet_d1[0] * SHEET_IU_NM + shift[0]), board_d1[1] - (sheet_d1[1] * SHEET_IU_NM + shift[1])];
    if residual != [0.0, 0.0] {
        return Err(format!("the schematic wire and the board pads differ by {residual:?} nm at D1"));
    }
    Ok(Anchors { pads: [r1, d1], board: [board_r1, board_d1], sheet: [sheet_r1, sheet_d1], shift })
}

pub fn union_extent(anchors: &Anchors, board: (V2, V2), sheet: (V2, V2)) -> [f64; 4] {
    let sheet = [
        f64::from(sheet.0.x) * SHEET_IU_NM + anchors.shift[0],
        f64::from(sheet.0.y) * SHEET_IU_NM + anchors.shift[1],
        f64::from(sheet.1.x) * SHEET_IU_NM + anchors.shift[0],
        f64::from(sheet.1.y) * SHEET_IU_NM + anchors.shift[1],
    ];
    let board = [f64::from(board.0.x), f64::from(board.0.y), f64::from(board.1.x), f64::from(board.1.y)];
    [board[0].min(sheet[0]), board[1].min(sheet[1]), board[2].max(sheet[2]), board[3].max(sheet[3])]
}

pub fn fit(anchors: &Anchors, extent: [f64; 4], slot: [f64; 2], docked: [f64; 2], insets: Insets) -> Layout {
    let (width, height) = ((extent[2] - extent[0]).max(1.0), (extent[3] - extent[1]).max(1.0));
    let full = [insets.left, insets.top, slot[0] - insets.right, slot[1] - insets.bottom];
    let narrow = [insets.left, insets.top, docked[0] - insets.right, docked[1] - insets.bottom];
    let k = ((narrow[2] - narrow[0]).max(1.0) / width).min((narrow[3] - narrow[1]).max(1.0) / height).clamp(1e-7, MAX_POINTS_PER_NM);
    let half = [width * k / 2.0, height * k / 2.0];
    let centre = [
        ((full[0] + full[2]) / 2.0).clamp(narrow[0] + half[0], (narrow[2] - half[0]).max(narrow[0] + half[0])),
        ((full[1] + full[3]) / 2.0).clamp(narrow[1] + half[1], (narrow[3] - half[1]).max(narrow[1] + half[1])),
    ];
    let middle = [(extent[0] + extent[2]) / 2.0, (extent[1] + extent[3]) / 2.0];
    let at = |board: [f64; 2]| [centre[0] + (board[0] - middle[0]) * k, centre[1] + (board[1] - middle[1]) * k];
    Layout { board_per_nm: k, window: [at(anchors.board[0]), at(anchors.board[1])] }
}

impl State {
    pub(super) fn apply_layout(&mut self, anchors: &Anchors, layout: &Layout) {
        self.canvases[BOARD].pin_to(anchors.board[0], layout.window[0], layout.board_per_nm);
        self.canvases[SHEET].pin_to(anchors.sheet[0], layout.window[0], layout.board_per_nm * SHEET_IU_NM);
        self.canvases[BOARD].fitted = false;
        self.canvases[SHEET].fitted = false;
    }

    pub(super) fn tour_extents(&self) -> Option<((V2, V2), (V2, V2))> {
        let board = self.pcb.as_ref().map(|pcb| pcb.zoom_to_fit_extent())?;
        let sheets = self.sheets.as_ref()?;
        let ids = sheets.items.iter().map(|item| item.uuid).collect();
        let sheet = sheets.bounds(&self.canvases[SHEET].scene, &ids)?;
        Some((board, sheet))
    }
}
