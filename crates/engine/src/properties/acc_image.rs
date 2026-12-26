// Port of KiCad 10.0.8 common/reference_image.cpp, eeschema/sch_bitmap.cpp, pcbnew/pcb_reference_image.cpp: the getters and setters of SCH_BITMAP and PCB_REFERENCE_IMAGE.

use crate::drawing_sheet::PngHeader;
use crate::geom::util::ki_round;
use crate::geom::V2;
use crate::pcb::image::ReferenceImage;
use crate::sch::items::{Bitmap, base64_decode};

use super::access::*;
use super::core::Accessor;
use super::item::{ItemMut, ItemRef};
use super::value::Value;

const SCH_MILS_1000: f64 = 254_000.0;
const PCB_MILS_1000: f64 = 25_400_000.0;
const DEFAULT_PPI: f64 = 300.0;

struct Image {
    pos: V2,
    offset: V2,
    scale: f64,
    width_px: f64,
    height_px: f64,
    pixel_size_iu: f64,
}

impl Image {
    fn of_bitmap(bitmap: &Bitmap) -> Image {
        let (width_px, height_px) =
            PngHeader::read(&bitmap.data).map_or((0.0, 0.0), |h| (f64::from(h.width), f64::from(h.height)));
        Image {
            pos: bitmap.position,
            offset: bitmap.transform_origin_offset,
            scale: bitmap.scale,
            width_px,
            height_px,
            pixel_size_iu: SCH_MILS_1000 / f64::from(bitmap.ppi),
        }
    }

    fn of_reference_image(image: &ReferenceImage) -> Image {
        let header = base64_decode(&image.data).and_then(|data| PngHeader::read(&data));
        let (width_px, height_px, ppi) =
            header.map_or((0.0, 0.0, DEFAULT_PPI), |h| (f64::from(h.width), f64::from(h.height), f64::from(image.ppi(&h))));
        Image { pos: image.pos, offset: image.transform_origin_offset, scale: image.scale, width_px, height_px, pixel_size_iu: PCB_MILS_1000 / ppi }
    }

    fn size(&self) -> V2 {
        let factor = self.pixel_size_iu * self.scale;
        V2 { x: ki_round(self.width_px * factor), y: ki_round(self.height_px * factor) }
    }

    fn scale_by(&mut self, ratio: f64) {
        if ratio <= 0.0 {
            return;
        }
        let (origin_x, origin_y) = (f64::from(self.pos.x) + f64::from(self.offset.x), f64::from(self.pos.y) + f64::from(self.offset.y));
        let (new_offset_x, new_offset_y) = (f64::from(self.offset.x) * ratio, f64::from(self.offset.y) * ratio);
        let (center_x, center_y) = (origin_x - new_offset_x, origin_y - new_offset_y);
        let size = self.size();
        let (width, height) = (f64::from(size.x) * ratio, f64::from(size.y) * ratio);
        let (min, max) = (-f64::from(i32::MAX), f64::from(i32::MAX));
        if !(width > f64::from(i32::MIN) && width < max && height > f64::from(i32::MIN) && height < max) {
            return;
        }
        let (left, top, right, bottom) = (center_x - width / 2.0, center_y - height / 2.0, center_x + width / 2.0, center_y + height / 2.0);
        if !(left >= min && top >= min && right <= max && bottom <= max) {
            return;
        }
        self.scale *= ratio;
        self.offset = V2 { x: ki_round(new_offset_x), y: ki_round(new_offset_y) };
        self.pos = V2 { x: ki_round(center_x), y: ki_round(center_y) };
    }

    fn set_image_scale(&mut self, scale: f64) {
        if scale <= 0.0 {
            return;
        }
        self.scale_by(scale / self.scale);
    }

    fn set_width(&mut self, width: i32) {
        if width <= 0 {
            return;
        }
        self.scale_by(f64::from(width) / f64::from(self.size().x));
    }

    fn set_height(&mut self, height: i32) {
        if height <= 0 {
            return;
        }
        self.scale_by(f64::from(height) / f64::from(self.size().y));
    }
}

fn image_of(item: &ItemRef) -> Image {
    match item {
        ItemRef::SchBitmap(b) => Image::of_bitmap(b),
        ItemRef::ReferenceImage(i) => Image::of_reference_image(i),
        _ => wrong_item(),
    }
}

fn edit(item: &mut ItemMut, change: impl FnOnce(&mut Image)) {
    let mut image = image_of(&item.as_ref());
    change(&mut image);
    match item {
        ItemMut::SchBitmap(b) => {
            b.position = image.pos;
            b.transform_origin_offset = image.offset;
            b.scale = image.scale;
        }
        ItemMut::ReferenceImage(i) => {
            i.pos = image.pos;
            i.transform_origin_offset = image.offset;
            i.scale = image.scale;
        }
        _ => wrong_item(),
    }
}

pub(crate) fn reference_image_size(image: &ReferenceImage) -> V2 {
    Image::of_reference_image(image).size()
}

pub(crate) fn set_image_scale(item: &mut ItemMut, scale: f64) {
    edit(item, |image| image.set_image_scale(scale));
}

pub fn image(name: &str) -> Option<Accessor> {
    match name {
        "Scale" => read_write(|_, i| Ok(Value::Double(image_of(i).scale)), |_, i, v| {
            let scale = double(v);
            edit(i, |image| image.set_image_scale(scale));
            Ok(())
        }),
        "Transform Offset X" => read_write(|_, i| Ok(Value::Int(image_of(i).offset.x)), |_, i, v| {
            let x = int(v);
            edit(i, |image| image.offset.x = x);
            Ok(())
        }),
        "Transform Offset Y" => read_write(|_, i| Ok(Value::Int(image_of(i).offset.y)), |_, i, v| {
            let y = int(v);
            edit(i, |image| image.offset.y = y);
            Ok(())
        }),
        "Width" => read_write(|_, i| Ok(Value::Int(image_of(i).size().x)), |_, i, v| {
            let width = int(v);
            edit(i, |image| image.set_width(width));
            Ok(())
        }),
        "Height" => read_write(|_, i| Ok(Value::Int(image_of(i).size().y)), |_, i, v| {
            let height = int(v);
            edit(i, |image| image.set_height(height));
            Ok(())
        }),
        _ => None,
    }
}
