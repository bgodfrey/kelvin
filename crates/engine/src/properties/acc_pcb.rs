// Port of KiCad 10.0.8 pcbnew/pad.cpp, zone.cpp, pcb_target.cpp, pcb_point.cpp, pcb_barcode.cpp: the getters and setters of PAD, ZONE, PCB_TARGET, PCB_POINT and PCB_BARCODE.

use crate::pcb::barcode::{Barcode, BarcodeEcc, BarcodeKind};
use crate::pcb::layer::F_CU;
use crate::pcb::dimension::{ArrowDirection, Dimension, DimensionKind};
use crate::pcb::pad::{Pad, PadAttrib, PadProp};
use crate::pcb::padstack::{DrillShape, PadShape, UnconnectedLayerMode};
use crate::pcb::units::ki_round;
use crate::pcb::trigo::EdaAngle;
use crate::pcb::zone::{IslandRemovalMode, PlacementSource, Zone, ZoneConnection, ZoneFillMode};

use super::access::*;
use super::acc_padstack;
use super::core::Accessor;
use super::item::{ItemMut, ItemRef};
use super::value::Value;

pub fn accessor(class: &str, name: &str) -> Option<Accessor> {
    match class {
        "PAD" => pad(name),
        "ZONE" => zone(name),
        "PCB_TARGET" => target(name),
        "PCB_POINT" => point(name),
        "PCB_BARCODE" => barcode(name),
        "PCB_DIMENSION_BASE" => dimension_base(name),
        "PCB_DIM_ALIGNED" => dimension_extra(name),
        "PCB_DIM_LEADER" => dimension_extra(name),
        "PCB_DIM_RADIAL" => dimension_extra(name),
        _ => None,
    }
}

fn pad_of<'a>(item: &'a ItemRef) -> &'a Pad {
    match item {
        ItemRef::Pad(p) => p,
        _ => wrong_item(),
    }
}

fn pad_mut<'a>(item: &'a mut ItemMut) -> &'a mut Pad {
    match item {
        ItemMut::Pad(p) => p,
        _ => wrong_item(),
    }
}

fn pad_shape_value(shape: PadShape) -> i32 {
    shape as i32
}

fn pad_shape_from(value: i32) -> PadShape {
    [
        PadShape::Circle,
        PadShape::Rectangle,
        PadShape::Oval,
        PadShape::Trapezoid,
        PadShape::RoundRect,
        PadShape::ChamferedRect,
        PadShape::Custom,
    ][value as usize]
}

pub(crate) fn attrib_value(attribute: PadAttrib) -> i32 {
    match attribute {
        PadAttrib::Pth => 0,
        PadAttrib::Smd => 1,
        PadAttrib::Conn => 2,
        PadAttrib::Npth => 3,
    }
}

fn attrib_from(value: i32) -> PadAttrib {
    [PadAttrib::Pth, PadAttrib::Smd, PadAttrib::Conn, PadAttrib::Npth][value as usize]
}

fn prop_from(value: i32) -> PadProp {
    [
        PadProp::None,
        PadProp::Bga,
        PadProp::FiducialGlbl,
        PadProp::FiducialLocal,
        PadProp::Testpoint,
        PadProp::Heatsink,
        PadProp::Castellated,
        PadProp::Mechanical,
        PadProp::Pressfit,
    ][value as usize]
}

fn drill_shape_value(shape: DrillShape) -> i32 {
    shape as i32
}

fn drill_shape_from(value: i32) -> DrillShape {
    [DrillShape::Undefined, DrillShape::Circle, DrillShape::Oblong][value as usize]
}

pub(crate) fn unconnected_mode_value(mode: UnconnectedLayerMode) -> i32 {
    match mode {
        UnconnectedLayerMode::KeepAll => 0,
        UnconnectedLayerMode::StartEndOnly => 1,
        UnconnectedLayerMode::RemoveAll => 2,
        UnconnectedLayerMode::RemoveExceptStartAndEnd => 3,
    }
}

fn unconnected_mode_from(value: i32) -> UnconnectedLayerMode {
    match value {
        1 => UnconnectedLayerMode::StartEndOnly,
        2 => UnconnectedLayerMode::RemoveAll,
        3 => UnconnectedLayerMode::RemoveExceptStartAndEnd,
        _ => UnconnectedLayerMode::KeepAll,
    }
}

