// Port of KiCad 10.0.8 common/api/api_utils.cpp and common/api/api_text_attributes.cpp, with the protobuf
// Serialize and Deserialize methods of common/eda_text.cpp and common/eda_shape.cpp.

use kelvin_engine::pcb::shape::ARC_HIGH_DEF;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::polyline::{LineChain, ShapeArc};
use kelvin_engine::pcb::shape::{ArcMidData, EdaShape, FillType, PolySet, ShapeType, Stroke, StrokeColor};
use kelvin_engine::pcb::text::EdaText;
use kelvin_engine::pcb::trigo::EdaAngle;
use kelvin_engine::pcb::units::ki_round;


use crate::enums::{h_align_from_proto, h_align_to_proto, line_style_from_proto, line_style_to_proto, v_align_from_proto, v_align_to_proto};
use crate::kiapi::common::types as ct;

const KICAD_FONT_NAME: &str = "KiCad Font";

pub fn pack_kiid(id: Kiid) -> Option<ct::Kiid> {
    Some(ct::Kiid { value: id.to_string() })
}

#[derive(Debug)]
pub struct OutOfRange {
    pub field: &'static str,
    pub value: i64,
}

impl std::fmt::Display for OutOfRange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the {} value {} is outside the 32-bit range", self.field, self.value)
    }
}

impl std::error::Error for OutOfRange {}

#[derive(Debug)]
pub enum UnpackError {
    OutOfRange(OutOfRange),
    Refused(String),
}

