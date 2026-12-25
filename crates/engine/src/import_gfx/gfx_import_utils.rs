// Port of KiCad 10.0.8 eeschema/gfx_import_utils.cpp (ConvertImageToPolygons, ConvertImageToLibShapes) over the pixels of a decoded image, with the resampling of wxImage::Scale (quality normal: ResampleBilinear and ResampleBox) that the EasyEDA parsers call before it.

use std::collections::BTreeMap;

use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::V2D;
use crate::geom::V2;
use crate::sch::common::{Color, Fill, FillType, LineStyle, Stroke};
use crate::sch::lib_symbol::{LibItem, LibSymbol};
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::transform::shape_move;
use crate::kiid::Kiid;

const MAX_PIXELS: i64 = 30_000;
const ROUND_BITS: u32 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pixels {
    pub width: i32,
    pub height: i32,
    pub rgb: Vec<[u8; 3]>,
    pub alpha: Option<Vec<u8>>,
}

impl Pixels {
    pub fn decode(data: &[u8]) -> Option<Pixels> {
        let decoded = image::load_from_memory(data).ok()?;
        let has_alpha = decoded.color().has_alpha();
        let rgba = decoded.to_rgba8();
        let (width, height) = (i32::try_from(rgba.width()).ok()?, i32::try_from(rgba.height()).ok()?);
        if width == 0 || height == 0 {
            return None;
        }
        let rgb = rgba.pixels().map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect();
        let alpha = has_alpha.then(|| rgba.pixels().map(|pixel| pixel[3]).collect());
        Some(Pixels { width, height, rgb, alpha })
    }

    pub fn rescale(&self, width: i32, height: i32) -> Pixels {
        if width < 1 || height < 1 || (width == self.width && height == self.height) {
            return self.clone();
        }
        if width <= self.width && height <= self.height {
            let shrink_x = f64::from(self.width) / f64::from(width);
            let shrink_y = f64::from(self.height) / f64::from(height);
            let shrink = shrink_x.min(shrink_y) as i32;
            let bilinear = self.resample_bilinear(width * shrink, height * shrink);
            if shrink == 1 { bilinear } else { bilinear.resample_box(width, height) }
        } else {
            self.resample_box(width, height)
        }
    }

    fn resample_box(&self, width: i32, height: i32) -> Pixels {
        let boxes = |old: i32, new: i32| -> Vec<(i32, i32)> {
            let mut v = 0i32;
            (0..new)
                .map(|_| {
                    let start = v / new;
                    v += old;
                    (start, if v % new != 0 { v / new } else { v / new - 1 })
                })
                .collect()
        };
        let (vertical, horizontal) = (boxes(self.height, height), boxes(self.width, width));
        let mut rgb = Vec::with_capacity((width * height) as usize);
        let mut alpha = self.alpha.as_ref().map(|_| Vec::with_capacity((width * height) as usize));
        for &(y_start, y_end) in &vertical {
            for &(x_start, x_end) in &horizontal {
                let averaged = f64::from((y_end - y_start + 1) * (x_end - x_start + 1));
                let (mut red, mut green, mut blue, mut opacity) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
                for y in y_start..=y_end {
                    for x in x_start..=x_end {
                        let (r, g, b, a) = self.pixel(x, y);
                        if self.alpha.is_some() {
                            red += f64::from(r * a);
                            green += f64::from(g * a);
                            blue += f64::from(b * a);
                            opacity += f64::from(a);
                        } else {
                            red += f64::from(r);
                            green += f64::from(g);
                            blue += f64::from(b);
                        }
                    }
                }
                if let Some(target) = alpha.as_mut() {
                    rgb.push(if opacity != 0.0 { [(red / opacity) as u8, (green / opacity) as u8, (blue / opacity) as u8] } else { [0, 0, 0] });
                    target.push((opacity / averaged) as u8);
                } else {
                    rgb.push([(red / averaged) as u8, (green / averaged) as u8, (blue / averaged) as u8]);
                }
            }
        }
        Pixels { width, height, rgb, alpha }
    }