fn set_front_shape(pad: &mut Pad, shape: PadShape) {
    let roundable = |pad: &Pad| matches!(pad.shape(F_CU), PadShape::RoundRect | PadShape::ChamferedRect);
    let was_roundable = roundable(pad);
    pad.padstack.copper_layer_mut(F_CU).shape.shape = shape;
    if !was_roundable && roundable(pad) {
        pad.padstack.copper_layer_mut(F_CU).shape.round_rect_radius_ratio = pad.default_ipc_rounding_ratio(F_CU);
    }
}

fn set_front_round_rect_radius_ratio(pad: &mut Pad, ratio: f64) {
    let clamped = if ratio < 0.0 { 0.0 } else if 0.5 < ratio { 0.5 } else { ratio };
    pad.padstack.copper_layer_mut(F_CU).shape.round_rect_radius_ratio = clamped;
}

fn pad(name: &str) -> Option<Accessor> {
    match name {
        "Orientation" => read_write(|_, i| Ok(Value::Double(pad_of(i).padstack.orientation.degrees())), |_, i, v| {
            pad_mut(i).set_orientation(EdaAngle(double(v)));
            Ok(())
        }),
        "Pad Type" => read_write(|_, i| Ok(Value::Enum(attrib_value(pad_of(i).attribute))), |_, i, v| {
            pad_mut(i).set_attribute(attrib_from(int(v)));
            Ok(())
        }),
        "Pad Shape" => read_write(|_, i| Ok(Value::Enum(pad_shape_value(pad_of(i).shape(F_CU)))), |_, i, v| {
            set_front_shape(pad_mut(i), pad_shape_from(int(v)));
            Ok(())
        }),
        "Pad Number" => read_write(|_, i| Ok(Value::Str(pad_of(i).number.clone())), |_, i, v| {
            pad_mut(i).number = string(v);
            Ok(())
        }),
        "Pin Name" => read_write(|_, i| Ok(Value::Str(pad_of(i).pin_function.clone())), |_, i, v| {
            pad_mut(i).pin_function = string(v);
            Ok(())
        }),
        "Pin Type" => read_write(|_, i| Ok(Value::Str(pad_of(i).pin_type.clone())), |_, i, v| {
            pad_mut(i).pin_type = string(v);
            Ok(())
        }),
        "Size X" => read_write(|_, i| Ok(Value::Int(pad_of(i).size(F_CU).x)), |_, i, v| {
            pad_mut(i).set_size_x(int(v));
            Ok(())
        }),
        "Size Y" => read_write(|_, i| Ok(Value::Int(pad_of(i).size(F_CU).y)), |_, i, v| {
            pad_mut(i).set_size_y(int(v));
            Ok(())
        }),
        "Corner Radius Ratio" => read_write(
            |_, i| Ok(Value::Double(pad_of(i).padstack.copper_layer(F_CU).shape.round_rect_radius_ratio)),
            |_, i, v| {
                set_front_round_rect_radius_ratio(pad_mut(i), double(v));
                Ok(())
            },
        ),
        "Corner Radius Size" => read_write(
            |_, i| {
                let pad = pad_of(i);
                let size = pad.size(F_CU);
                let ratio = pad.padstack.copper_layer(F_CU).shape.round_rect_radius_ratio;
                Ok(Value::Int(ki_round(ratio * f64::from(size.x.min(size.y)))))
            },
            |_, i, v| {
                let pad = pad_mut(i);
                let size = pad.size(F_CU);
                let ratio = f64::from(int(v)) / f64::from(size.x.min(size.y));
                set_front_round_rect_radius_ratio(pad, ratio);
                Ok(())
            },
        ),
        "Hole Shape" => read_write(|_, i| Ok(Value::Enum(drill_shape_value(pad_of(i).padstack.drill.shape))), |_, i, v| {
            pad_mut(i).padstack.drill.shape = drill_shape_from(int(v));
            Ok(())
        }),
        "Hole Size X" => read_write(|_, i| Ok(Value::Int(pad_of(i).padstack.drill.size.x)), |_, i, v| {
            pad_mut(i).padstack.drill.size.x = int(v);
            Ok(())
        }),
        "Hole Size Y" => read_write(|_, i| Ok(Value::Int(pad_of(i).padstack.drill.size.y)), |_, i, v| {
            pad_mut(i).padstack.drill.size.y = int(v);
            Ok(())
        }),
        "Fabrication Property" => read_write(|_, i| Ok(Value::Enum(pad_of(i).property as i32)), |_, i, v| {
            pad_mut(i).property = prop_from(int(v));
            Ok(())
        }),
        "Pad To Die Length" => read_write(|_, i| Ok(Value::Int(pad_of(i).pad_to_die_length)), |_, i, v| {
            pad_mut(i).pad_to_die_length = int(v);
            Ok(())
        }),
        "Pad To Die Delay" => read_write(|_, i| Ok(Value::Int(pad_of(i).pad_to_die_delay)), |_, i, v| {
            pad_mut(i).pad_to_die_delay = int(v);
            Ok(())
        }),
        "Clearance Override" => read_write(|_, i| Ok(Value::OptInt(pad_of(i).padstack.copper_layer(F_CU).clearance)), |_, i, v| {
            pad_mut(i).padstack.copper_layer_mut(F_CU).clearance = opt_int(v);
            Ok(())
        }),
        "Soldermask Margin Override" => read_write(|_, i| Ok(Value::OptInt(pad_of(i).padstack.solder_mask_margin)), |_, i, v| {
            pad_mut(i).padstack.solder_mask_margin = opt_int(v);
            Ok(())
        }),
        "Solderpaste Margin Override" => read_write(|_, i| Ok(Value::OptInt(pad_of(i).padstack.solder_paste_margin)), |_, i, v| {
            pad_mut(i).padstack.solder_paste_margin = opt_int(v);
            Ok(())
        }),
        "Solderpaste Margin Ratio Override" => read_write(|_, i| Ok(Value::OptDouble(pad_of(i).padstack.solder_paste_margin_ratio)), |_, i, v| {
            pad_mut(i).padstack.solder_paste_margin_ratio = opt_double(v);
            Ok(())
        }),
        "Zone Connection Style" => read_write(
            |_, i| Ok(Value::Enum(pad_of(i).padstack.copper_layer(F_CU).zone_connection.unwrap_or(-1))),
            |_, i, v| {
                pad_mut(i).padstack.copper_layer_mut(F_CU).zone_connection = Some(int(v));
                Ok(())
            },
        ),
        "Thermal Relief Spoke Width" => read_write(
            |_, i| Ok(Value::OptInt(pad_of(i).padstack.copper_layer(F_CU).thermal_spoke_width)),
            |_, i, v| {
                pad_mut(i).padstack.copper_layer_mut(F_CU).thermal_spoke_width = opt_int(v);
                Ok(())
            },
        ),
        "Copper Layers" => read_write(
            |_, i| Ok(Value::Enum(unconnected_mode_value(pad_of(i).padstack.unconnected_layer_mode))),
            |_, i, v| {
                pad_mut(i).padstack.unconnected_layer_mode = unconnected_mode_from(int(v));
                Ok(())
            },
        ),
        "Thermal Relief Spoke Angle" => read_write(
            |_, i| Ok(Value::Double(pad_of(i).padstack.thermal_spoke_angle(F_CU).degrees())),
            |_, i, v| {
                pad_mut(i).padstack.set_thermal_spoke_angle(EdaAngle(double(v)), F_CU);
                Ok(())
            },
        ),
        "Thermal Relief Gap" => read_write(
            |_, i| Ok(Value::OptInt(pad_of(i).padstack.copper_layer(F_CU).thermal_gap)),
            |_, i, v| {
                pad_mut(i).padstack.copper_layer_mut(F_CU).thermal_gap = opt_int(v);
                Ok(())
            },
        ),
        name => acc_padstack::backdrill(name).or_else(|| acc_padstack::pad_post_machining(name)),
    }
}

