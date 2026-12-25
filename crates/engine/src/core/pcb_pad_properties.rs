// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_pad_properties.cpp (transferDataToPad and TransferDataFromWindow for a pad of the board, in the normal padstack mode), with the checks of PAD::CheckPad.

use serde_json::Value as Json;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::libeval::layers::layer_name;
use crate::pcb::layer::{B_ADHES, B_CU, B_MASK, B_PASTE, B_SILKS, DWGS_USER, ECO1_USER, ECO2_USER, F_ADHES, F_CU, F_MASK, F_PASTE, F_SILKS, Lset, PcbLayerId};
use crate::pcb::pad::{Pad, PadAttrib, PadProp};
use crate::pcb::padstack::{DrillShape, PadShape, PadstackMode, PostMachining, PostMachiningMode, UnconnectedLayerMode};
use crate::pcb::trigo::EdaAngle;

use crate::core::pcb_edit::set_given;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::pcb_delete::modify_footprint;
use super::pcb_net_query::shown_net;
use super::pcb_zone_edit::{ZONE_OVERRIDES, zone_connection};
use super::pcb_pad_primitives;
use super::pcb_transform::reverse_pad_of_back_footprint;
use super::{CommandError, bad};

const EMPTY: &str = "Without it the pad keeps its value.";

const TECHNICAL: [PcbLayerId; 10] = [F_ADHES, B_ADHES, F_PASTE, B_PASTE, F_SILKS, B_SILKS, F_MASK, B_MASK, ECO1_USER, ECO2_USER];