    fn resample_bilinear(&self, width: i32, height: i32) -> Pixels {
        let precalc = |old: i32, new: i32| -> Vec<(i32, i32, f64, f64)> {
            let max = old - 1;
            (0..new)
                .map(|at| {
                    let source = if new > 1 { f64::from(at) * (f64::from(old - 1) / f64::from(new - 1)) } else { f64::from(max) / 2.0 };
                    let first = source as i32;
                    let second = if first == max { first } else { first + 1 };
                    let fraction = source - f64::from(source as i32);
                    (first.clamp(0, max), second.clamp(0, max), fraction, 1.0 - fraction)
                })
                .collect()
        };
        let (vertical, horizontal) = (precalc(self.height, height), precalc(self.width, width));
        let mut rgb = Vec::with_capacity((width * height) as usize);
        let mut alpha = self.alpha.as_ref().map(|_| Vec::with_capacity((width * height) as usize));
        for &(y1, y2, dy, dy1) in &vertical {
            for &(x1, x2, dx, dx1) in &horizontal {
                let channel = |pick: &dyn Fn(usize) -> f64| {
                    let at = |y: i32, x: i32| (y * self.width + x) as usize;
                    let first = pick(at(y1, x1)) * dx1 + pick(at(y1, x2)) * dx;
                    let second = pick(at(y2, x1)) * dx1 + pick(at(y2, x2)) * dx;
                    (first * dy1 + second * dy + 0.5) as u8
                };
                rgb.push([
                    channel(&|at| f64::from(self.rgb[at][0])),
                    channel(&|at| f64::from(self.rgb[at][1])),
                    channel(&|at| f64::from(self.rgb[at][2])),
                ]);
                if let (Some(target), Some(source)) = (alpha.as_mut(), self.alpha.as_ref()) {
                    target.push(channel(&|at| f64::from(source[at])));
                }
            }
        }
        Pixels { width, height, rgb, alpha }
    }

    pub fn within_pixel_budget(self) -> Pixels {
        let dim_mul = i64::from(self.width) * i64::from(self.height);
        if dim_mul <= MAX_PIXELS {
            return self;
        }
        let scale = (MAX_PIXELS as f64 / dim_mul as f64).sqrt();
        self.rescale((f64::from(self.width) * scale) as i32, (f64::from(self.height) * scale) as i32)
    }

    fn pixel(&self, x: i32, y: i32) -> (u32, u32, u32, u32) {
        let at = (y * self.width + x) as usize;
        let [r, g, b] = self.rgb[at];
        let a = self.alpha.as_ref().map_or(255, |alpha| alpha[at]);
        (u32::from(r), u32::from(g), u32::from(b), u32::from(a))
    }
}

fn quantized(value: u32) -> u32 {
    (value >> ROUND_BITS << ROUND_BITS).min(0xFF)
}

pub fn convert_image_to_polygons(image: &Pixels, pixel_scale: V2D) -> BTreeMap<u32, ShapePolySet> {
    let mut color_polys: BTreeMap<u32, ShapePolySet> = BTreeMap::new();
    for y in 0..image.height {
        for x in 0..image.width {
            let (r, g, b, a) = image.pixel(x, y);
            let (r, g, b) = (quantized(r), quantized(g), quantized(b));
            let a = if image.alpha.is_some() { quantized(a) } else { 255 };
            if a == 0 {
                continue;
            }
            let color = r | (g << 8) | (b << 16) | (a << 24);
            let (left, right) = (f64::from(x) * pixel_scale.x, f64::from(x + 1) * pixel_scale.x);
            let (top, bottom) = (f64::from(y) * pixel_scale.y, f64::from(y + 1) * pixel_scale.y);
            let mut chain = ShapeLineChain::new();
            for (px, py) in [(left, top), (right, top), (right, bottom), (left, bottom)] {
                chain.append(V2D::new(px, py).to_v2(), true);
            }
            chain.set_closed(true);
            color_polys.entry(color).or_default().add_outline(&chain);
        }
    }
    for poly_set in color_polys.values_mut() {
        poly_set.simplify();
        for index in 0..poly_set.outline_count() {
            for chain in poly_set.polygon_mut(index) {
                chain.simplify(0);
            }
        }
    }
    color_polys
}

pub fn convert_image_to_lib_shapes(symbol: &mut LibSymbol, unit: i32, image: &Pixels, pixel_scale: V2D, offset: V2) {
    for (color, mut poly_set) in convert_image_to_polygons(image, pixel_scale) {
        poly_set.fracture(true);
        for polygon in poly_set.cpolygons() {
            let Some(outline) = polygon.first() else { continue };
            let mut shape = Shape::new(ShapeKind::Poly, Kiid::random());
            shape.points = outline.cpoints().to_vec();
            shape.stroke = Stroke::new(-1, LineStyle::Default);
            let channel = |shift: u32| f64::from((color >> shift) & 0xFF) / 255.0;
            shape.fill = Fill { kind: FillType::Color, color: Color { r: channel(0), g: channel(8), b: channel(16), a: channel(24) } };
            shape.unit = unit;
            shape_move(&mut shape, offset);
            symbol.items.push(LibItem::Shape(shape));
        }
    }
    symbol.sort_items();
}
