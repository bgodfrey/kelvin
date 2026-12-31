use std::collections::{BTreeMap, BTreeSet};

use crate::geom::box2::Box2I;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::import::common::chain::line_chain;
use crate::import::common::wx_log::WxLog;
use crate::io_error::IoError;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::footprint::{Footprint, LibId, FP_SMD, FP_THROUGH_HOLE};
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::net_settings::NetSettings;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::polyline::file_poly;
use crate::pcb::shape::{EdaShape, FillType, LineStyle, Shape, ShapeType, Stroke};
use crate::pcb::text::{Field, FieldId, HAlign, Text, VAlign};
use crate::pcb::track::{BoardTrack, Track};
use crate::pcb::trigo::EdaAngle;
use crate::pcb::zone::{Zone, ZoneFill};

use super::files::Package;
use super::layers::{read_matrix, Layers, Role, Spot};
use super::pads::{build_hole, build_opening, build_pad, misfit, package_turns, Bored};
use super::records::{blocks, components, eda, features, Block, Component, Contour, DrillUse, Eda, Edge, Form, PackageShape, Turn};
use super::symbols::{angle_of, arc_point, chain, filled_polygon, stroke, surface, turn_point, Outline, MAX_ERROR};

const EDGE_WIDTH: i32 = 50_000;
const BODY_WIDTH: i32 = 100_000;
const PAGE_MARGIN: i32 = 25_000_000;
const AROUND_A_BODY: i32 = 300_000;

struct Reader<'a> {
    package: &'a Package,
    step: String,
    eda: Eda,
    nets: Vec<i32>,
    layers: Layers<'a>,
    board: Board,
    bodies: Vec<(Box2I, usize)>,
}

fn choose_step(package: &Package, matrix: &[Block], log: &mut WxLog) -> Option<String> {
    let mut steps: Vec<&Block> = matrix.iter().filter(|block| block.kind == "STEP").collect();
    steps.sort_by_key(|block| block.get("COL").parse::<usize>().unwrap_or(usize::MAX));
    let names: Vec<String> = steps.iter().map(|block| block.get("NAME").to_lowercase()).filter(|name| !name.is_empty()).collect();
    let repeats = |name: &String| package.text(&format!("steps/{name}/stephdr")).is_some_and(|text| blocks(&text).iter().any(|block| block.kind == "STEP-REPEAT"));
    let chosen = names.iter().find(|name| !repeats(name)).or(names.first())?;
    if names.len() > 1 {
        log.warning(&format!("The package has {} steps ({}). The board comes from step {chosen}.", names.len(), names.join(", ")));
    }
    Some(chosen.clone())
}

fn profile(package: &Package, step: &str, origin: V2) -> Vec<Contour> {
    let Some(text) = package.text(&format!("steps/{step}/profile")) else { return Vec::new() };
    features(&text, origin).items.into_iter().filter_map(|item| if let Form::Surface(contours) = item.form { Some(contours) } else { None }).flatten().collect()
}

fn page_origin(package: &Package, step: &str) -> V2 {
    let mut whole = ShapePolySet::new();
    for contour in profile(package, step, V2::ZERO) {
        whole.add_outline(&chain(&contour));
    }
    if whole.outline_count() == 0 {
        return V2::ZERO;
    }
    let bbox = whole.bbox(0);
    if bbox.left() >= 0 && bbox.top() >= 0 {
        return V2::ZERO;
    }
    let grid = |value: i32| value.div_euclid(1_000_000) * 1_000_000;
    V2::new(grid(PAGE_MARGIN - bbox.left()), grid(PAGE_MARGIN - bbox.top()))
}

fn contour_shapes(contour: &Contour, layer: PcbLayerId, width: i32) -> Vec<Shape> {
    let mut from = contour.start;
    let mut edges = contour.edges.clone();
    let end = |edge: &Edge| match *edge {
        Edge::To(to) => to,
        Edge::Arc { end, .. } => end,
    };
    if edges.last().is_some_and(|edge| end(edge) != contour.start) {
        edges.push(Edge::To(contour.start));
    }
    let mut shapes = Vec::new();
    for edge in &edges {
        let to = end(edge);
        let arc = if let Edge::Arc { centre, clockwise, .. } = *edge { Some((centre, clockwise)) } else { None };
        if from != to || arc.is_some() {
            shapes.push(shape_on(stroke(from, to, arc, width), layer, 0));
        }
        from = to;
    }
    shapes
}

fn shape_on(base: EdaShape, layer: PcbLayerId, net: i32) -> Shape {
    let mut shape = Shape::new(base.shape);
    shape.base = base;
    shape.set_layer(layer);
    shape.net = net;
    shape
}

