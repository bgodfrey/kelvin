// Port of KiCad 10.0.8 pcbnew/pcb_painter.cpp (PCB_PAINTER::draw( const PCB_REFERENCE_IMAGE* )) and
// pcbnew/pcb_reference_image.cpp (ViewGetLayers, ViewGetLOD).

use std::sync::Arc;

use kelvin_engine::geom::V2;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::image::ReferenceImage;
use kelvin_engine::sch::items::base64_decode;
use kelvin_engine::settings::layer_ids::*;

use super::{deps, Painter, LOD_SHOW};
use crate::pcb::color::ItemClass;
use crate::pcb::layers::bitmap_layer_for;
use crate::sch::bitmaps::{decode_png, shown};

const IU_PER_INCH: f64 = 25_400_000.0;

impl Painter<'_> {
    pub fn paint_reference_image(&mut self, image: &ReferenceImage, fp: Option<&Footprint>) {
        self.class = ItemClass::Image;
        self.deps |= deps::VISIBILITY | deps::ACTIVE_LAYER;
        if fp.is_some() || !self.is_layer_visible(image.layer.0) || !self.is_layer_visible(LAYER_DRAW_BITMAPS) {
            return;
        }
        let Some(bytes) = base64_decode(&image.data) else { return };
        let Some(header) = kelvin_engine::drawing_sheet::PngHeader::read(&bytes) else { return };
        let Some(decoded) = decode_png(&bytes, false) else { return };
        let (decoded, finer) = shown(decoded, image.rotation, image.opacity);
        let scaling = IU_PER_INCH / f64::from(image.ppi(&header)) * image.scale / finer;
        let half = (f64::from(decoded.width) * scaling / 2.0, f64::from(decoded.height) * scaling / 2.0);
        let at = |sx: f64, sy: f64| super::gal::v(f64::from(image.pos.x) + sx * half.0, f64::from(image.pos.y) + sy * half.1);
        let (min, max): (V2, V2) = (at(-1.0, -1.0), at(1.0, 1.0));
        self.on(bitmap_layer_for(image.layer.0), image.layer.0, LOD_SHOW);
        self.gal.draw_bitmap(min, max, Arc::new(decoded));
    }
}