fn zone_of<'a>(item: &'a ItemRef) -> &'a Zone {
    match item {
        ItemRef::Zone(z) => z,
        _ => wrong_item(),
    }
}

fn zone_mut<'a>(item: &'a mut ItemMut) -> &'a mut Zone {
    match item {
        ItemMut::Zone(z) => z,
        _ => wrong_item(),
    }
}

fn connection_from(value: i32) -> ZoneConnection {
    [ZoneConnection::Inherited, ZoneConnection::None, ZoneConnection::Thermal, ZoneConnection::Full, ZoneConnection::ThtThermal][(value + 1) as usize]
}

fn zone(name: &str) -> Option<Accessor> {
    match name {
        "Position X" | "Position Y" | "Layer" => super::acc_board::board_item(name).map(|a| if name == "Layer" { a } else { Accessor { set: None, incomplete: "", ..a } }),
        "Smoothing Effort" => read_write(|_, i| Ok(Value::Int(zone_of(i).hatch_smoothing_level)), |_, i, v| {
            zone_mut(i).hatch_smoothing_level = int(v);
            Ok(())
        }),
        "Smoothing Amount" => read_write(|_, i| Ok(Value::Double(zone_of(i).hatch_smoothing_value)), |_, i, v| {
            zone_mut(i).hatch_smoothing_value = double(v);
            Ok(())
        }),
        "Priority" => read_write(|_, i| Ok(Value::Uint(zone_of(i).priority)), |_, i, v| {
            zone_mut(i).priority = uint(v);
            Ok(())
        }),
        "Name" => read_write(|_, i| Ok(Value::Str(zone_of(i).name.clone())), |_, i, v| {
            zone_mut(i).name = string(v);
            Ok(())
        }),
        "Keep Out Tracks" => read_write(|_, i| Ok(Value::Bool(zone_of(i).do_not_allow_tracks)), |_, i, v| {
            zone_mut(i).do_not_allow_tracks = boolean(v);
            Ok(())
        }),
        "Keep Out Vias" => read_write(|_, i| Ok(Value::Bool(zone_of(i).do_not_allow_vias)), |_, i, v| {
            zone_mut(i).do_not_allow_vias = boolean(v);
            Ok(())
        }),
        "Keep Out Pads" => read_write(|_, i| Ok(Value::Bool(zone_of(i).do_not_allow_pads)), |_, i, v| {
            zone_mut(i).do_not_allow_pads = boolean(v);
            Ok(())
        }),
        "Keep Out Zone Fills" => read_write(|_, i| Ok(Value::Bool(zone_of(i).do_not_allow_zone_fills)), |_, i, v| {
            zone_mut(i).do_not_allow_zone_fills = boolean(v);
            Ok(())
        }),
        "Keep Out Footprints" => read_write(|_, i| Ok(Value::Bool(zone_of(i).do_not_allow_footprints)), |_, i, v| {
            zone_mut(i).do_not_allow_footprints = boolean(v);
            Ok(())
        }),
        "Enable" => read_write(|_, i| Ok(Value::Bool(zone_of(i).placement_enabled)), |_, i, v| {
            zone_mut(i).placement_enabled = boolean(v);
            Ok(())
        }),
        "Source Type" => read_write(
            |_, i| Ok(Value::Enum(zone_of(i).placement_source_type as i32)),
            |_, i, v| {
                zone_mut(i).placement_source_type =
                    [PlacementSource::Sheetname, PlacementSource::ComponentClass, PlacementSource::GroupPlacement][int(v) as usize];
                Ok(())
            },
        ),
        "Source Name" => read_write(|_, i| Ok(Value::Str(zone_of(i).placement_source.clone())), |_, i, v| {
            zone_mut(i).placement_source = string(v);
            Ok(())
        }),
        "Fill Mode" => read_write(
            |_, i| Ok(Value::Enum(zone_of(i).fill_mode as i32)),
            |_, i, v| {
                let zone = zone_mut(i);
                match int(v) {
                    0 => zone.fill_mode = ZoneFillMode::Polygons,
                    1 => zone.fill_mode = ZoneFillMode::HatchPattern,
                    _ => zone.make_thieving(),
                }
                Ok(())
            },
        ),
        "Hatch Orientation" => read_write(|_, i| Ok(Value::Angle(zone_of(i).hatch_orientation)), |_, i, v| {
            zone_mut(i).hatch_orientation = double(v);
            Ok(())
        }),
        "Hatch Width" => read_write(|_, i| Ok(Value::Int(zone_of(i).hatch_thickness)), |_, i, v| {
            zone_mut(i).hatch_thickness = int(v);
            Ok(())
        }),
        "Hatch Gap" => read_write(|_, i| Ok(Value::Int(zone_of(i).hatch_gap)), |_, i, v| {
            zone_mut(i).hatch_gap = int(v);
            Ok(())
        }),
        "Hatch Minimum Hole Ratio" => read_write(|_, i| Ok(Value::Double(zone_of(i).hatch_hole_min_area)), |_, i, v| {
            zone_mut(i).hatch_hole_min_area = double(v);
            Ok(())
        }),
        "Remove Islands" => read_write(
            |_, i| Ok(Value::Enum(zone_of(i).island_removal_mode as i32)),
            |_, i, v| {
                zone_mut(i).island_removal_mode = [IslandRemovalMode::Always, IslandRemovalMode::Never, IslandRemovalMode::Area][int(v) as usize];
                Ok(())
            },
        ),
        "Minimum Island Area" => read_write(|_, i| Ok(Value::Long(zone_of(i).min_island_area)), |_, i, v| {
            zone_mut(i).min_island_area = long(v);
            Ok(())
        }),
        "Clearance" => read_write(|_, i| Ok(Value::OptInt(Some(zone_of(i).clearance))), |_, i, v| {
            zone_mut(i).clearance = opt_int(v).unwrap_or(0);
            Ok(())
        }),
        "Minimum Width" => read_write(|_, i| Ok(Value::Int(zone_of(i).min_thickness)), |_, i, v| {
            zone_mut(i).min_thickness = int(v);
            Ok(())
        }),
        "Pad Connections" => read_write(
            |_, i| Ok(Value::Enum(zone_of(i).pad_connection as i32)),
            |_, i, v| {
                zone_mut(i).pad_connection = connection_from(int(v));
                Ok(())
            },
        ),
        "Thermal Relief Gap" => read_write(|_, i| Ok(Value::Int(zone_of(i).thermal_gap)), |_, i, v| {
            zone_mut(i).thermal_gap = int(v);
            Ok(())
        }),
        "Thermal Relief Spoke Width" => read_write(|_, i| Ok(Value::Int(zone_of(i).thermal_spoke_width)), |_, i, v| {
            zone_mut(i).thermal_spoke_width = int(v);
            Ok(())
        }),
        _ => None,
    }
}