pub fn load_board(package: &Package, log: &mut WxLog) -> Result<Board, IoError> {
    let matrix = read_matrix(package).ok_or_else(|| IoError::new("The ODB++ package has no matrix.".to_owned()))?;
    let step = choose_step(package, &matrix, log).ok_or_else(|| IoError::new("The ODB++ package has no step with a board.".to_owned()))?;
    let origin = page_origin(package, &step);
    let eda = package.text(&format!("steps/{step}/eda/data")).map(|text| eda(&text)).unwrap_or_default();
    let mut board = Board::default();
    let nets = eda
        .nets
        .iter()
        .map(|name| {
            if name.is_empty() || name.to_uppercase().starts_with("$NONE") {
                return 0;
            }
            board.find_net_by_name(name).unwrap_or_else(|| {
                board.nets.push(name.clone());
                board.nets.len() as i32 - 1
            })
        })
        .collect::<Vec<i32>>();
    let layers = Layers::read(package, &step, &matrix, origin, &eda, &nets, &mut board, log);
    if layers.rows.is_empty() {
        return Err(IoError::new(format!("Step {step} of the ODB++ package has no layers with data.")));
    }
    let mut reader = Reader { package, step, eda, nets, layers, board, bodies: Vec::new() };
    if reader.eda.feature_nets.is_empty() {
        log.warning("The package does not say which net each copper shape belongs to. Tracks, vias and zones have no net.");
    }
    reader.footprints(origin, log);
    reader.holes(log);
    reader.outline(origin);
    reader.rest(log);
    let mut board = reader.board;
    board.legacy.design_settings_loaded = true;
    board.legacy.loaded_net_settings = Some(NetSettings::default().loaded());
    Ok(board)
}

fn field_layer(back: bool, front: PcbLayerId, other: PcbLayerId) -> PcbLayerId {
    if back { other } else { front }
}

