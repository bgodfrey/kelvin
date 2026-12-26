// Port of KiCad 10.0.8 eeschema/sch_painter.cpp (draw( SCH_BITMAP )), common/drawing_sheet/ds_painter.cpp
// (draw( DS_DRAW_ITEM_BITMAP )), common/gal/opengl/opengl_gal.cpp (DrawBitmap), common/bitmap_base.cpp
// (GetScalingFactor) and common/plotters/SVG_plotter.cpp (PlotImage in black and white).

use std::io::Cursor;

use kelvin_engine::drawing_sheet::{DrawBitmap, PngHeader};
use kelvin_engine::geom::V2D;
use kelvin_engine::pcb::image::bounding_size;
use kelvin_engine::project::drawing_sheet::DsItemKind;
use kelvin_engine::sch::items::Bitmap;
use kelvin_engine::settings::layer_ids::*;

use crate::scene::Image;

use super::gal::{Gal, Prim};
use super::painter::{ColorKey, Painter};

const IU_PER_INCH: f64 = 254_000.0;

fn decode_other(data: &[u8], greyscale: bool) -> Option<Image> {
    let image = kelvin_engine::sch::wx_image::decode(data)?;
    let mut rgba = Vec::with_capacity(image.width * image.height * 4);
    for at in 0..image.width * image.height {
        let [r, g, b] = [image.rgb[at * 3], image.rgb[at * 3 + 1], image.rgb[at * 3 + 2]];
        let a = match (&image.alpha, image.mask) {
            (Some(alpha), _) => alpha[at],
            (None, Some(mask)) if mask == [r, g, b] => 0,
            _ => 255,
        };
        if greyscale {
            let luma = (f64::from(r) * 0.299 + f64::from(g) * 0.587 + f64::from(b) * 0.114).round() as u8;
            rgba.extend_from_slice(&[luma, luma, luma, a]);
        } else {
            rgba.extend_from_slice(&[r, g, b, a]);
        }
    }
    Some(Image { width: image.width as u32, height: image.height as u32, rgba })
}

pub(crate) fn decode_png(data: &[u8], greyscale: bool) -> Option<Image> {
    if !data.starts_with(&[0x89, b'P', b'N', b'G']) {
        return decode_other(data, greyscale);
    }
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    let channels = info.color_type.samples();
    let mut rgba = Vec::with_capacity(info.width as usize * info.height as usize * 4);
    for y in 0..info.height as usize {
        let row = &buffer[y * info.line_size..][..info.width as usize * channels];
        for pixel in row.chunks_exact(channels) {
            let [r, g, b, a] = match *pixel {
                [l] => [l, l, l, 255],
                [l, a] => [l, l, l, a],
                [r, g, b] => [r, g, b, 255],
                [r, g, b, a] => [r, g, b, a],
                _ => return None,
            };
            if greyscale {
                let luma = (f64::from(r) * 0.299 + f64::from(g) * 0.587 + f64::from(b) * 0.114).round() as u8;
                rgba.extend_from_slice(&[luma, luma, luma, a]);
            } else {
                rgba.extend_from_slice(&[r, g, b, a]);
            }
        }
    }
    Some(Image { width: info.width, height: info.height, rgba })
}

const TURNED_SIDE: u32 = 2048;

pub(crate) fn shown(mut image: Image, rotation: f64, opacity: f64) -> (Image, f64) {
    let mut finer = 1;
    if rotation % 90.0 != 0.0 {
        finer = (TURNED_SIDE / image.width.max(image.height)).clamp(1, 8);
        if finer > 1 {
            let (width, height) = (image.width * finer, image.height * finer);
            let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
            for y in 0..height {
                for x in 0..width {
                    let at = ((y / finer * image.width + x / finer) * 4) as usize;
                    rgba.extend_from_slice(&image.rgba[at..at + 4]);
                }
            }
            image = Image { width, height, rgba };
        }
    }
    if rotation != 0.0 {
        let (width, height, rgba) = kelvin_engine::sch::wx_image::turned_rgba(image.width as usize, image.height as usize, &image.rgba, rotation);
        image = Image { width: width as u32, height: height as u32, rgba };
    }
    if opacity < 1.0 {
        for pixel in image.rgba.chunks_exact_mut(4) {
            pixel[3] = (f64::from(pixel[3]) * opacity).round() as u8;
        }
    }
    (image, f64::from(finer))
}

pub(super) fn draw_centred(gal: &mut Gal, center: V2D, scaling: f64, image: Image) {
    let half = V2D::new(f64::from(image.width) * scaling / 2.0, f64::from(image.height) * scaling / 2.0);
    gal.draw_bitmap(center - half, center + half, image);
}

impl Painter<'_> {
    pub fn draw_bitmap(&self, out: &mut Vec<Prim>, item: usize, bitmap: &Bitmap, layer: i32) {
        let scaling = IU_PER_INCH / f64::from(bitmap.ppi) * bitmap.scale;
        let center = V2D::from(bitmap.position);
        if layer == LAYER_DRAW_BITMAPS {
            let Some(image) = decode_png(&bitmap.data, self.settings.print_black_and_white) else { return };
            let (image, finer) = shown(image, bitmap.rotation, bitmap.opacity);
            draw_centred(&mut self.gal(out, layer, item), center, scaling / finer, image);
        }
        let state = self.state(bitmap.uuid);
        if layer == LAYER_SELECTION_SHADOWS && (state.selected || state.brightened) {
            let Some(header) = PngHeader::read(&bitmap.data) else { return };
            let mut gal = self.gal(out, layer, item);
            gal.is_stroke = true;
            gal.stroke_color = self.render_color(&ColorKey::Plain, LAYER_DRAW_BITMAPS, state, true, false, false);
            gal.line_width = self.shadow_width(state.brightened);
            gal.is_fill = false;
            let half = V2D::new(f64::from(header.width) * scaling / 2.0, f64::from(header.height) * scaling / 2.0);
            let (width, height) = bounding_size(half.x, half.y, bitmap.rotation);
            let half = V2D::new(width, height);
            gal.draw_rectangle(center - half, center + half);
        }
    }

    pub fn draw_drawing_sheet_bitmap(&self, gal: &mut Gal, bitmap: &DrawBitmap) {
        let DsItemKind::Bitmap(data) = &self.sheet.drawing_sheet.items[bitmap.peer.item].kind else { return };
        let Some(image) = decode_png(&data.image, self.settings.print_black_and_white) else { return };
        draw_centred(gal, V2D::from(bitmap.position), bitmap.scaling_factor, image);
    }
}