impl std::fmt::Display for UnpackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UnpackError::OutOfRange(error) => write!(f, "{error}"),
            UnpackError::Refused(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for UnpackError {}

impl From<OutOfRange> for UnpackError {
    fn from(error: OutOfRange) -> UnpackError {
        UnpackError::OutOfRange(error)
    }
}

impl From<OutOfRange> for crate::kiapi::common::ApiResponseStatus {
    fn from(error: OutOfRange) -> crate::kiapi::common::ApiResponseStatus {
        crate::kiapi::common::ApiResponseStatus { status: crate::kiapi::common::ApiStatusCode::AsBadRequest as i32, error_message: error.to_string() }
    }
}

impl From<UnpackError> for crate::kiapi::common::ApiResponseStatus {
    fn from(error: UnpackError) -> crate::kiapi::common::ApiResponseStatus {
        crate::kiapi::common::ApiResponseStatus { status: crate::kiapi::common::ApiStatusCode::AsBadRequest as i32, error_message: error.to_string() }
    }
}

pub fn kiid_or_random(id: Option<&ct::Kiid>) -> Kiid {
    Kiid::parse(id.map_or("", |id| &id.value)).unwrap_or_else(Kiid::random)
}

pub fn pack_vector2(v: V2) -> Option<ct::Vector2> {
    Some(ct::Vector2 { x_nm: i64::from(v.x), y_nm: i64::from(v.y) })
}

pub fn unpack_vector2(v: Option<&ct::Vector2>, field: &'static str) -> Result<V2, OutOfRange> {
    match v {
        None => Ok(V2::default()),
        Some(v) => Ok(V2 {
            x: i32::try_from(v.x_nm).map_err(|_| OutOfRange { field, value: v.x_nm })?,
            y: i32::try_from(v.y_nm).map_err(|_| OutOfRange { field, value: v.y_nm })?,
        }),
    }
}

pub fn pack_distance(value: i32) -> Option<ct::Distance> {
    Some(ct::Distance { value_nm: i64::from(value) })
}

pub fn unpack_distance(value: Option<&ct::Distance>, field: &'static str) -> Result<i32, OutOfRange> {
    match value {
        None => Ok(0),
        Some(distance) => i32::try_from(distance.value_nm).map_err(|_| OutOfRange { field, value: distance.value_nm }),
    }
}

pub fn pack_angle(angle: EdaAngle) -> Option<ct::Angle> {
    Some(ct::Angle { value_degrees: angle.degrees() })
}

pub fn unpack_angle(angle: Option<&ct::Angle>) -> EdaAngle {
    EdaAngle(angle.map_or(0.0, |a| a.value_degrees))
}

pub fn locked_state(locked: bool) -> i32 {
    if locked { ct::LockedState::LsLocked as i32 } else { ct::LockedState::LsUnlocked as i32 }
}

pub fn is_locked(state: i32) -> bool {
    state == ct::LockedState::LsLocked as i32
}

pub fn pack_box2(position: V2, size: V2) -> ct::Box2 {
    ct::Box2 { position: pack_vector2(position), size: pack_vector2(size) }
}

pub fn pack_poly_line(chain: &LineChain) -> ct::PolyLine {
    use ct::poly_line_node::Geometry;
    let mut nodes = Vec::new();
    for vertex in 0..chain.point_count() {
        if chain.is_arc_start(vertex) {
            let arc = &chain.arcs[chain.arc_index(vertex) as usize];
            let arc = ct::ArcStartMidEnd { start: pack_vector2(arc.start), mid: pack_vector2(arc.mid), end: pack_vector2(arc.end) };
            nodes.push(ct::PolyLineNode { geometry: Some(Geometry::Arc(arc)) });
        } else if !chain.is_arc_segment(vertex) {
            nodes.push(ct::PolyLineNode { geometry: pack_vector2(chain.points[vertex]).map(Geometry::Point) });
        }
    }
    ct::PolyLine { nodes, closed: chain.closed }
}

thread_local! {
    static KEEP_CLOSING_POINT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub struct KeepClosingPoint;

impl KeepClosingPoint {
    pub fn new() -> KeepClosingPoint {
        KEEP_CLOSING_POINT.set(true);
        KeepClosingPoint
    }
}

impl Drop for KeepClosingPoint {
    fn drop(&mut self) {
        KEEP_CLOSING_POINT.set(false);
    }
}

pub fn unpack_poly_line(input: &ct::PolyLine) -> Result<LineChain, OutOfRange> {
    use ct::poly_line_node::Geometry;
    let mut chain = LineChain::default();
    for node in &input.nodes {
        match &node.geometry {
            Some(Geometry::Point(point)) => chain.append(unpack_vector2(Some(point), "points")?),
            Some(Geometry::Arc(arc)) => chain.append_arc(ShapeArc::new(
                unpack_vector2(arc.start.as_ref(), "points")?,
                unpack_vector2(arc.mid.as_ref(), "points")?,
                unpack_vector2(arc.end.as_ref(), "points")?,
            )),
            None => {}
        }
    }
    if KEEP_CLOSING_POINT.get() {
        chain.closed = input.closed;
    } else {
        chain.set_closed(input.closed);
    }
    Ok(chain)
}

pub fn pack_poly_set(poly: &PolySet) -> ct::PolySet {
    let polygons = poly
        .iter()
        .filter(|polygon| !polygon.is_empty())
        .map(|polygon| ct::PolygonWithHoles {
            outline: Some(pack_poly_line(&polygon[0])),
            holes: polygon[1..].iter().map(pack_poly_line).collect(),
        })
        .collect();
    ct::PolySet { polygons }
}

pub fn unpack_poly_set(input: &ct::PolySet) -> Result<PolySet, OutOfRange> {
    let mut polygons = Vec::new();
    for polygon in &input.polygons {
        let mut chains = vec![unpack_poly_line(polygon.outline.as_ref().unwrap_or(&ct::PolyLine::default()))?];
        for hole in &polygon.holes {
            chains.push(unpack_poly_line(hole)?);
        }
        polygons.push(chains);
    }
    Ok(polygons.into_iter().collect())
}

pub fn pack_stroke_color(color: StrokeColor) -> ct::Color {
    ct::Color { r: f64::from(color.r) / 255.0, g: f64::from(color.g) / 255.0, b: f64::from(color.b) / 255.0, a: color.a }
}

pub fn unpack_stroke_color(color: &ct::Color) -> StrokeColor {
    let component = |value: f64| ki_round(value.clamp(0.0, 1.0) * 255.0);
    StrokeColor { r: component(color.r), g: component(color.g), b: component(color.b), a: color.a.clamp(0.0, 1.0) }
}

pub fn pack_stroke(stroke: &Stroke) -> ct::StrokeAttributes {
    ct::StrokeAttributes {
        width: pack_distance(stroke.width),
        style: line_style_to_proto(stroke.style) as i32,
        color: (!stroke.color.is_unspecified()).then(|| pack_stroke_color(stroke.color)),
    }
}

pub fn unpack_stroke(stroke: &mut Stroke, input: &ct::StrokeAttributes) -> Result<(), OutOfRange> {
    stroke.width = unpack_distance(input.width.as_ref(), "width")?;
    stroke.style = line_style_from_proto(input.style());
    stroke.color = input.color.as_ref().map_or(StrokeColor::default(), unpack_stroke_color);
    Ok(())
}

pub fn pack_text_attributes(text: &EdaText) -> ct::TextAttributes {
    ct::TextAttributes {
        font_name: text.font_name.clone(),
        horizontal_alignment: h_align_to_proto(text.h_align) as i32,
        vertical_alignment: v_align_to_proto(text.v_align) as i32,
        angle: pack_angle(text.angle),
        line_spacing: text.line_spacing,
        stroke_width: pack_distance(text.stroke_width),
        italic: text.italic,
        bold: text.bold,
        underlined: false,
        visible: true,
        mirrored: text.mirrored,
        multiline: text.multiline,
        keep_upright: text.keep_upright,
        size: pack_vector2(text.size),
        color: None,
    }
}

pub fn unpack_text_attributes(text: &mut EdaText, input: ct::TextAttributes) -> Result<(), OutOfRange> {
    text.bold = input.bold;
    text.italic = input.italic;
    text.mirrored = input.mirrored;
    text.multiline = input.multiline;
    text.keep_upright = input.keep_upright;
    text.size = unpack_vector2(input.size.as_ref(), "size")?;
    text.angle = unpack_angle(input.angle.as_ref());
    text.line_spacing = input.line_spacing;
    text.stroke_width = unpack_distance(input.stroke_width.as_ref(), "stroke_width")?;
    text.h_align = h_align_from_proto(input.horizontal_alignment());
    text.v_align = v_align_from_proto(input.vertical_alignment());
    if !input.font_name.is_empty() {
        text.font_name = if input.font_name.starts_with(KICAD_FONT_NAME) { String::new() } else { input.font_name };
    }
    Ok(())
}

pub fn pack_text(text: &EdaText) -> ct::Text {
    let attributes = pack_text_attributes(text);
    ct::Text {
        position: pack_vector2(text.pos),
        attributes: Some(attributes),
        text: text.text.clone(),
        hyperlink: text.hyperlink.clone(),
    }
}

pub fn unpack_text(text: &mut EdaText, input: ct::Text) -> Result<(), OutOfRange> {
    text.text = input.text;
    text.hyperlink = input.hyperlink;
    text.pos = unpack_vector2(input.position.as_ref(), "position")?;
    if let Some(attributes) = input.attributes {
        unpack_text_attributes(text, attributes)?;
    }
    Ok(())
}

pub fn pack_shape(shape: &EdaShape) -> ct::GraphicShape {
    use ct::graphic_shape::Geometry;
    let fill_type = if shape.fill == FillType::FilledShape { ct::GraphicFillType::GftFilled } else { ct::GraphicFillType::GftUnfilled };
    let attributes = ct::GraphicAttributes {
        stroke: Some(pack_stroke(&shape.stroke)),
        fill: Some(ct::GraphicFillAttributes { fill_type: fill_type as i32, color: None }),
    };
    let geometry = match shape.shape {
        ShapeType::Segment => Geometry::Segment(ct::GraphicSegmentAttributes { start: pack_vector2(shape.start), end: pack_vector2(shape.end) }),
        ShapeType::Rectangle => Geometry::Rectangle(ct::GraphicRectangleAttributes {
            top_left: pack_vector2(shape.start),
            bottom_right: pack_vector2(shape.end),
            corner_radius: pack_distance(shape.corner_radius),
        }),
        ShapeType::Arc => Geometry::Arc(ct::GraphicArcAttributes {
            start: pack_vector2(shape.start),
            mid: pack_vector2(shape.arc_mid()),
            end: pack_vector2(shape.end),
        }),
        ShapeType::Circle => Geometry::Circle(ct::GraphicCircleAttributes { center: pack_vector2(shape.start), radius_point: pack_vector2(shape.end) }),
        ShapeType::Poly => Geometry::Polygon(pack_poly_set(&shape.poly)),
        ShapeType::Bezier => Geometry::Bezier(ct::GraphicBezierAttributes {
            start: pack_vector2(shape.start),
            control1: pack_vector2(shape.bezier_c1),
            control2: pack_vector2(shape.bezier_c2),
            end: pack_vector2(shape.end),
        }),
        ShapeType::Ellipse | ShapeType::EllipseArc => {
            let mut chain = LineChain { closed: shape.shape == ShapeType::Ellipse, ..LineChain::default() };
            for point in shape.ellipse_points(ARC_HIGH_DEF) {
                chain.append(point);
            }
            Geometry::Polygon(pack_poly_set(&vec![vec![chain]]))
        }
    };
    ct::GraphicShape { attributes: Some(attributes), geometry: Some(geometry) }
}

pub fn unpack_shape(shape: &mut EdaShape, input: &ct::GraphicShape) -> Result<(), OutOfRange> {
    use ct::graphic_shape::Geometry;
    shape.start = V2::default();
    shape.end = V2::default();
    shape.arc_center = V2::default();
    shape.arc_mid_data = ArcMidData::default();
    shape.bezier_c1 = V2::default();
    shape.bezier_c2 = V2::default();
    shape.proxy_item = false;
    let attributes = &input.attributes.unwrap_or_default();
    let filled = attributes.fill.as_ref().is_some_and(|fill| fill.fill_type() == ct::GraphicFillType::GftFilled);
    shape.fill = if filled { FillType::FilledShape } else { FillType::NoFill };
    unpack_stroke(&mut shape.stroke, &attributes.stroke.unwrap_or_default())?;
    match &input.geometry {
        Some(Geometry::Segment(segment)) => {
            shape.shape = ShapeType::Segment;
            shape.start = unpack_vector2(segment.start.as_ref(), "start")?;
            shape.end = unpack_vector2(segment.end.as_ref(), "end")?;
        }
        Some(Geometry::Rectangle(rectangle)) => {
            shape.shape = ShapeType::Rectangle;
            shape.start = unpack_vector2(rectangle.top_left.as_ref(), "top_left")?;
            shape.end = unpack_vector2(rectangle.bottom_right.as_ref(), "bottom_right")?;
            shape.set_corner_radius(unpack_distance(rectangle.corner_radius.as_ref(), "corner_radius")?);
        }
        Some(Geometry::Arc(arc)) => {
            shape.shape = ShapeType::Arc;
            shape.set_arc_geometry(unpack_vector2(arc.start.as_ref(), "start")?, unpack_vector2(arc.mid.as_ref(), "mid")?, unpack_vector2(arc.end.as_ref(), "end")?);
        }
        Some(Geometry::Circle(circle)) => {
            shape.shape = ShapeType::Circle;
            shape.start = unpack_vector2(circle.center.as_ref(), "center")?;
            shape.end = unpack_vector2(circle.radius_point.as_ref(), "radius_point")?;
        }
        Some(Geometry::Polygon(polygon)) => {
            shape.shape = ShapeType::Poly;
            shape.poly = unpack_poly_set(polygon)?;
        }
        Some(Geometry::Bezier(bezier)) => {
            shape.shape = ShapeType::Bezier;
            shape.start = unpack_vector2(bezier.start.as_ref(), "start")?;
            shape.bezier_c1 = unpack_vector2(bezier.control1.as_ref(), "control1")?;
            shape.bezier_c2 = unpack_vector2(bezier.control2.as_ref(), "control2")?;
            shape.end = unpack_vector2(bezier.end.as_ref(), "end")?;
        }
        None => {}
    }
    Ok(())
}

pub fn pack_any<M: prost::Name>(msg: &M) -> prost_types::Any {
    prost_types::Any { type_url: M::type_url(), value: msg.encode_to_vec() }
}

pub fn unpack_any<M: prost::Name + Default>(any: &prost_types::Any) -> Option<M> {
    let name = any.type_url.rsplit_once('/').map_or(any.type_url.as_str(), |(_, name)| name);
    if name != M::full_name() {
        return None;
    }
    M::decode(any.value.as_slice()).ok()
}