impl Reader<'_> {
    fn footprints(&mut self, origin: V2, log: &mut WxLog) {
        let mut bare = 0;
        for (back, name) in [(false, "comp_+_top"), (true, "comp_+_bot")] {
            let Some(text) = self.package.text(&format!("steps/{}/layers/{name}/components", self.step)) else { continue };
            for (index, component) in components(&text, origin).iter().enumerate() {
                let footprint = self.footprint(component, index, back, &mut bare);
                self.board.footprints.push(footprint.into());
            }
        }
        if bare > 0 {
            log.warning(&format!("{bare} pins have no copper in the package, so their footprints have no pad for them."));
        }
    }

    fn footprint(&mut self, component: &Component, index: usize, back: bool, bare: &mut usize) -> Footprint {
        let mut footprint = Footprint::new();
        footprint.layer = if back { B_CU } else { F_CU };
        footprint.set_position(component.at);
        footprint.set_orientation(EdaAngle(-component.clockwise));
        let shape = self.eda.packages.get(component.package).cloned().unwrap_or_default();
        let name = if shape.name.is_empty() { &component.part } else { &shape.name };
        footprint.fpid = LibId { library: String::new(), item: LibId::parse(&name.replace(':', "_")).item };
        fields(&mut footprint, component, back);
        let mut pads: BTreeMap<usize, Pad> = BTreeMap::new();
        for (at, toeprint) in component.toeprints.iter().enumerate() {
            let (openings, others) = self.listed(back, index, at);
            if others.is_empty() && self.pin_hole(toeprint.at).is_none() && let Some(pad) = build_opening(&mut self.layers, &openings, toeprint.at, self.board.copper_layer_count) {
                pads.insert(at, pad);
            }
        }
        for (at, toeprint) in component.toeprints.iter().enumerate() {
            if pads.contains_key(&at) {
                continue;
            }
            let listed = self.eda.pin_features.get(&(back, index, at));
            let known = self.listed(back, index, at).1;
            let spots = if self.may_miss_parts(&known) { self.with_near(known, listed.is_some(), toeprint.at, back) } else { known };
            let net = self.nets.get(toeprint.net).copied().unwrap_or(0);
            let number = if toeprint.name.is_empty() { shape.pins.get(toeprint.pin).map_or("", |(name, _)| name) } else { &toeprint.name };
            match build_pad(&mut self.layers, &spots, toeprint.at, number, net, self.board.copper_layer_count) {
                Some(mut pad) => {
                    if pad.attribute == PadAttrib::Npth {
                        pad.net = 0;
                    }
                    if self.eda.from_kicad && pad.number.trim_end_matches(|letter: char| letter.is_ascii_digit()) == if pad.attribute == PadAttrib::Npth { "NPTH" } else { "PAD" } {
                        pad.number.clear();
                    }
                    pads.insert(at, pad);
                }
                None => *bare += 1,
            }
        }
        footprint.pads.extend(pads.into_values());
        footprint.attributes = if footprint.pads.iter().any(|pad| pad.attribute == PadAttrib::Pth) {
            FP_THROUGH_HOLE
        } else if footprint.pads.iter().any(|pad| pad.attribute == PadAttrib::Smd) {
            FP_SMD
        } else {
            0
        };
        self.body(&mut footprint, component, &shape, back);
        footprint
    }

    fn listed(&self, back: bool, component: usize, pin: usize) -> (Vec<Spot>, Vec<Spot>) {
        let spots = self.eda.pin_features.get(&(back, component, pin)).into_iter().flatten().filter_map(|&spot| self.layers.spot(&self.eda, spot));
        spots.filter(|&(row, item)| !self.layers.rows[row].used[item]).partition(|&(row, _)| matches!(self.layers.rows[row].role, Role::Graphic(_)))
    }

    fn may_miss_parts(&self, spots: &[Spot]) -> bool {
        let on = |wanted: fn(Role) -> bool| spots.iter().any(|&(row, _)| wanted(self.layers.rows[row].role));
        let drilled = on(|role| matches!(role, Role::Drill { .. }));
        spots.is_empty() || !drilled && on(|role| role == Role::Copper(F_CU)) && on(|role| role == Role::Copper(B_CU))
    }

    fn pin_hole(&self, at: V2) -> Option<Spot> {
        let is_pin_hole = |&(row, item): &Spot| matches!(self.layers.rows[row].role, Role::Drill { .. }) && self.layers.rows[row].features.items[item].drill != Some(DrillUse::Via);
        self.layers.near(at).into_iter().find(is_pin_hole)
    }

    fn with_near(&self, mut spots: Vec<Spot>, copper_known: bool, at: V2, back: bool) -> Vec<Spot> {
        let drilled = self.pin_hole(at);
        let side = if back { B_CU } else { F_CU };
        for spot in self.layers.near(at) {
            let Role::Copper(layer) = self.layers.rows[spot.0].role else { continue };
            let is_flash = matches!(self.layers.form(spot), Form::Pad { .. });
            if !copper_known && is_flash && (drilled.is_some() || layer == side) && !spots.iter().any(|(row, _)| *row == spot.0) {
                spots.push(spot);
            }
        }
        spots.extend(drilled);
        spots
    }

    fn body(&mut self, footprint: &mut Footprint, component: &Component, shape: &PackageShape, back: bool) {
        let pins: Vec<(V2, V2)> = component.toeprints.iter().filter_map(|toeprint| Some((shape.pins.get(toeprint.pin)?.1, toeprint.at - component.at))).collect();
        let turns = package_turns(component.clockwise, component.mirrored || back);
        let turn = turns.into_iter().fold(turns[0], |best, turn| if misfit(turn, &pins) + 1_000.0 < misfit(best, &pins) { turn } else { best });
        let place = |point: V2| component.at + turn_point(point, turn);
        let outline: Vec<Contour> = shape
            .outline
            .iter()
            .map(|contour| Contour {
                start: place(contour.start),
                edges: contour
                    .edges
                    .iter()
                    .map(|edge| match *edge {
                        Edge::To(to) => Edge::To(place(to)),
                        Edge::Arc { end, centre, clockwise } => Edge::Arc { end: place(end), centre: place(centre), clockwise: clockwise != turn.mirrored },
                    })
                    .collect(),
                hole: contour.hole,
            })
            .collect();
        let mut whole = ShapePolySet::new();
        for contour in &outline {
            whole.add_outline(&chain(contour));
        }
        if whole.outline_count() > 0 {
            let bbox = whole.bbox(AROUND_A_BODY);
            self.bodies.push((bbox, self.board.footprints.len()));
        }
        let documents = [F_FAB, B_FAB, F_CRTYD, B_CRTYD].map(Role::Graphic);
        if !self.layers.rows.iter().any(|row| documents.contains(&row.role)) {
            let layer = field_layer(back, F_FAB, B_FAB);
            footprint.drawings.extend(outline.iter().flat_map(|contour| contour_shapes(contour, layer, BODY_WIDTH)).map(Drawing::Shape));
        }
    }

    fn holes(&mut self, log: &mut WxLog) {
        let mut unread = 0;
        for row in 0..self.layers.rows.len() {
            if !matches!(self.layers.rows[row].role, Role::Drill { .. }) {
                continue;
            }
            for item in 0..self.layers.rows[row].used.len() {
                if self.layers.rows[row].used[item] {
                    continue;
                }
                match build_hole(&mut self.layers, (row, item), self.board.copper_layer_count) {
                    Some(Bored::Via(via)) => self.board.tracks.push(via),
                    Some(Bored::Footprint(footprint)) => self.board.footprints.push(footprint.into()),
                    None => unread += 1,
                }
            }
        }
        if unread > 0 {
            log.warning(&format!("{unread} holes could not be read and are left out."));
        }
    }

    fn outline(&mut self, origin: V2) {
        if self.layers.rows.iter().any(|row| row.role == Role::Graphic(EDGE_CUTS)) {
            return;
        }
        let shapes: Vec<Drawing> = profile(self.package, &self.step, origin).iter().flat_map(|contour| contour_shapes(contour, EDGE_CUTS, EDGE_WIDTH)).map(Drawing::Shape).collect();
        self.board.drawings.extend(shapes);
    }

    fn rest(&mut self, log: &mut WxLog) {
        let nets_known = !self.eda.feature_nets.is_empty();
        let (mut negative, mut unread) = (0, 0);
        let mut zones: Vec<(f64, Zone)> = Vec::new();
        for row in 0..self.layers.rows.len() {
            let role = self.layers.rows[row].role;
            for item in 0..self.layers.rows[row].used.len() {
                if self.layers.rows[row].used[item] || matches!(role, Role::Drill { .. }) {
                    continue;
                }
                let feature = &self.layers.rows[row].features.items[item];
                if feature.negative {
                    negative += 1;
                    continue;
                }
                let teardrop = feature.teardrop;
                let net = self.layers.rows[row].nets[item];
                let shape = match role {
                    Role::Copper(layer) => {
                        if !teardrop && (net != 0 || !nets_known) {
                            if let Some(track) = self.track((row, item), layer, net) {
                                self.board.tracks.push(BoardTrack::Track(track));
                                continue;
                            }
                            if let Form::Surface(contours) = self.layers.form((row, item)) {
                                zones.extend(zones_of(&surface(contours), layer, net));
                                continue;
                            }
                        }
                        self.graphic((row, item), layer, net)
                    }
                    Role::Graphic(layer) => {
                        if let Some(text) = self.text((row, item), layer) {
                            self.board.drawings.push(Drawing::Text(Box::new(text)));
                            continue;
                        }
                        self.graphic((row, item), layer, 0)
                    }
                    Role::Drill { .. } => None,
                };
                let Some(shape) = shape else {
                    unread += 1;
                    continue;
                };
                match self.owner(&shape) {
                    Some(owner) => self.board.footprints[owner].drawings.push(Drawing::Shape(shape)),
                    None => self.board.drawings.push(Drawing::Shape(shape)),
                }
            }
        }
        zones.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (priority, (_, mut zone)) in zones.into_iter().enumerate() {
            zone.priority = priority as u32;
            self.board.zones.push(zone.into());
        }
        if negative > 0 {
            log.warning(&format!("{negative} cut-outs that are drawn over other shapes are left out. Compare the copper with the original."));
        }
        if unread > 0 {
            log.warning(&format!("{unread} shapes could not be read and are left out."));
        }
    }

    fn track(&self, (row, item): Spot, layer: PcbLayerId, net: i32) -> Option<Track> {
        let width = |symbol| Some(self.layers.symbols.width(&self.layers.rows[row].features, symbol)).filter(|&width| width > 0);
        let (start, mid, end, width) = match *self.layers.form((row, item)) {
            Form::Line { start, end, symbol } if start != end => (start, None, end, width(symbol)?),
            Form::Arc { start, end, centre, clockwise, symbol } if start != end => (start, Some(arc_point(start, end, centre, clockwise, 0.5)), end, width(symbol)?),
            _ => return None,
        };
        Some(Track { start, mid, end, width, layer, has_solder_mask: false, local_solder_mask_margin: None, net, locked: false, uuid: Kiid::random() })
    }

    fn graphic(&self, (row, item): Spot, layer: PcbLayerId, net: i32) -> Option<Shape> {
        let features = &self.layers.rows[row].features;
        let width = |symbol| self.layers.symbols.width(features, symbol);
        let disc = |centre: V2, diameter: i32| {
            let mut shape = EdaShape::new(ShapeType::Circle);
            shape.start = centre;
            shape.end = V2::new(centre.x + diameter / 2, centre.y);
            shape.stroke = Stroke::new(0, LineStyle::Solid);
            shape.fill = FillType::FilledShape;
            shape
        };
        let base = match *self.layers.form((row, item)) {
            Form::Line { start, end, symbol } if start == end => disc(start, width(symbol)),
            Form::Line { start, end, symbol } => stroke(start, end, None, width(symbol)),
            Form::Arc { start, end, centre, clockwise, symbol } => stroke(start, end, Some((centre, clockwise)), width(symbol)),
            Form::Pad { at, symbol, turn } => match self.layers.symbols.outline(features, symbol)? {
                Outline::Round(diameter) => disc(at, diameter),
                outline => filled_polygon(&outline.polygon(at, turn)),
            },
            Form::Surface(ref contours) => {
                let set = surface(contours);
                if set.outline_count() == 0 {
                    return None;
                }
                filled_polygon(&set)
            }
            Form::Text { .. } | Form::Unread => return None,
        };
        Some(shape_on(base, layer, net))
    }

    fn text(&self, spot: Spot, layer: PcbLayerId) -> Option<Text> {
        let Form::Text { at, turn, size, text } = self.layers.form(spot) else { return None };
        let mut shown = Text::new_on_board();
        shown.layer = layer;
        shown.base.text = text.clone();
        shown.base.pos = *at;
        shown.base.size = *size;
        shown.base.angle = EdaAngle(angle_of(Turn { mirrored: false, ..*turn }));
        shown.base.mirrored = turn.mirrored;
        (shown.base.h_align, shown.base.v_align) = (HAlign::Left, VAlign::Bottom);
        Some(shown)
    }

    fn owner(&self, shape: &Shape) -> Option<usize> {
        let back = match shape.layer {
            F_SILKS | F_FAB | F_CRTYD | F_ADHES => false,
            B_SILKS | B_FAB | B_CRTYD | B_ADHES => true,
            _ => return None,
        };
        let mut set = ShapePolySet::new();
        shape.base.transform_shape_to_polygon(&mut set, 0, MAX_ERROR, crate::geom::shape::ErrorLoc::Inside, true);
        let bbox = set.bbox(0);
        let inside = self.bodies.iter().filter(|(body, index)| (self.board.footprints[*index].layer == B_CU) == back && body.contains_box(&bbox));
        inside.min_by_key(|(body, _)| body.width() * body.height()).map(|&(_, index)| index)
    }
}

