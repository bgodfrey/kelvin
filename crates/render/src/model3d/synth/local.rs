use kelvin_engine::geom::shape::ErrorLoc;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::item_polygons::pad_effective_polygon;
use kelvin_engine::pcb::layer::{PcbLayerId, B_CRTYD, B_CU, B_FAB, F_CRTYD, F_CU, F_FAB};
use kelvin_engine::pcb::pad::{Pad, PadAttrib};
use kelvin_engine::pcb::shape_hatch::transform_shape_to_poly_set;

use super::mesh::V2f;

const MAX_ERROR: i32 = 5_000;
const MIN_BODY_SIDE: f32 = 0.19;
const COURTYARD_MARGIN: f32 = 0.25;
pub const SMALLEST_DRILL_NM: i32 = 1_000;
const MIN_BODY_SHARE: f32 = 0.1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub min: V2f,
    pub max: V2f,
}

impl Rect {
    pub fn around(points: impl IntoIterator<Item = V2f>) -> Option<Rect> {
        let mut rect: Option<Rect> = None;
        for p in points {
            let r = rect.get_or_insert(Rect { min: p, max: p });
            r.min = [r.min[0].min(p[0]), r.min[1].min(p[1])];
            r.max = [r.max[0].max(p[0]), r.max[1].max(p[1])];
        }
        rect
    }

    pub fn holds(&self, [px, py]: V2f) -> bool {
        px >= self.min[0] && px <= self.max[0] && py >= self.min[1] && py <= self.max[1]
    }

    pub fn union(self, other: Rect) -> Rect {
        Rect { min: [self.min[0].min(other.min[0]), self.min[1].min(other.min[1])], max: [self.max[0].max(other.max[0]), self.max[1].max(other.max[1])] }
    }

    pub fn width(&self) -> f32 {
        self.max[0] - self.min[0]
    }

    pub fn height(&self) -> f32 {
        self.max[1] - self.min[1]
    }

    pub fn size(&self) -> V2f {
        [self.width(), self.height()]
    }

    pub fn center(&self) -> V2f {
        [(self.min[0] + self.max[0]) / 2.0, (self.min[1] + self.max[1]) / 2.0]
    }

    pub fn nearest_inside(&self, p: V2f, inset: f32) -> V2f {
        std::array::from_fn(|axis| p[axis].min(self.max[axis] - inset).max(self.min[axis] + inset))
    }

    pub fn inflated(&self, by: f32) -> Rect {
        Rect { min: [self.min[0] - by, self.min[1] - by], max: [self.max[0] + by, self.max[1] + by] }
    }
}

#[derive(Clone, Debug)]
pub struct LocalPad {
    pub number: String,
    pub at: V2f,
    pub area: Rect,
    pub drill: Option<V2f>,
    pub through_hole: bool,
    pub plated: bool,
}

impl LocalPad {
    pub fn center(&self) -> V2f {
        self.area.center()
    }

    pub fn size(&self) -> V2f {
        self.area.size()
    }

    pub fn drill_diameter(&self) -> f32 {
        self.drill.map_or(0.0, |d| d[0].min(d[1]))
    }
}

#[derive(Debug)]
pub struct Local {
    pub pads: Vec<LocalPad>,
    pub fab: Option<Rect>,
    pub courtyard: Option<Rect>,
    pub library: String,
    pub item: String,
    pub value: String,
    pub reference: String,
    pub board_thickness: f32,
}

impl Local {
    pub fn electrical(&self) -> impl Iterator<Item = &LocalPad> {
        self.pads.iter().filter(|pad| pad.plated)
    }

    pub fn pad_bounds(&self) -> Option<Rect> {
        self.electrical().map(|pad| pad.area).reduce(Rect::union)
    }

    pub fn outline_from_dimensions(&mut self, length: f32, width: f32, lead_span: Option<f32>) {
        let Some(pads) = self.pad_bounds() else { return };
        let across = match lead_span {
            Some(span) => usize::from((pads.height() - span).abs() < (pads.width() - span).abs()),
            None => usize::from(pads.width() >= pads.height()),
        };
        let mut size = [length; 2];
        size[across] = width;
        let [centre_x, centre_y] = pads.center();
        self.fab = Some(Rect { min: [centre_x - size[0] / 2.0, centre_y - size[1] / 2.0], max: [centre_x + size[0] / 2.0, centre_y + size[1] / 2.0] });
    }

    pub fn body(&self) -> Option<Rect> {
        if let Some(fab) = self.fab {
            return Some(fab);
        }
        if let Some(courtyard) = self.courtyard {
            return Some(courtyard.inflated(-(courtyard.width().min(courtyard.height()) / 4.0).min(COURTYARD_MARGIN)));
        }
        self.pad_bounds()
    }

