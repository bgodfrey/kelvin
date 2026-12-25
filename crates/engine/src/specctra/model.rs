// Port of KiCad 10.0.8 pcbnew/specctra_import_export/specctra.h and specctra.cpp, element classes from POINT to STRUCTURE.

use super::out::{g6, Out};
use super::tokens::T;

pub const T_NONE_CODE: i32 = -12;

pub const BUILD_VERSION: &str = "10.0.8";

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub fn new(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    pub fn fix_negative_zero(&mut self) {
        if self.x == 0.0 {
            self.x = 0.0;
        }
        if self.y == 0.0 {
            self.y = 0.0;
        }
    }

    pub fn format(&self, out: &mut Out, nest_level: usize) {
        out.print(nest_level, &format!(" {} {}", g6(self.x), g6(self.y)));
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Property {
    pub name: String,
    pub value: String,
}

impl Property {
    pub fn format(&self, out: &mut Out, nest_level: usize) {
        let text = format!("({} {})\n", out.quote(&self.name), out.quote(&self.value));
        out.print(nest_level, &text);
    }
}

pub fn format_properties(properties: &[Property], out: &mut Out, nest_level: usize) {
    for property in properties {
        property.format(out, nest_level);
    }
}

pub fn format_elem(out: &mut Out, nest_level: usize, name: &str, contents: impl FnOnce(&mut Out, usize)) {
    out.print(nest_level, &format!("({name}\n"));
    contents(out, nest_level + 1);
    out.print(nest_level, ")\n");
}

#[derive(Debug, Clone, PartialEq)]
pub struct Parser {
    pub string_quote: char,
    pub space_in_quoted_tokens: bool,
    pub case_sensitive: bool,
    pub wires_include_testpoint: bool,
    pub routes_include_testpoint: bool,
    pub routes_include_guides: bool,
    pub routes_include_image_conductor: bool,
    pub via_rotate_first: bool,
    pub generated_by_freeroute: bool,
    pub constants: Vec<(String, String)>,
    pub host_cad: String,
    pub host_version: String,
}

impl Parser {
    pub fn new() -> Parser {
        Parser {
            string_quote: '"',
            space_in_quoted_tokens: false,
            case_sensitive: false,
            wires_include_testpoint: false,
            routes_include_testpoint: false,
            routes_include_guides: false,
            routes_include_image_conductor: false,
            via_rotate_first: true,
            generated_by_freeroute: false,
            constants: Vec::new(),
            host_cad: "KiCad's Pcbnew".to_string(),
            host_version: BUILD_VERSION.to_string(),
        }
    }

    pub fn format(&self, out: &mut Out, nest_level: usize) {
        format_elem(out, nest_level, "parser", |out, nest| self.format_contents(out, nest));
    }

    pub fn format_contents(&self, out: &mut Out, nest_level: usize) {
        out.print(nest_level, &format!("(string_quote {})\n", self.string_quote));
        out.print(nest_level, &format!("(space_in_quoted_tokens {})\n", on_off(self.space_in_quoted_tokens)));
        out.print(nest_level, &format!("(host_cad \"{}\")\n", self.host_cad));
        out.print(nest_level, &format!("(host_version \"{}\")\n", self.host_version));

        for (name, value) in &self.constants {
            let text = format!("(constant {} {})\n", out.quote(name), out.quote(value));
            out.print(nest_level, &text);
        }

        if self.routes_include_testpoint || self.routes_include_guides || self.routes_include_image_conductor {
            let text = format!(
                "(routes_include{}{}{})\n",
                if self.routes_include_testpoint { " testpoint" } else { "" },
                if self.routes_include_guides { " guides" } else { "" },
                if self.routes_include_image_conductor { " image_conductor" } else { "" },
            );
            out.print(nest_level, &text);
        }

        if self.wires_include_testpoint {
            out.print(nest_level, "(wires_include testpoint)\n");
        }

        if !self.via_rotate_first {
            out.print(nest_level, "(via_rotate_first off)\n");
        }

        if self.case_sensitive {
            out.print(nest_level, "(case_sensitive on)\n");
        }
    }
}

fn on_off(value: bool) -> &'static str {
    if value {
        "on"
    } else {
        "off"
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnitRes {
    pub kind: T,
    pub units: T,
    pub value: i32,
}

impl UnitRes {
    pub fn new(kind: T) -> UnitRes {
        UnitRes { kind, units: T::inch, value: 2540000 }
    }

    pub fn format(&self, out: &mut Out, nest_level: usize) {
        let text = if self.kind == T::unit {
            format!("({} {})\n", self.kind.text(), self.units.text())
        } else {
            format!("({} {} {})\n", self.kind.text(), self.units.text(), self.value)
        };
        out.print(nest_level, &text);
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Rectangle {
    pub layer_id: String,
    pub point0: Point,
    pub point1: Point,
}

impl Rectangle {
    pub fn set_corners(&mut self, point0: Point, point1: Point) {
        self.point0 = point0;
        self.point0.fix_negative_zero();
        self.point1 = point1;
        self.point1.fix_negative_zero();
    }

    pub fn format(&self, out: &mut Out, nest_level: usize) {
        let newline = if nest_level > 0 { "\n" } else { "" };
        let text = format!(
            "(rect {} {} {} {} {}){}",
            out.quote(&self.layer_id),
            g6(self.point0.x),
            g6(self.point0.y),
            g6(self.point1.x),
            g6(self.point1.y),
            newline
        );
        out.print(nest_level, &text);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub kind: T,
    pub rules: Vec<String>,
}

impl Rule {
    pub fn new(kind: T) -> Rule {
        Rule { kind, rules: Vec::new() }
    }

    pub fn format(&self, out: &mut Out, nest_level: usize) {
        out.print(nest_level, &format!("({}", self.kind.text()));

        let single_line = self.rules.len() == 1;
        if single_line {
            out.print(0, &format!(" {})", self.rules[0]));
        } else {
            out.print(0, "\n");
            for rule in &self.rules {
                out.print(nest_level + 1, &format!("{rule}\n"));
            }
            out.print(nest_level, ")");
        }

        if nest_level > 0 || !single_line {
            out.print(0, "\n");
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LayerRule {
    pub layer_ids: Vec<String>,
    pub rule: Option<Rule>,
}

impl LayerRule {
    pub fn format(&self, out: &mut Out, nest_level: usize) {
        out.print(nest_level, "(layer_rule");
        for layer in &self.layer_ids {
            out.print(0, &format!(" {}", out.quote(layer)));
        }
        out.print(0, "\n");
        if let Some(rule) = &self.rule {
            rule.format(out, nest_level + 1);
        }
        out.print(nest_level, ")\n");
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    pub kind: T,
    pub layer_id: String,
    pub aperture_width: f64,
    pub points: Vec<Point>,
    pub aperture_type: T,
}

impl Path {
    pub fn new(kind: T) -> Path {
        Path { kind, layer_id: String::new(), aperture_width: 0.0, points: Vec::new(), aperture_type: T::round }
    }

    pub fn format(&self, out: &mut Out, nest_level: usize) {
        let newline = if nest_level > 0 { "\n" } else { "" };
        const RIGHT_MARGIN: usize = 70;
        let text = format!("({} {} {}", self.kind.text(), out.quote(&self.layer_id), g6(self.aperture_width));
        let mut per_line = out.print(nest_level, &text);
        let wrap_nest = (nest_level + 1).max(6);

        for point in &self.points {
            if per_line > RIGHT_MARGIN {
                out.print(0, "\n");
                per_line = out.print(wrap_nest, "");
            } else {
                per_line += out.print(0, "  ");
            }
            per_line += out.print(0, &format!("{} {}", g6(point.x), g6(point.y)));
        }

        if self.aperture_type == T::square {
            out.print(0, "(aperture_type square)");
        }
        out.print(0, &format!("){newline}"));
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Boundary {
    pub kind: T,
    pub paths: Vec<Path>,
    pub rectangle: Option<Rectangle>,
}

impl Boundary {
    pub fn new(kind: T) -> Boundary {
        Boundary { kind, paths: Vec::new(), rectangle: None }
    }

    pub fn format(&self, out: &mut Out, nest_level: usize) {
        out.print(nest_level, &format!("({}\n", self.kind.text()));
        if let Some(rectangle) = &self.rectangle {
            rectangle.format(out, nest_level + 1);
        } else {
            for path in &self.paths {
                path.format(out, nest_level + 1);
            }
        }
        out.print(nest_level, ")\n");
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Circle {
    pub layer_id: String,
    pub diameter: f64,
    pub vertex: Point,
}

impl Circle {
    pub fn format(&self, out: &mut Out, nest_level: usize) {
        let newline = if nest_level > 0 { "\n" } else { "" };
        let text = format!("(circle {} {}", out.quote(&self.layer_id), g6(self.diameter));
        out.print(nest_level, &text);
        if self.vertex.x != 0.0 || self.vertex.y != 0.0 {
            out.print(0, &format!(" {} {}){}", g6(self.vertex.x), g6(self.vertex.y), newline));
        } else {
            out.print(0, &format!("){newline}"));
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Qarc {
    pub layer_id: String,
    pub aperture_width: f64,
    pub vertex: [Point; 3],
}

impl Qarc {
    pub fn format(&self, out: &mut Out, nest_level: usize) {
        let newline = if nest_level > 0 { "\n" } else { "" };
        let text = format!("(qarc {} {}", out.quote(&self.layer_id), g6(self.aperture_width));
        out.print(nest_level, &text);
        for point in &self.vertex {
            out.print(0, &format!("  {} {}", g6(point.x), g6(point.y)));
        }
        out.print(0, &format!("){newline}"));
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ShapeDescriptor {
    Rect(Rectangle),
    Circle(Circle),
    Qarc(Qarc),
    Path(Path),
}

impl ShapeDescriptor {
    pub fn format(&self, out: &mut Out, nest_level: usize) {
        match self {
            ShapeDescriptor::Rect(rectangle) => rectangle.format(out, nest_level),
            ShapeDescriptor::Circle(circle) => circle.format(out, nest_level),
            ShapeDescriptor::Qarc(qarc) => qarc.format(out, nest_level),
            ShapeDescriptor::Path(path) => path.format(out, nest_level),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Window {
    pub shape: Option<ShapeDescriptor>,
}

impl Window {
    pub fn format(&self, out: &mut Out, nest_level: usize) {
        out.print(nest_level, "(window ");
        if let Some(shape) = &self.shape {
            shape.format(out, 0);
        }
        out.print(0, ")\n");
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Keepout {
    pub kind: T,
    pub name: String,
    pub sequence_number: i32,
    pub rules: Option<Rule>,
    pub place_rules: Option<Rule>,
    pub windows: Vec<Window>,
    pub shape: Option<ShapeDescriptor>,
}

impl Keepout {
    pub fn new(kind: T) -> Keepout {
        Keepout { kind, name: String::new(), sequence_number: -1, rules: None, place_rules: None, windows: Vec::new(), shape: None }
    }

    pub fn format(&self, out: &mut Out, nest_level: usize) {
        let mut newline = "\n";
        out.print(nest_level, &format!("({}", self.kind.text()));

        if self.name.is_empty() {
            out.print(0, " \"\"");
        } else {
            out.print(0, &format!(" {}", out.quote(&self.name)));
        }

        if self.sequence_number != -1 {
            out.print(0, &format!(" (sequence_number {})", self.sequence_number));
        }

        if let Some(shape) = &self.shape {
            out.print(0, " ");
            shape.format(out, 0);
        }

        if let Some(rules) = &self.rules {
            out.print(0, newline);
            newline = "";
            rules.format(out, nest_level + 1);
        }

        if let Some(place_rules) = &self.place_rules {
            out.print(0, newline);
            newline = "";
            place_rules.format(out, nest_level + 1);
        }

        if self.windows.is_empty() {
            out.print(0, ")\n");
        } else {
            out.print(0, newline);
            for window in &self.windows {
                window.format(out, nest_level + 1);
            }
            out.print(nest_level, ")\n");
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Via {
    pub padstacks: Vec<String>,
    pub spares: Vec<String>,
}

impl Via {
    pub fn format(&self, out: &mut Out, nest_level: usize) {
        const RIGHT_MARGIN: usize = 80;
        let mut per_line = out.print(nest_level, "(via");

        for padstack in &self.padstacks {
            if per_line > RIGHT_MARGIN {
                out.print(0, "\n");
                per_line = out.print(nest_level + 1, "");
            }
            per_line += out.print(0, &format!(" {}", out.quote(padstack)));
        }

        if !self.spares.is_empty() {
            out.print(0, "\n");
            per_line = out.print(nest_level + 1, "(spare");

            for spare in &self.spares {
                if per_line > RIGHT_MARGIN {
                    out.print(0, "\n");
                    per_line = out.print(nest_level + 2, "");
                }
                per_line += out.print(0, &format!(" {}", out.quote(spare)));
            }

            out.print(0, ")");
        }

        out.print(0, ")\n");
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Classes {
    pub class_ids: Vec<String>,
}

impl Classes {
    pub fn format(&self, out: &mut Out, nest_level: usize) {
        format_elem(out, nest_level, "classes", |out, nest| self.format_contents(out, nest));
    }

    pub fn format_contents(&self, out: &mut Out, nest_level: usize) {
        for class_id in &self.class_ids {
            out.print(nest_level, &format!("{}\n", out.quote(class_id)));
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ClassClassKid {
    Rule(Rule),
    LayerRule(LayerRule),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClassClass {
    pub kind: T,
    pub classes: Option<Classes>,
    pub kids: Vec<ClassClassKid>,
}

impl ClassClass {
    pub fn new(kind: T) -> ClassClass {
        ClassClass { kind, classes: None, kids: Vec::new() }
    }

    pub fn format(&self, out: &mut Out, nest_level: usize) {
        format_elem(out, nest_level, self.kind.text(), |out, nest| self.format_contents(out, nest));
    }

    pub fn format_contents(&self, out: &mut Out, nest_level: usize) {
        if let Some(classes) = &self.classes {
            classes.format(out, nest_level);
        }
        for kid in &self.kids {
            match kid {
                ClassClassKid::Rule(rule) => rule.format(out, nest_level),
                ClassClassKid::LayerRule(layer_rule) => layer_rule.format(out, nest_level),
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TokProp {
    pub kind: T,
    pub value: T,
}

impl TokProp {
    pub fn format(&self, out: &mut Out, nest_level: usize) {
        out.print(nest_level, &format!("({} {})\n", self.kind.text(), self.value.text()));
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StringProp {
    pub kind: T,
    pub value: String,
}

impl StringProp {
    pub fn format(&self, out: &mut Out, nest_level: usize) {
        let text = format!("({} {})\n", self.kind.text(), out.quote(&self.value));
        out.print(nest_level, &text);
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Control {
    pub via_at_smd: bool,
    pub via_at_smd_grid_on: bool,
    pub kids: Vec<TokProp>,
}

impl Control {
    pub fn format(&self, out: &mut Out, nest_level: usize) {
        out.print(nest_level, "(control\n");
        out.print(nest_level + 1, &format!("(via_at_smd {}", on_off(self.via_at_smd)));
        if self.via_at_smd_grid_on {
            out.print(0, " grid on");
        }
        out.print(0, ")\n");
        for kid in &self.kids {
            kid.format(out, nest_level + 1);
        }
        out.print(nest_level, ")\n");
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    pub name: String,
    pub layer_type: T,
    pub direction: T,
    pub cost: i32,
    pub cost_type: T,
    pub rules: Option<Rule>,
    pub use_net: Vec<String>,
    pub properties: Vec<Property>,
}

impl Default for Layer {
    fn default() -> Layer {
        Layer {
            name: String::new(),
            layer_type: T::signal,
            direction: T::NONE,
            cost: -1,
            cost_type: T::NONE,
            rules: None,
            use_net: Vec::new(),
            properties: Vec::new(),
        }
    }
}

impl Layer {
    pub fn format(&self, out: &mut Out, nest_level: usize) {
        out.print(nest_level, &format!("(layer {}\n", out.quote(&self.name)));
        out.print(nest_level + 1, &format!("(type {})\n", self.layer_type.text()));

        if !self.properties.is_empty() {
            out.print(nest_level + 1, "(property\n");
            format_properties(&self.properties, out, nest_level + 2);
            out.print(nest_level + 1, ")\n");
        }

        if self.direction != T::NONE {
            out.print(nest_level + 1, &format!("(direction {})\n", self.direction.text()));
        }

        if let Some(rules) = &self.rules {
            rules.format(out, nest_level + 1);
        }

        if self.cost != -1 {
            if self.cost < 0 {
                out.print(nest_level + 1, &format!("(cost {}", -self.cost));
            } else {
                let name = T::from_dsn_code(self.cost).map_or("???", T::text);
                out.print(nest_level + 1, &format!("(cost {name}"));
            }
            if self.cost_type != T::NONE {
                out.print(0, &format!(" (type {})", self.cost_type.text()));
            }
            out.print(0, ")\n");
        }

        if !self.use_net.is_empty() {
            out.print(nest_level + 1, "(use_net");
            for net in &self.use_net {
                out.print(0, &format!(" {}", out.quote(net)));
            }
            out.print(0, ")\n");
        }

        out.print(nest_level, ")\n");
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SpecctraLayerPair {
    pub layer_id0: String,
    pub layer_id1: String,
    pub layer_weight: f64,
}

impl SpecctraLayerPair {
    pub fn format(&self, out: &mut Out, nest_level: usize) {
        let text = format!(
            "(layer_pair {} {} {})\n",
            out.quote(&self.layer_id0),
            out.quote(&self.layer_id1),
            g6(self.layer_weight)
        );
        out.print(nest_level, &text);
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LayerNoiseWeight {
    pub layer_pairs: Vec<SpecctraLayerPair>,
}

impl LayerNoiseWeight {
    pub fn format(&self, out: &mut Out, nest_level: usize) {
        out.print(nest_level, "(layer_noise_weight\n");
        for pair in &self.layer_pairs {
            pair.format(out, nest_level + 1);
        }
        out.print(nest_level, ")\n");
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RegionKid {
    StringProp(StringProp),
    ClassClass(ClassClass),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Region {
    pub region_id: String,
    pub rectangle: Option<Rectangle>,
    pub polygon: Option<Path>,
    pub kids: Vec<RegionKid>,
    pub rules: Option<Rule>,
}

impl Region {
    pub fn format(&self, out: &mut Out, nest_level: usize) {
        format_elem(out, nest_level, "region", |out, nest| self.format_contents(out, nest));
    }

    pub fn format_contents(&self, out: &mut Out, nest_level: usize) {
        if !self.region_id.is_empty() {
            out.print(nest_level, &format!("{}\n", out.quote(&self.region_id)));
        }
        if let Some(rectangle) = &self.rectangle {
            rectangle.format(out, nest_level);
        }
        if let Some(polygon) = &self.polygon {
            polygon.format(out, nest_level);
        }
        for kid in &self.kids {
            match kid {
                RegionKid::StringProp(prop) => prop.format(out, nest_level),
                RegionKid::ClassClass(class_class) => class_class.format(out, nest_level),
            }
        }
        if let Some(rules) = &self.rules {
            rules.format(out, nest_level);
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    pub grid_type: T,
    pub dimension: f64,
    pub direction: T,
    pub offset: f64,
    pub image_type: T,
}

impl Default for Grid {
    fn default() -> Grid {
        Grid { grid_type: T::via, dimension: 0.0, direction: T::NONE, offset: 0.0, image_type: T::NONE }
    }
}

impl Grid {
    pub fn format(&self, out: &mut Out, nest_level: usize) {
        out.print(nest_level, &format!("(grid {} {}", self.grid_type.text(), g6(self.dimension)));

        if self.grid_type == T::place {
            if self.image_type == T::smd || self.image_type == T::pin {
                out.print(0, &format!(" (image_type {})", self.image_type.text()));
            }
        } else if self.direction == T::x || self.direction == T::y {
            out.print(0, &format!(" (direction {})", self.direction.text()));
        }

        if self.offset != 0.0 {
            out.print(0, &format!(" (offset {})", g6(self.offset)));
        }

        out.print(0, ")\n");
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct StructureOut {
    pub layers: Vec<Layer>,
    pub rules: Option<Rule>,
}

impl StructureOut {
    pub fn format(&self, out: &mut Out, nest_level: usize) {
        format_elem(out, nest_level, "structure_out", |out, nest| self.format_contents(out, nest));
    }

    pub fn format_contents(&self, out: &mut Out, nest_level: usize) {
        for layer in &self.layers {
            layer.format(out, nest_level);
        }
        if let Some(rules) = &self.rules {
            rules.format(out, nest_level);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Structure {
    pub unit: Option<UnitRes>,
    pub layers: Vec<Layer>,
    pub layer_noise_weight: Option<LayerNoiseWeight>,
    pub boundary: Option<Boundary>,
    pub place_boundary: Option<Boundary>,
    pub via: Option<Via>,
    pub control: Option<Control>,
    pub rules: Option<Rule>,
    pub keepouts: Vec<Keepout>,
    pub planes: Vec<Keepout>,
    pub regions: Vec<Region>,
    pub place_rules: Option<Rule>,
    pub grids: Vec<Grid>,
    pub kids: Vec<StringProp>,
}

impl Structure {
    pub fn format(&self, out: &mut Out, nest_level: usize) {
        format_elem(out, nest_level, "structure", |out, nest| self.format_contents(out, nest));
    }

    pub fn format_contents(&self, out: &mut Out, nest_level: usize) {
        if let Some(unit) = &self.unit {
            unit.format(out, nest_level);
        }
        for layer in &self.layers {
            layer.format(out, nest_level);
        }
        if let Some(layer_noise_weight) = &self.layer_noise_weight {
            layer_noise_weight.format(out, nest_level);
        }
        if let Some(boundary) = &self.boundary {
            boundary.format(out, nest_level);
        }
        if let Some(place_boundary) = &self.place_boundary {
            place_boundary.format(out, nest_level);
        }
        for plane in &self.planes {
            plane.format(out, nest_level);
        }
        for region in &self.regions {
            region.format(out, nest_level);
        }
        for keepout in &self.keepouts {
            keepout.format(out, nest_level);
        }
        if let Some(via) = &self.via {
            via.format(out, nest_level);
        }
        if let Some(control) = &self.control {
            control.format(out, nest_level);
        }
        for kid in &self.kids {
            kid.format(out, nest_level);
        }
        if let Some(rules) = &self.rules {
            rules.format(out, nest_level);
        }
        if let Some(place_rules) = &self.place_rules {
            place_rules.format(out, nest_level);
        }
        for grid in &self.grids {
            grid.format(out, nest_level);
        }
    }
}