fn zones_of(set: &ShapePolySet, layer: PcbLayerId, net: i32) -> Vec<(f64, Zone)> {
    set.cpolygons()
        .iter()
        .map(|polygon| {
            let mut whole = ShapePolySet::from_outline(&polygon[0]);
            let area = whole.area();
            for hole in &polygon[1..] {
                whole.add_hole(hole, 0);
            }
            whole.fracture(true);
            let mut zone = Zone::new();
            zone.net = net;
            zone.set_layer_set(Lset::of(&[layer]));
            zone.outline.extend(polygon.iter().map(line_chain));
            zone.fills.insert(layer, ZoneFill { outlines: file_poly(&whole).into_iter().flatten().collect(), islands: BTreeSet::new() });
            zone.is_filled = true;
            (area, zone)
        })
        .collect()
}

fn fields(footprint: &mut Footprint, component: &Component, back: bool) {
    let property = |names: &[&str]| names.iter().find_map(|wanted| component.properties.iter().find(|(name, value)| !value.is_empty() && name.eq_ignore_ascii_case(wanted))).map(|(_, value)| value.clone());
    let value = property(&["value", "val", "comp_value"]).unwrap_or_else(|| component.part.clone());
    let silk = field_layer(back, F_SILKS, B_SILKS);
    let fab = field_layer(back, F_FAB, B_FAB);
    for field in &mut footprint.fields {
        let (text, layer) = match field.id {
            FieldId::Reference => (component.name.clone(), silk),
            FieldId::Value => (value.clone(), fab),
            FieldId::Datasheet => (property(&["datasheet"]).unwrap_or_default(), fab),
            FieldId::Description => (property(&["description"]).unwrap_or_default(), fab),
            _ => continue,
        };
        field.text.base.text = text;
        field.text.base.mirrored = back;
        field.text.base.visible = false;
        field.text.layer = layer;
    }
    for (name, value) in &component.properties {
        if value.is_empty() || footprint.field_by_name(name).is_some() || ["value", "datasheet", "description"].contains(&name.to_lowercase().as_str()) {
            continue;
        }
        let mut text = Text::new_in_footprint(component.at, footprint.layer);
        text.layer = fab;
        text.base.text = value.clone();
        text.base.mirrored = back;
        text.base.visible = false;
        footprint.fields.push(Field { text, id: FieldId::User, ordinal: footprint.next_field_ordinal(), name: name.clone() });
    }
}