fn target(name: &str) -> Option<Accessor> {
    match name {
        "Size" => read_write(
            |_, i| match i {
                ItemRef::Target(t) => Ok(Value::Int(t.size)),
                _ => wrong_item(),
            },
            |_, i, v| {
                if let ItemMut::Target(t) = i {
                    t.size = int(v);
                }
                Ok(())
            },
        ),
        "Width" => read_write(
            |_, i| match i {
                ItemRef::Target(t) => Ok(Value::Int(t.width)),
                _ => wrong_item(),
            },
            |_, i, v| {
                if let ItemMut::Target(t) = i {
                    t.width = int(v);
                }
                Ok(())
            },
        ),
        "Shape" => read_write(
            |_, i| match i {
                ItemRef::Target(t) => Ok(Value::Int(i32::from(t.is_x))),
                _ => wrong_item(),
            },
            |_, i, v| {
                if let ItemMut::Target(t) = i {
                    t.is_x = int(v) != 0;
                }
                Ok(())
            },
        ),
        _ => None,
    }
}

fn point(name: &str) -> Option<Accessor> {
    match name {
        "Size" => read_write(
            |_, i| match i {
                ItemRef::Point(p) => Ok(Value::Int(p.size)),
                _ => wrong_item(),
            },
            |_, i, v| {
                if let ItemMut::Point(p) = i {
                    p.size = int(v);
                }
                Ok(())
            },
        ),
        _ => None,
    }
}

