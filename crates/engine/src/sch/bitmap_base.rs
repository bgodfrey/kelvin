// Port of KiCad 10.0.8 common/bitmap_base.cpp (ReadImageFile, Mirror, Rotate, ConvertToGreyscale) and common/reference_image.cpp (Flip, Rotate) over the PNG bytes that an image item keeps: the pixels change, the resolution stays.

use crate::geom::V2;
use crate::geom::shape::FlipDirection;

use super::items::Bitmap;
use super::wx_image::{self, WxImage};
use super::transform as tf;

pub fn read_image(bytes: Vec<u8>) -> Option<Vec<u8>> {
    wx_image::decodes(&bytes).then_some(bytes)
}

pub fn loads_in_kicad(data: &[u8]) -> bool {
    match data {
        [0x89, b'P', b'N', b'G', ..] | [0xff, 0xd8, ..] | [b'G', b'I', b'F', ..] => wx_image::decodes(data),
        _ => wx_image::header(data).is_some() || has_a_wx_handler_without_a_decoder(data),
    }
}

fn has_a_wx_handler_without_a_decoder(data: &[u8]) -> bool {
    let targa = data.len() >= 18 && data[1] <= 1 && matches!(data[2], 1..=3 | 9..=11) && data[12..14] != [0, 0] && data[14..16] != [0, 0] && matches!(data[16], 8 | 15 | 16 | 24 | 32);
    targa
        || data.starts_with(b"/* XPM */")
        || matches!(
            data,
            [b'I', b'I', 42 | 43, 0, ..]
                | [b'M', b'M', 0, 42 | 43, ..]
                | [0, 0, 1 | 2, 0, ..]
                | [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..]
                | [b'R', b'I', b'F', b'F', _, _, _, _, b'A', b'C', b'O', b'N', ..]
                | [b'F', b'O', b'R', b'M', _, _, _, _, b'I', b'L', b'B', b'M', ..]
                | [0x0a, 0..=5, 1, ..]
                | [b'P', b'1'..=b'6', ..]
        )
}

fn changed(data: &[u8], change: impl FnOnce(WxImage) -> WxImage) -> Option<Vec<u8>> {
    Some(wx_image::encode_png(&change(wx_image::decode(data)?)))
}

pub fn rotate_png(data: &[u8], ccw: bool) -> Option<Vec<u8>> {
    changed(data, |image| image.rotate90(!ccw))
}

pub fn greyscale_png(data: &[u8]) -> Option<Vec<u8>> {
    changed(data, |image| image.convert_to_greyscale())
}

pub fn mirror_png(data: &[u8], direction: FlipDirection) -> Option<Vec<u8>> {
    changed(data, |mut image| {
        match direction {
            FlipDirection::LeftRight => image.mirror_left_right(),
            FlipDirection::TopBottom => image.mirror_top_bottom(),
        }
        image
    })
}

impl Bitmap {
    pub fn rotate(&mut self, centre: V2, ccw: bool) -> bool {
        let Some(data) = rotate_png(&self.data, ccw) else { return false };
        tf::point_rotate(&mut self.position, centre, ccw);
        self.data = data;
        let rotations = if ccw { 1 } else { 3 };
        for _ in 0..rotations {
            tf::point_rotate(&mut self.transform_origin_offset, V2::ZERO, true);
        }
        true
    }

    pub fn mirror(&mut self, centre: i32, direction: FlipDirection) -> bool {
        let Some(data) = mirror_png(&self.data, direction) else { return false };
        self.rotation = (360.0 - self.rotation) % 360.0;
        tf::point_mirror(&mut self.position, centre, direction);
        self.data = data;
        tf::point_mirror(&mut self.transform_origin_offset, 0, direction);
        true
    }
}
