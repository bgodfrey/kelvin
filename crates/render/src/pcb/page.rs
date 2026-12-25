// Port of KiCad 10.0.8 pcbnew/pcb_edit_frame.cpp (SetPageSettings) and pcbnew/pcb_draw_panel_gal.cpp (SetDrawingSheet, the LAYER_DRAWINGSHEET visibility): the drawing sheet of the board view, and its page limits (PCBNEW_SETTINGS::m_ShowPageLimits).

use std::sync::Arc;

use kelvin_engine::drawing_sheet::PageInfo;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::units::IU_PER_MM;
use kelvin_engine::project::drawing_sheet::DrawingSheet;
use kelvin_engine::settings::layer_ids::{LAYER_DRAWINGSHEET, LAYER_PAGE_LIMITS};

use super::color::RenderSettings;
use super::layers::Visibility;
use crate::gerber::{PageLook, SheetVars};

#[derive(Clone, Debug)]
pub struct BoardPage {
    sheet: Option<Arc<DrawingSheet>>,
    info: PageInfo,
    vars: SheetVars,
}

fn rgba(settings: &RenderSettings, layer: i32) -> [f64; 4] {
    let c = settings.layer_color(layer);
    [c.r, c.g, c.b, c.a]
}

impl BoardPage {
    pub fn of(board: &Board, sheet: Option<Arc<DrawingSheet>>, file_name: &str) -> BoardPage {
        BoardPage {
            sheet,
            info: board.sheet_page_info(),
            vars: SheetVars {
                title_block: board.title_block.clone(),
                project: board.project.as_ref().map(|project| project.vars.clone()).unwrap_or_default(),
                properties: board.properties.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                file_name: file_name.to_owned(),
                variant_name: board.current_variant.clone(),
                variant_description: board.get_variant_description(&board.current_variant).to_string(),
            },
        }
    }

    pub fn look(&self, visibility: &Visibility, show_limits: bool, flipped: bool, settings: &RenderSettings) -> Option<PageLook> {
        visibility.is_view_layer_visible(LAYER_DRAWINGSHEET).then(|| PageLook {
            sheet: self.sheet.clone(),
            info: self.info,
            vars: self.vars.clone(),
            iu_per_mm: IU_PER_MM,
            limits: show_limits,
            mirrored: flipped,
            line: rgba(settings, LAYER_DRAWINGSHEET),
            limits_color: rgba(settings, LAYER_PAGE_LIMITS),
        })
    }
}
