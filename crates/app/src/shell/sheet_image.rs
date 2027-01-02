// Port of KiCad 10.0.8 eeschema/tools/sch_editor_control.cpp (SCH_EDITOR_CONTROL::DrawSheetOnClipboard: the whole page of the sheet with its drawing sheet, as an image on the clipboard) and its renderSelectionToImageForClipboard (at most 300 pixels per inch and 5,600 pixels on the longer side).

use kelvin_engine::geom::V2;
use kelvin_render::Camera;
use rune::{ClipboardContent, ClipboardImage, Tx};

use super::{SHEET, State};
use crate::shell::feedback::Kind;

const PIXELS_PER_INCH: f64 = 300.0;
const LONGEST_SIDE: f64 = 5600.0;
const NM_PER_INCH: f64 = 25_400_000.0;
const NAME: &str = "Export Drawing to Clipboard";

pub fn image_size(page: V2) -> (u32, u32) {
    let (width, height) = (f64::from(page.x), f64::from(page.y));
    let scale = (PIXELS_PER_INCH / NM_PER_INCH).min(LONGEST_SIDE / width.max(height).max(1.0));
    (((width * scale).round() as u32).max(1), ((height * scale).round() as u32).max(1))
}

impl State {
    pub fn sheet_image_png(&self) -> Option<Vec<u8>> {
        let page = self.sheets.as_ref().map(|sheets| sheets.page_size).filter(|page| page.x > 0 && page.y > 0)?;
        let size = image_size(page);
        let camera = Camera::fit(V2::ZERO, page, size, 0.0);
        kelvin_render::try_render_png(&self.canvases[SHEET].scene, &camera, size).ok()
    }

    pub fn copy_sheet_image(&mut self, tx: &mut Tx) {
        let Some(png) = self.sheet_image_png() else { return };
        match ClipboardImage::from_png(png) {
            Some(picture) => {
                tx.copy_rich(ClipboardContent::default().with_image(picture));
                self.say(Kind::Info, NAME, "The drawing of the sheet is on the clipboard.");
            }
            None => self.say(Kind::Refusal { near: None }, NAME, "The image could not be copied to the clipboard."),
        }
    }
}