fn barcode_of<'a>(item: &'a ItemRef) -> &'a Barcode {
    match item {
        ItemRef::Barcode(b) => b,
        _ => wrong_item(),
    }
}

fn barcode_mut<'a>(item: &'a mut ItemMut) -> &'a mut Barcode {
    match item {
        ItemMut::Barcode(b) => b,
        _ => wrong_item(),
    }
}

fn barcode(name: &str) -> Option<Accessor> {
    match name {
        "Knockout" => read_write(|_, i| Ok(Value::Bool(barcode_of(i).knockout)), |_, i, v| {
            barcode_mut(i).knockout = boolean(v);
            Ok(())
        }),
        "Text" => read_write(|_, i| Ok(Value::Str(barcode_of(i).text.clone())), |_, i, v| {
            barcode_mut(i).text = string(v);
            Ok(())
        }),
        "Show Text" => read_write(|_, i| Ok(Value::Bool(barcode_of(i).show_text)), |_, i, v| {
            barcode_mut(i).show_text = boolean(v);
            Ok(())
        }),
        "Text Size" => read_write(|_, i| Ok(Value::Int(barcode_of(i).text_size)), |_, i, v| {
            barcode_mut(i).set_text_size(int(v));
            Ok(())
        }),
        "Width" => read_write(|_, i| Ok(Value::Int(barcode_of(i).width)), |_, i, v| {
            barcode_mut(i).set_barcode_width(int(v));
            Ok(())
        }),
        "Height" => read_write(|_, i| Ok(Value::Int(barcode_of(i).height)), |_, i, v| {
            barcode_mut(i).set_barcode_height(int(v));
            Ok(())
        }),
        "Orientation" => read_write(|_, i| Ok(Value::Double(barcode_of(i).angle.degrees())), |_, i, v| {
            barcode_mut(i).set_orientation(double(v));
            Ok(())
        }),
        "Barcode Type" => read_write(
            |_, i| Ok(Value::Enum(barcode_of(i).kind as i32)),
            |_, i, v| {
                barcode_mut(i).set_kind(
                    [BarcodeKind::Code39, BarcodeKind::Code128, BarcodeKind::DataMatrix, BarcodeKind::QrCode, BarcodeKind::MicroQrCode][int(v) as usize],
                );
                Ok(())
            },
        ),
        "Error Correction" => read_write(
            |_, i| Ok(Value::Enum(barcode_of(i).error_correction as i32)),
            |_, i, v| {
                barcode_mut(i).set_error_correction([BarcodeEcc::L, BarcodeEcc::M, BarcodeEcc::Q, BarcodeEcc::H][int(v) as usize - 1]);
                Ok(())
            },
        ),
        "Margin X" => read_write(|_, i| Ok(Value::Int(barcode_of(i).margin.x)), |_, i, v| {
            barcode_mut(i).set_margin_x(int(v));
            Ok(())
        }),
        "Margin Y" => read_write(|_, i| Ok(Value::Int(barcode_of(i).margin.y)), |_, i, v| {
            barcode_mut(i).set_margin_y(int(v));
            Ok(())
        }),
        _ => None,
    }
}