pub(super) const ARGS: &[ArgDef] = &[
        ArgDef::new("selection", ArgKind::Ids, "The pads to edit.").required(),
        ArgDef::new("number", ArgKind::Text, "The pad number. Only for one pad."),
        ArgDef::new("type", ArgKind::Text, EMPTY).values(&["through_hole", "smd", "connector", "npth", "aperture"]),
        ArgDef::new("net", ArgKind::Text, "A net name, or empty for no net."),
        ArgDef::new("x", ArgKind::Integer, "The X position on the board in nanometres. Only for one pad."),
        ArgDef::new("y", ArgKind::Integer, "The Y position on the board in nanometres. Only for one pad."),
        ArgDef::new("orientation", ArgKind::Number, "The orientation on the board in degrees."),
        ArgDef::new("padstack_mode", ArgKind::Text, EMPTY).values(&["normal", "front_inner_back", "custom"]),
        ArgDef::new("backdrill", ArgKind::Text, EMPTY).values(&["none", "bottom", "top", "both"]),
        ArgDef::new("top_backdrill_size", ArgKind::Integer, "The top backdrill size in nanometres."),
        ArgDef::new("top_backdrill_layer", ArgKind::Text, "The copper layer that the top backdrill ends at."),
        ArgDef::new("bottom_backdrill_size", ArgKind::Integer, "The bottom backdrill size in nanometres."),
        ArgDef::new("bottom_backdrill_layer", ArgKind::Text, "The copper layer that the bottom backdrill ends at."),
        ArgDef::new("top_post_machining", ArgKind::Text, EMPTY).values(&["none", "countersink", "counterbore"]),
        ArgDef::new("top_post_machining_size", ArgKind::Integer, "The size of the top post-machining in nanometres."),
        ArgDef::new("top_post_machining_depth", ArgKind::Integer, "The depth of a top counterbore in nanometres."),
        ArgDef::new("top_post_machining_angle", ArgKind::Number, "The angle of a top countersink in degrees."),
        ArgDef::new("bottom_post_machining", ArgKind::Text, EMPTY).values(&["none", "countersink", "counterbore"]),
        ArgDef::new("bottom_post_machining_size", ArgKind::Integer, "The size of the bottom post-machining in nanometres."),
        ArgDef::new("bottom_post_machining_depth", ArgKind::Integer, "The depth of a bottom counterbore in nanometres."),
        ArgDef::new("bottom_post_machining_angle", ArgKind::Number, "The angle of a bottom countersink in degrees."),
        ArgDef::new("primitives", ArgKind::Json, "The custom shape primitives of the edit layer, for a custom pad: a list of objects with a type (segment, rectangle, circle, arc or polygon), the points in nanometres from the pad position (start, end, center, mid, points), a width and filled."),
        ArgDef::new("layers", ArgKind::Json, "The shape values of other copper layers than the edit layer: an object from a layer name to an object of the shape, size, trapezoid, corner, chamfer and offset arguments."),
        ArgDef::new("edit_layer", ArgKind::Text, "The copper layer that the shape, size, trapezoid, corner, chamfer and offset values apply to. Default F.Cu. Front, inner and back mode: F.Cu, B.Cu or an inner layer (the inner layers). Normal mode: always the whole pad."),
        ArgDef::new("shape", ArgKind::Text, EMPTY).values(&["circle", "oval", "rectangle", "trapezoid", "roundrect", "chamfered", "chamfered_rounded", "custom_circle", "custom_rectangle"]),
        ArgDef::new("size_x", ArgKind::Integer, "The pad width in nanometres. A circle takes only this size."),
        ArgDef::new("size_y", ArgKind::Integer, "The pad height in nanometres."),
        ArgDef::new("trapezoid_delta", ArgKind::Integer, "The trapezoid delta in nanometres."),
        ArgDef::new("trapezoid_axis", ArgKind::Text, EMPTY).values(&["horizontal", "vertical"]),
        ArgDef::new("corner_ratio", ArgKind::Number, "The corner radius of a rounded rectangle, from 0 to 50 percent of the shorter side."),
        ArgDef::new("chamfer_ratio", ArgKind::Number, "The chamfer size, from 0 to 50 percent of the shorter side."),
        ArgDef::new("chamfer_top_left", ArgKind::Bool, EMPTY),
        ArgDef::new("chamfer_top_right", ArgKind::Bool, EMPTY),
        ArgDef::new("chamfer_bottom_left", ArgKind::Bool, EMPTY),
        ArgDef::new("chamfer_bottom_right", ArgKind::Bool, EMPTY),
        ArgDef::new("offset_x", ArgKind::Integer, "The X offset of the pad shape from the hole in nanometres."),
        ArgDef::new("offset_y", ArgKind::Integer, "The Y offset of the pad shape from the hole in nanometres."),
        ArgDef::new("hole_shape", ArgKind::Text, EMPTY).values(&["round", "oblong"]),
        ArgDef::new("hole_x", ArgKind::Integer, "The hole width in nanometres. A round hole takes only this size."),
        ArgDef::new("hole_y", ArgKind::Integer, "The hole height of an oblong hole in nanometres."),
        ArgDef::new("pad_to_die_length", ArgKind::Integer, "The pad to die length in nanometres."),
        ArgDef::new("pad_to_die_delay", ArgKind::Integer, "The pad to die delay in picoseconds."),
        ArgDef::new("copper_layers", ArgKind::Text, "The copper layers of the pad. Through hole: all, front_back_connected, connected_only, none. Not plated: front_back, front, back, none. SMD and connector: front, back.")
            .values(&["all", "front_back_connected", "connected_only", "front_back", "front", "back", "none"]),
        ArgDef::new("technical_layers", ArgKind::Texts, "The technical layers of the pad: F.Adhes, B.Adhes, F.Paste, B.Paste, F.SilkS, B.SilkS, F.Mask, B.Mask, Eco1.User, Eco2.User and Dwgs.User."),
        ArgDef::new("fabrication_property", ArgKind::Text, EMPTY).values(&["none", "bga", "fiducial_local", "fiducial_global", "testpoint", "heatsink", "mechanical", "castellated", "pressfit"]),
        ArgDef::new("clearance", ArgKind::Json, "The clearance override in nanometres, or null."),
        ArgDef::new("solder_mask_margin", ArgKind::Json, "The solder mask expansion override in nanometres, or null."),
        ArgDef::new("solder_paste_margin", ArgKind::Json, "The solder paste clearance override in nanometres, or null."),
        ArgDef::new("solder_paste_margin_ratio", ArgKind::Json, "The solder paste relative clearance override in percent, or null."),
        ArgDef::new("zone_connection", ArgKind::Text, EMPTY).values(ZONE_OVERRIDES),
        ArgDef::new("thermal_gap", ArgKind::Json, "The thermal relief gap override in nanometres, or null."),
        ArgDef::new("spoke_width", ArgKind::Json, "The thermal spoke width override in nanometres, or null."),
        ArgDef::new("spoke_angle", ArgKind::Number, "The thermal spoke angle in degrees."),
        ArgDef::new("zone_custom_shape", ArgKind::Text, EMPTY).values(&["outline", "convex_hull"]),
        ArgDef::new("teardrops", ArgKind::Bool, "Teardrops on the tracks of the pad."),
        ArgDef::new("teardrop_prefer_zone_connection", ArgKind::Bool, EMPTY),
        ArgDef::new("teardrop_allow_two_tracks", ArgKind::Bool, EMPTY),
        ArgDef::new("teardrop_width_to_size_filter_percent", ArgKind::Number, "The track width limit in percent."),
        ArgDef::new("teardrop_length_percent", ArgKind::Number, "The best teardrop length in percent."),
        ArgDef::new("teardrop_max_length", ArgKind::Integer, "The maximum teardrop length in nanometres."),
        ArgDef::new("teardrop_width_percent", ArgKind::Number, "The best teardrop width in percent."),
        ArgDef::new("teardrop_max_width", ArgKind::Integer, "The maximum teardrop width in nanometres."),
        ArgDef::new("teardrop_curved_edges", ArgKind::Bool, EMPTY),
    ];