    pub fn pad(&self, number: &str) -> Option<&LocalPad> {
        self.electrical().find(|pad| pad.number == number)
    }

    pub fn pin_one(&self) -> Option<&LocalPad> {
        ["1", "A1", "A", "+"].iter().find_map(|number| self.pad(number)).or_else(|| self.electrical().next())
    }

    pub fn legs_reach(&self) -> f32 {
        -(self.board_thickness + 1.5)
    }
}

pub struct Transform {
    origin: [f64; 2],
    sine: f64,
    cosine: f64,
    flipped: bool,
}

impl Transform {
    pub fn of(footprint: &Footprint) -> Transform {
        let angle = footprint.orient.as_radians();
        Transform { origin: [f64::from(footprint.pos.x), f64::from(-footprint.pos.y)], sine: angle.sin(), cosine: angle.cos(), flipped: footprint.is_flipped() }
    }

    pub fn point(&self, p: V2) -> V2f {
        let (x, y) = (f64::from(p.x) - self.origin[0], f64::from(-p.y) - self.origin[1]);
        let (x, y) = (x * self.cosine + y * self.sine, -x * self.sine + y * self.cosine);
        let y = if self.flipped { -y } else { y };
        [(x / 1e6) as f32, (y / 1e6) as f32]
    }

    pub fn points(&self, set: &ShapePolySet) -> Vec<V2f> {
        (0..set.outline_count()).flat_map(|i| set.coutline(i).cpoints().iter().map(|p| self.point(*p)).collect::<Vec<_>>()).collect()
    }
}

fn local_pad(pad: &Pad, transform: &Transform, flipped: bool) -> Option<LocalPad> {
    let through_hole = pad.padstack.drill.size.x >= SMALLEST_DRILL_NM && pad.padstack.drill.size.y >= SMALLEST_DRILL_NM;
    let outer = if flipped { B_CU } else { F_CU };
    let layer = if pad.is_on_layer(outer) { outer } else if pad.is_on_layer(F_CU) { F_CU } else { B_CU };
    let polygon = pad_effective_polygon(pad, layer, MAX_ERROR, ErrorLoc::Inside);
    let at = transform.point(pad.pos);
    let area = Rect::around(transform.points(&polygon))?;
    let drill = through_hole.then(|| {
        let [width, height] = [pad.padstack.drill.size.x as f32 / 1e6, pad.padstack.drill.size.y as f32 / 1e6];
        [width.min(height), width.max(height)]
    });
    let plated = pad.attribute != PadAttrib::Npth && (pad.is_on_layer(F_CU) || pad.is_on_layer(B_CU));
    Some(LocalPad { number: pad.number.clone(), at, area, drill, through_hole, plated })
}

fn layer_bounds(board: &Board, footprint: &Footprint, layer: PcbLayerId, transform: &Transform) -> Option<Rect> {
    let mut rect: Option<Rect> = None;
    for drawing in &footprint.drawings {
        let Drawing::Shape(shape) = drawing else { continue };
        if shape.layer != layer {
            continue;
        }
        let mut polygons = ShapePolySet::new();
        transform_shape_to_poly_set(board, shape, Some(footprint), &mut polygons, 0, MAX_ERROR, ErrorLoc::Inside);
        let Some(bounds) = Rect::around(transform.points(&polygons)) else { continue };
        let bounds = bounds.inflated(-(shape.base.width().max(0) as f32) / 2e6);
        rect = Some(rect.map_or(bounds, |existing| existing.union(bounds)));
    }
    rect.filter(|rect| rect.width() > 0.05 && rect.height() > 0.05)
}

pub fn analyze(board: &Board, footprint: &Footprint, board_thickness: f32) -> Local {
    let flipped = footprint.is_flipped();
    let transform = Transform::of(footprint);
    let pads: Vec<LocalPad> = footprint.pads.iter().filter_map(|pad| local_pad(pad, &transform, flipped)).collect();
    let copper = Rect::around(pads.iter().filter(|pad| pad.plated).flat_map(|pad| [pad.area.min, pad.area.max]));
    let could_be_a_body = |rect: &Rect| rect.width().min(rect.height()) >= MIN_BODY_SIDE && copper.is_none_or(|copper| rect.width() * rect.height() >= MIN_BODY_SHARE * copper.width() * copper.height());
    let fab = layer_bounds(board, footprint, if flipped { B_FAB } else { F_FAB }, &transform).filter(could_be_a_body);
    let courtyard = layer_bounds(board, footprint, if flipped { B_CRTYD } else { F_CRTYD }, &transform).filter(could_be_a_body);
    Local {
        pads,
        fab,
        courtyard,
        library: footprint.fpid.library.clone(),
        item: footprint.fpid.item.clone(),
        value: footprint.value().to_owned(),
        reference: footprint.reference().to_owned(),
        board_thickness,
    }
}