fn dim_of<'a>(item: &'a ItemRef) -> &'a Dimension {
    match item {
        ItemRef::Dimension(d) => d,
        _ => wrong_item(),
    }
}

fn dim_mut<'a>(item: &'a mut ItemMut) -> &'a mut Dimension {
    match item {
        ItemMut::Dimension(d) => d,
        _ => wrong_item(),
    }
}

fn dimension_base(name: &str) -> Option<Accessor> {
    match name {
        "Prefix" => read_write(|_, i| Ok(Value::Str(dim_of(i).prefix.clone())), |_, i, v| {
            let dimension = dim_mut(i);
            dimension.prefix = string(v);
            dimension.update();
            Ok(())
        }),
        "Suffix" => read_write(|_, i| Ok(Value::Str(dim_of(i).suffix.clone())), |_, i, v| {
            let dimension = dim_mut(i);
            dimension.suffix = string(v);
            dimension.update();
            Ok(())
        }),
        "Override Text" | "Text" => read_write(
            |_, i| Ok(Value::Str(dim_of(i).override_text.clone().unwrap_or_default())),
            |_, i, v| {
                let dimension = dim_mut(i);
                dimension.override_text = Some(string(v));
                dimension.update();
                Ok(())
            },
        ),
        "Units" => read_write(
            |_, i| Ok(Value::Enum(dim_of(i).units_mode())),
            |_, i, v| {
                let dimension = dim_mut(i);
                dimension.set_units_mode(int(v));
                dimension.update();
                Ok(())
            },
        ),
        "Units Format" => read_write(|_, i| Ok(Value::Enum(dim_of(i).units_format)), |_, i, v| {
            let dimension = dim_mut(i);
            dimension.units_format = int(v);
            dimension.update();
            Ok(())
        }),
        "Precision" => read_write(|_, i| Ok(Value::Enum(dim_of(i).precision)), |_, i, v| {
            let dimension = dim_mut(i);
            dimension.precision = int(v);
            dimension.update();
            Ok(())
        }),
        "Suppress Trailing Zeroes" => read_write(|_, i| Ok(Value::Bool(dim_of(i).suppress_zeroes)), |_, i, v| {
            let dimension = dim_mut(i);
            dimension.suppress_zeroes = boolean(v);
            dimension.update();
            Ok(())
        }),
        "Arrow Direction" => read_write(
            |_, i| Ok(Value::Enum(match dim_of(i).arrow_direction {
                ArrowDirection::Inward => 0,
                ArrowDirection::Outward => 1,
            })),
            |_, i, v| {
                let dimension = dim_mut(i);
                dimension.arrow_direction = if int(v) == 0 { ArrowDirection::Inward } else { ArrowDirection::Outward };
                dimension.update();
                Ok(())
            },
        ),
        "Line Thickness" => read_write(|_, i| Ok(Value::Int(dim_of(i).line_thickness)), |_, i, v| {
            let dimension = dim_mut(i);
            dimension.line_thickness = int(v);
            dimension.update();
            Ok(())
        }),
        "Arrow Length" => read_write(|_, i| Ok(Value::Int(dim_of(i).arrow_length)), |_, i, v| {
            let dimension = dim_mut(i);
            dimension.arrow_length = int(v);
            dimension.update();
            Ok(())
        }),
        "Extension Line Offset" => read_write(|_, i| Ok(Value::Int(dim_of(i).extension_offset)), |_, i, v| {
            let dimension = dim_mut(i);
            dimension.extension_offset = int(v);
            dimension.update();
            Ok(())
        }),
        "Text Position" => read_write(|_, i| Ok(Value::Enum(dim_of(i).text_position)), |_, i, v| {
            let dimension = dim_mut(i);
            dimension.text_position = int(v);
            dimension.update();
            Ok(())
        }),
        "Keep Aligned with Dimension" => read_write(|_, i| Ok(Value::Bool(dim_of(i).keep_text_aligned)), |_, i, v| {
            let dimension = dim_mut(i);
            dimension.keep_text_aligned = boolean(v);
            dimension.update();
            Ok(())
        }),
        "Orientation" => read_write(|_, i| Ok(Value::Double(dim_of(i).text.base.angle.degrees())), |_, i, v| {
            dim_mut(i).text.base.angle = EdaAngle(double(v));
            Ok(())
        }),
        _ => None,
    }
}