pub(super) const SET_PAD_PROPERTIES: CommandDef = CommandDef {
    name: "board.set_pad_properties",
    effects: &[],
    title: "Set pad properties",
    description: "Sets the properties of one pad of the board, or the shared values of several pads, in one step, as KiCad's Pad \
                  Properties dialog does for a pad with the normal padstack: the pad type and number, the net, the position and \
                  orientation, the shape with its size, trapezoid delta, corner ratios, chamfered corners and offset, the hole, \
                  the pad to die length and delay, the copper and technical layers, the fabrication property, the clearance, \
                  solder mask and solder paste overrides (null clears an override), the connection to zones with its thermal \
                  values, and the teardrop values. An argument that is absent leaves the value as it is. The checks are those \
                  of the dialog. Not ported: Bezier primitives and the transform tools of the primitive list.",
    args: ARGS,
    kicad_actions: &["pcbnew.InteractiveEdit.properties"],
    run: set_pad_properties,
};

fn length(args: &Args, name: &str) -> Result<Option<i32>, CommandError> {
    args.opt_int(name).map(|value| i32::try_from(value).map_err(|_| bad(name, "the length is too large"))).transpose()
}

fn nullable(args: &Args, name: &str) -> Result<Option<Option<i32>>, CommandError> {
    match args.opt_json(name) {
        None => Ok(None),
        Some(Json::Null) => Ok(Some(None)),
        Some(value) => value.as_i64().and_then(|value| i32::try_from(value).ok()).map(|value| Some(Some(value))).ok_or_else(|| bad(name, "expected null or an integer")),
    }
}

pub(super) fn fraction(percent: f64) -> f64 {
    (percent * 1e4).round() / 1e6
}

fn percent(args: &Args, name: &str) -> Option<f64> {
    args.opt_number(name).map(fraction)
}

struct Edit<'a> {
    args: &'a Args,
    nets: &'a [String],
}

impl Edit<'_> {
    fn net_code(&self, name: &str) -> Result<i32, CommandError> {
        if name.is_empty() {
            return Ok(0);
        }
        self.nets.iter().position(|net| net == name).map(|code| code as i32).or_else(|| shown_net(self.nets, name)).ok_or_else(|| bad("net", "the board has no net of that name"))
    }

    fn copper_mask(&self, attribute: PadAttrib, aperture: bool, choice: Option<&str>, current: Lset) -> Result<Lset, CommandError> {
        let all = Lset::all_cu();
        let single = |layer| Lset::of(&[layer]);
        let current_copper = current.and(all);
        let Some(choice) = choice else {
            return Ok(if aperture { Lset::EMPTY } else { current_copper });
        };
        let refused = || bad("copper_layers", "this choice does not fit the pad type");
        Ok(match (attribute, aperture, choice) {
            (_, true, "none") => Lset::EMPTY,
            (PadAttrib::Pth, false, "all" | "front_back_connected" | "connected_only") => all,
            (PadAttrib::Pth, false, "none") => Lset::EMPTY,
            (PadAttrib::Npth, false, "front_back") => Lset::of(&[F_CU, B_CU]),
            (PadAttrib::Npth, false, "front") => single(F_CU),
            (PadAttrib::Npth, false, "back") => single(B_CU),
            (PadAttrib::Npth, false, "none") => Lset::EMPTY,
            (PadAttrib::Smd | PadAttrib::Conn, false, "front") => single(F_CU),
            (PadAttrib::Smd | PadAttrib::Conn, false, "back") => single(B_CU),
            _ => return Err(refused()),
        })
    }

    fn apply(&self, pad: &mut Pad) -> Result<(), CommandError> {
        let args = self.args;
        let was_aperture = pad.is_aperture_pad() && pad.attribute == PadAttrib::Smd;
        let (attribute, aperture) = match args.opt_text("type") {
            None => (pad.attribute, was_aperture),
            Some("through_hole") => (PadAttrib::Pth, false),
            Some("smd") => (PadAttrib::Smd, false),
            Some("connector") => (PadAttrib::Conn, false),
            Some("npth") => (PadAttrib::Npth, false),
            _ => (PadAttrib::Smd, true),
        };
        pad.set_attribute(attribute);
        let (layer, created) = self.padstack(pad)?;
        let mut others = Vec::new();
        if let Some(Json::Object(layers)) = args.opt_json("layers") {
            for (name, values) in layers {
                let other = PcbLayerId::name_to_layer(name).filter(|other| other.is_copper()).ok_or_else(|| bad("layers", "expected copper layer names"))?;
                if other != layer {
                    let mut values = values.clone();
                    values["selection"] = Json::Array(args.ids("selection").iter().map(|id| Json::String(id.to_string())).collect());
                    self.shape(pad, other, &Args::parse(ARGS, &values)?)?;
                    others.push(other);
                }
            }
        }
        if let Some(angle) = args.opt_number("orientation") {
            pad.set_orientation(EdaAngle(angle));
        }
        let mut hole = pad.padstack.drill.size;
        if let Some(choice) = args.opt_text("hole_shape") {
            pad.padstack.drill.shape = if choice == "round" { DrillShape::Circle } else { DrillShape::Oblong };
        }
        set_given(&mut hole.x, length(args, "hole_x")?);
        set_given(&mut hole.y, length(args, "hole_y")?);
        if pad.padstack.drill.shape == DrillShape::Circle {
            hole.y = hole.x;
        }
        pad.padstack.drill.size = hole;
        let size = self.shape(pad, layer, args)?;
        set_given(&mut pad.pad_to_die_length, length(args, "pad_to_die_length")?);
        set_given(&mut pad.pad_to_die_delay, length(args, "pad_to_die_delay")?);
        if let Some(kind) = args.opt_text("fabrication_property") {
            pad.property = match kind {
                "bga" => PadProp::Bga,
                "fiducial_local" => PadProp::FiducialLocal,
                "fiducial_global" => PadProp::FiducialGlbl,
                "testpoint" => PadProp::Testpoint,
                "heatsink" => PadProp::Heatsink,
                "mechanical" => PadProp::Mechanical,
                "castellated" => PadProp::Castellated,
                "pressfit" => PadProp::Pressfit,
                _ => PadProp::None,
            };
        }
        let mut mask = self.copper_mask(attribute, aperture, args.opt_text("copper_layers"), pad.padstack.layer_set)?;
        let technical = match args.opt_texts("technical_layers") {
            Some(names) => {
                let mut layers = Lset::EMPTY;
                for name in names {
                    let layer = TECHNICAL.iter().chain(&[DWGS_USER]).copied().find(|layer| layer_name(layer.0) == *name).ok_or_else(|| bad("technical_layers", "expected technical layers of a pad"))?;
                    layers.set(layer);
                }
                layers
            }
            None => pad.padstack.layer_set.without(Lset::all_cu()),
        };
        mask = mask.or(technical);
        pad.padstack.layer_set = mask;
        pad.padstack.unconnected_layer_mode = UnconnectedLayerMode::KeepAll;
        if attribute == PadAttrib::Pth {
            match args.opt_text("copper_layers") {
                Some("front_back_connected") => pad.padstack.unconnected_layer_mode = UnconnectedLayerMode::RemoveExceptStartAndEnd,
                Some("connected_only") => pad.padstack.unconnected_layer_mode = UnconnectedLayerMode::RemoveAll,
                _ => {}
            }
        }
        match attribute {
            PadAttrib::Smd | PadAttrib::Conn => pad.padstack.drill.size = V2::default(),
            PadAttrib::Npth => {
                pad.number.clear();
                pad.net = 0;
            }
            PadAttrib::Pth => {}
        }
        if attribute != PadAttrib::Npth {
            if let Some(number) = args.opt_text("number") {
                pad.number = number.to_string();
            }
            if let Some(name) = args.opt_text("net") {
                pad.net = self.net_code(name)?;
            }
        }
        if !mask.and(Lset::all_cu()).any() {
            pad.net = 0;
        }
        {
            let props = pad.padstack.copper_layer_mut(F_CU);
            set_given(&mut props.clearance, nullable(args, "clearance")?);
            set_given(&mut props.thermal_gap, nullable(args, "thermal_gap")?);
            set_given(&mut props.thermal_spoke_width, nullable(args, "spoke_width")?);
            if let Some(angle) = args.opt_number("spoke_angle") {
                props.thermal_spoke_angle = Some(EdaAngle(angle));
            }
            if let Some(connection) = args.opt_text("zone_connection") {
                props.zone_connection = Some(zone_connection(connection) as i32);
            }
        }
        if let Some(value) = nullable(args, "solder_mask_margin")? {
            pad.padstack.solder_mask_margin = value;
            pad.padstack.back_solder_mask_margin = value;
        }
        if let Some(value) = nullable(args, "solder_paste_margin")? {
            pad.padstack.solder_paste_margin = value;
            pad.padstack.back_solder_paste_margin = value;
        }
        let ratio = match args.opt_json("solder_paste_margin_ratio") {
            None => None,
            Some(Json::Null) => Some(None),
            Some(value) => Some(Some(fraction(value.as_f64().ok_or_else(|| bad("solder_paste_margin_ratio", "expected null or a number"))?))),
        };
        if let Some(ratio) = ratio {
            pad.padstack.solder_paste_margin_ratio = ratio;
            pad.padstack.back_solder_paste_margin_ratio = ratio;
        }
        if let Some(mode) = args.opt_text("zone_custom_shape") {
            pad.padstack.custom_shape_in_zone_convexhull = mode == "convex_hull";
        }
        self.drill_machining(pad)?;
        self.teardrop(pad)?;
        for (new_layer, from) in created {
            if new_layer != layer && new_layer != from && !others.contains(&new_layer) {
                let props = pad.padstack.copper_layer(from).clone();
                *pad.padstack.copper_layer_mut(new_layer) = props;
            }
        }
        Edit::check(pad, layer, size, attribute)
    }

    fn shape(&self, pad: &mut Pad, layer: PcbLayerId, args: &Args) -> Result<V2, CommandError> {
        let current = pad.padstack.copper_layer(layer).clone();
        *pad.padstack.copper_layer_mut(layer) = current;
        let shape_choice = args.opt_text("shape");
        {
            let props = &mut pad.padstack.copper_layer_mut(layer).shape;
            if let Some(choice) = shape_choice {
                props.shape = match choice {
                    "circle" => PadShape::Circle,
                    "oval" => PadShape::Oval,
                    "rectangle" => PadShape::Rectangle,
                    "trapezoid" => PadShape::Trapezoid,
                    "roundrect" => PadShape::RoundRect,
                    "chamfered" | "chamfered_rounded" => PadShape::ChamferedRect,
                    _ => PadShape::Custom,
                };
                props.anchor_shape = if choice == "custom_rectangle" { PadShape::Rectangle } else { PadShape::Circle };
            }
        }
        let shape = pad.padstack.copper_layer(layer).shape.shape;
        match args.opt_json("primitives") {
            Some(Json::Array(list)) if shape == PadShape::Custom => pad.padstack.copper_layer_mut(layer).custom_shapes = pcb_pad_primitives::build(list)?,
            Some(Json::Array(_)) | None => {}
            Some(_) => return Err(bad("primitives", "expected a list of primitives")),
        }
        if shape != PadShape::Custom {
            pad.padstack.copper_layer_mut(layer).custom_shapes.clear();
        }
        let mut size = pad.size(layer);
        set_given(&mut size.x, length(args, "size_x")?);
        set_given(&mut size.y, length(args, "size_y")?);
        let circular = shape == PadShape::Circle || (shape == PadShape::Custom && pad.padstack.copper_layer(layer).shape.anchor_shape == PadShape::Circle);
        if circular {
            size.y = size.x;
        }
        let mut delta = pad.padstack.copper_layer(layer).shape.trapezoid_delta_size;
        if shape == PadShape::Trapezoid {
            let axis_horizontal = args.opt_text("trapezoid_axis").map_or(delta.y == 0, |axis| axis == "horizontal");
            let amount = length(args, "trapezoid_delta")?.unwrap_or(if delta.x != 0 { delta.x } else { delta.y });
            delta = if axis_horizontal { V2 { x: amount, y: 0 } } else { V2 { x: 0, y: amount } };
            if (delta.x < 0 && delta.x < -size.y) || (delta.x > 0 && delta.x > size.y) || (delta.y < 0 && delta.y < -size.x) || (delta.y > 0 && delta.y > size.x) {
                return Err(bad("trapezoid_delta", "the delta is larger than the pad"));
            }
        } else {
            delta = V2::default();
        }
        let mut offset = pad.padstack.copper_layer(layer).shape.offset;
        set_given(&mut offset.x, length(args, "offset_x")?);
        set_given(&mut offset.y, length(args, "offset_y")?);
        let corner = percent(args, "corner_ratio");
        let chamfer = percent(args, "chamfer_ratio");
        for (name, value) in [("corner_ratio", corner), ("chamfer_ratio", chamfer)] {
            if value.is_some_and(|ratio| !(0.0..=0.5).contains(&ratio)) {
                return Err(bad(name, "the ratio is from 0 to 50 percent"));
            }
        }
        let corners: [(&str, i32); 4] = [("chamfer_top_left", 1), ("chamfer_top_right", 2), ("chamfer_bottom_left", 4), ("chamfer_bottom_right", 8)];
        {
            let props = &mut pad.padstack.copper_layer_mut(layer).shape;
            props.size = size;
            props.trapezoid_delta_size = delta;
            props.offset = offset;
            if shape == PadShape::RoundRect {
                set_given(&mut props.round_rect_radius_ratio, corner);
            } else if shape == PadShape::ChamferedRect {
                set_given(&mut props.chamfered_rect_ratio, chamfer);
                props.round_rect_radius_ratio = match (shape_choice, corner) {
                    (Some("chamfered"), _) => 0.0,
                    (_, Some(ratio)) => ratio,
                    _ => props.round_rect_radius_ratio,
                };
                let mut positions = props.chamfered_rect_positions;
                for (name, bit) in corners {
                    match args.opt_bool(name) {
                        Some(true) => positions |= bit,
                        Some(false) => positions &= !bit,
                        None => {}
                    }
                }
                props.chamfered_rect_positions = positions;
            } else {
                props.chamfered_rect_positions = 0;
            }
        }
        Ok(size)
    }

    fn drill_machining(&self, pad: &mut Pad) -> Result<(), CommandError> {
        let args = self.args;
        if let Some(choice) = args.opt_text("backdrill") {
            let (want_top, want_bottom) = match choice {
                "top" => (true, false),
                "bottom" => (false, true),
                "both" => (true, true),
                _ => (false, false),
            };
            for (side, top, wanted) in [("top", true, want_top), ("bottom", false, want_bottom)] {
                if !wanted {
                    pad.padstack.set_backdrill_size(top, None);
                    continue;
                }
                let size = length(args, &format!("{side}_backdrill_size"))?.or_else(|| pad.padstack.backdrill_size(top)).unwrap_or(0);
                pad.padstack.set_backdrill_size(top, Some(size));
                if let Some(name) = args.opt_text(&format!("{side}_backdrill_layer")) {
                    let layer = PcbLayerId::name_to_layer(name).filter(|layer| layer.is_copper()).ok_or_else(|| bad(&format!("{side}_backdrill_layer"), "expected a copper layer"))?;
                    pad.padstack.set_backdrill_end_layer(top, layer);
                }
            }
        }
        for (side, front) in [("top", true), ("bottom", false)] {
            let Some(choice) = args.opt_text(&format!("{side}_post_machining")) else { continue };
            let old = if front { pad.padstack.front_post_machining } else { pad.padstack.back_post_machining };
            let mode = match choice {
                "countersink" => Some(PostMachiningMode::Countersink),
                "counterbore" => Some(PostMachiningMode::Counterbore),
                _ => None,
            };
            let mut machining = PostMachining { mode, size: length(args, &format!("{side}_post_machining_size"))?.unwrap_or(old.size), depth: 0, angle: 0 };
            if mode == Some(PostMachiningMode::Countersink) {
                machining.angle = args.opt_number(&format!("{side}_post_machining_angle")).map_or(old.angle, |degrees| (degrees * 10.0).round() as i32);
            } else {
                machining.depth = length(args, &format!("{side}_post_machining_depth"))?.unwrap_or(old.depth);
            }
            if front {
                pad.padstack.front_post_machining = machining;
            } else {
                pad.padstack.back_post_machining = machining;
            }
        }
        Ok(())
    }

    fn padstack(&self, pad: &mut Pad) -> Result<(PcbLayerId, Vec<(PcbLayerId, PcbLayerId)>), CommandError> {
        let args = self.args;
        let mode = match args.opt_text("padstack_mode") {
            None => pad.padstack.mode,
            Some("normal") => PadstackMode::Normal,
            Some("front_inner_back") => PadstackMode::FrontInnerBack,
            Some("custom") => PadstackMode::Custom,
            Some(_) => return Err(bad("padstack_mode", "expected normal, front_inner_back or custom")),
        };
        let layer = match args.opt_text("edit_layer") {
            None => F_CU,
            Some(name) => PcbLayerId::name_to_layer(name).filter(|layer| layer.is_copper()).ok_or_else(|| bad("edit_layer", "expected a copper layer"))?,
        };
        let explicit: Vec<PcbLayerId> = pad.padstack.copper_props.keys().copied().collect();
        pad.padstack.mode = mode;
        let created = pad
            .padstack
            .unique_layers()
            .into_iter()
            .filter(|unique| !explicit.contains(unique))
            .map(|unique| (unique, F_CU))
            .collect();
        Ok((layer, created))
    }

    fn teardrop(&self, pad: &mut Pad) -> Result<(), CommandError> {
        let args = self.args;
        let params = &mut pad.teardrop;
        set_given(&mut params.enabled, args.opt_bool("teardrops"));
        if let Some(prefer) = args.opt_bool("teardrop_prefer_zone_connection") {
            params.on_pads_in_zones = !prefer;
        }
        set_given(&mut params.allow_two_tracks, args.opt_bool("teardrop_allow_two_tracks"));
        set_given(&mut params.filter_ratio, percent(args, "teardrop_width_to_size_filter_percent"));
        set_given(&mut params.best_length_ratio, percent(args, "teardrop_length_percent"));
        set_given(&mut params.max_len, length(args, "teardrop_max_length")?);
        set_given(&mut params.best_width_ratio, percent(args, "teardrop_width_percent"));
        set_given(&mut params.max_width, length(args, "teardrop_max_width")?);
        set_given(&mut params.curved_edges, args.opt_bool("teardrop_curved_edges"));
        Ok(())
    }

    fn check(pad: &Pad, layer: PcbLayerId, size: V2, attribute: PadAttrib) -> Result<(), CommandError> {
        let props = &pad.padstack.copper_layer(layer).shape;
        if props.shape != PadShape::Custom && (size.x <= 0 || (size.y <= 0 && props.shape != PadShape::Circle)) {
            return Err(bad("size_x", "the pad must have a positive size"));
        }
        let drill = pad.padstack.drill.size;
        if attribute == PadAttrib::Pth && (drill.x <= 0 || drill.y <= 0) {
            return Err(bad("hole_x", "a through hole pad has a hole"));
        }
        if drill.x > 0 && (drill.x <= 4 || drill.y <= 4) {
            return Err(bad("hole_x", "the hole must be larger than 4 nm"));
        }
        Ok(())
    }
}