fn dimension_extra(name: &str) -> Option<Accessor> {
    match name {
        "Crossbar Height" => read_write(
            |_, i| match &dim_of(i).kind {
                DimensionKind::Aligned { height, .. } | DimensionKind::Orthogonal { height, .. } => Ok(Value::Int(*height)),
                _ => wrong_item(),
            },
            |_, i, v| {
                if let DimensionKind::Aligned { height, .. } | DimensionKind::Orthogonal { height, .. } = &mut dim_mut(i).kind {
                    *height = int(v);
                }
                Ok(())
            },
        ),
        "Extension Line Overshoot" => read_write(
            |_, i| match &dim_of(i).kind {
                DimensionKind::Aligned { extension_height, .. } | DimensionKind::Orthogonal { extension_height, .. } => Ok(Value::Int(*extension_height)),
                _ => wrong_item(),
            },
            |_, i, v| {
                if let DimensionKind::Aligned { extension_height, .. } | DimensionKind::Orthogonal { extension_height, .. } = &mut dim_mut(i).kind {
                    *extension_height = int(v);
                }
                Ok(())
            },
        ),
        "Text Frame" => read_write(
            |_, i| match &dim_of(i).kind {
                DimensionKind::Leader { text_border } => Ok(Value::Enum(*text_border)),
                _ => wrong_item(),
            },
            |_, i, v| {
                if let DimensionKind::Leader { text_border } = &mut dim_mut(i).kind {
                    *text_border = int(v);
                }
                Ok(())
            },
        ),
        "Leader Length" => read_write(
            |_, i| match &dim_of(i).kind {
                DimensionKind::Radial { leader_length } => Ok(Value::Int(*leader_length)),
                _ => wrong_item(),
            },
            |_, i, v| {
                if let DimensionKind::Radial { leader_length } = &mut dim_mut(i).kind {
                    *leader_length = int(v);
                }
                Ok(())
            },
        ),
        _ => None,
    }
}