pub(super) fn edit_pad(args: &Args, nets: &[String], pad: &mut Pad) -> Result<(), CommandError> {
    let before = pad.pos;
    Edit { args, nets }.apply(pad)?;
    pad.pos = V2 { x: length(args, "x")?.unwrap_or(before.x), y: length(args, "y")?.unwrap_or(before.y) };
    Ok(())
}

pub(super) fn one_pad_values(args: &Args, count: usize) -> Result<(), CommandError> {
    let identity = [("number", args.opt_text("number").is_some()), ("x", args.opt_int("x").is_some()), ("y", args.opt_int("y").is_some())];
    match identity.iter().find(|(_, given)| *given && count > 1) {
        Some((name, _)) => Err(bad(name, "the value is set on one pad at a time")),
        None => Ok(()),
    }
}

fn set_pad_properties(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let wanted: Vec<Kiid> = args.opt_ids("selection").unwrap_or_default().to_vec();
    let mut found: Vec<(Kiid, usize, Pad)> = Vec::new();
    for footprint in &board.footprints {
        for (index, pad) in footprint.pads.iter().enumerate() {
            if wanted.contains(&pad.uuid) {
                let mut shown = pad.clone();
                reverse_pad_of_back_footprint(board, footprint, &mut shown);
                found.push((footprint.uuid, index, shown));
            }
        }
    }
    if found.is_empty() {
        return Err(bad("selection", "no pad is selected"));
    }
    one_pad_values(args, found.len())?;
    let mut nets = board.nets.clone();
    if let Some(name) = args.opt_text("net").filter(|name| !name.is_empty() && super::pcb_net_query::named_net(board, name).is_none()) {
        nets.push(name.to_string());
    }
    let mut changed = Vec::new();
    for (footprint, index, mut pad) in found {
        let original = pad.clone();
        edit_pad(args, &nets, &mut pad)?;
        if pad != original {
            if let Some(holder) = board.footprints.iter().find(|candidate| candidate.uuid == footprint) {
                reverse_pad_of_back_footprint(board, holder, &mut pad);
            }
            changed.push((footprint, index, pad));
        }
    }
    if nets.len() > board.nets.len() {
        commit.set_nets(nets);
    }
    for (footprint, index, pad) in changed {
        modify_footprint(commit, footprint, |footprint| {
            footprint.pads[index] = pad;
        })?;
    }
    Ok(())
}
