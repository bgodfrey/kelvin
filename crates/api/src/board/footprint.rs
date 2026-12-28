// Port of KiCad 10.0.8 the protobuf Serialize and Deserialize methods of pcbnew/footprint.cpp and pcbnew/pad.cpp,
// with parsePinType of pad.cpp.

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::footprint::{Footprint, LibId, Model3d, UnitInfo};
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::shape::{EdaShape, PolySet, ShapeType};
use kelvin_engine::pcb::footprint_variant::FootprintVariant;
use kelvin_engine::pcb::layer::{Lset, F_CU, UNDEFINED_LAYER};
use kelvin_engine::pcb::pad::{Pad, PadAttrib, PadProp};
use kelvin_engine::pcb::text::{Field, FieldId, Text};

use super::graphics::{pack_field, unpack_field};
use super::items::{pack_footprint_item, unpack_footprint_item};
use super::{pack_embedded_files, pack_layer_set, pack_teardrop, pack_zone_layer_overrides, unpack_embedded_files, unpack_teardrop, unpack_zone_layer_overrides, BoardCtx, Nets};
use super::track::{pack_padstack, unpack_padstack};
use crate::enums::*;
use crate::kiapi::board::types as bt;
use crate::kiapi::common::types as ct;
use crate::utils::*;

const FP_THROUGH_HOLE: i32 = 0x0001;
const FP_SMD: i32 = 0x0002;
const FP_EXCLUDE_FROM_POS_FILES: i32 = 0x0004;
const FP_EXCLUDE_FROM_BOM: i32 = 0x0008;
const FP_BOARD_ONLY: i32 = 0x0010;
const FP_DNP: i32 = 0x0040;
const DEFAULT_VARIANT_NAME: &str = "< Default >";
const FOOTPRINT_3D_MODEL_URL: &str = "type.googleapis.com/kiapi.board.types.Footprint3DModel";

const PIN_TYPES: [(&str, ct::ElectricalPinType); 12] = [
    ("input", ct::ElectricalPinType::EptInput),
    ("output", ct::ElectricalPinType::EptOutput),
    ("bidirectional", ct::ElectricalPinType::EptBidirectional),
    ("tri_state", ct::ElectricalPinType::EptTristate),
    ("passive", ct::ElectricalPinType::EptPassive),
    ("free", ct::ElectricalPinType::EptFree),
    ("unspecified", ct::ElectricalPinType::EptUnspecified),
    ("power_in", ct::ElectricalPinType::EptPowerInput),
    ("power_out", ct::ElectricalPinType::EptPowerOutput),
    ("open_collector", ct::ElectricalPinType::EptOpenCollector),
    ("open_emitter", ct::ElectricalPinType::EptOpenEmitter),
    ("no_connect", ct::ElectricalPinType::EptNoConnect),
];

fn parse_pin_type(pin_type: &str) -> Option<(ct::ElectricalPinType, bool)> {
    let no_connect = pin_type.ends_with("+no_connect");
    let name = pin_type.split('+').next().unwrap_or("");
    PIN_TYPES.iter().find(|(canonical, _)| *canonical == name).map(|(_, value)| (*value, no_connect))
}

fn pad_type_to_proto(value: PadAttrib) -> bt::PadType {
    match value {
        PadAttrib::Pth => bt::PadType::PtPth,
        PadAttrib::Smd => bt::PadType::PtSmd,
        PadAttrib::Conn => bt::PadType::PtEdgeConnector,
        PadAttrib::Npth => bt::PadType::PtNpth,
    }
}

fn pad_type_from_proto(value: bt::PadType) -> PadAttrib {
    match value {
        bt::PadType::PtSmd => PadAttrib::Smd,
        bt::PadType::PtEdgeConnector => PadAttrib::Conn,
        bt::PadType::PtNpth => PadAttrib::Npth,
        _ => PadAttrib::Pth,
    }
}

const PAD_PROPS: [(PadProp, bt::PadFabricationProperty); 9] = [
    (PadProp::None, bt::PadFabricationProperty::PfpNone),
    (PadProp::Bga, bt::PadFabricationProperty::PfpBga),
    (PadProp::FiducialGlbl, bt::PadFabricationProperty::PfpFiducialGlobal),
    (PadProp::FiducialLocal, bt::PadFabricationProperty::PfpFiducialLocal),
    (PadProp::Testpoint, bt::PadFabricationProperty::PfpTestpoint),
    (PadProp::Heatsink, bt::PadFabricationProperty::PfpHeatsink),
    (PadProp::Castellated, bt::PadFabricationProperty::PfpCastellated),
    (PadProp::Mechanical, bt::PadFabricationProperty::PfpMechanical),
    (PadProp::Pressfit, bt::PadFabricationProperty::PfpPressfit),
];

fn pad_prop_to_proto(value: PadProp) -> bt::PadFabricationProperty {
    PAD_PROPS.iter().find(|(prop, _)| *prop == value).map_or(bt::PadFabricationProperty::PfpNone, |(_, proto)| *proto)
}

fn pad_prop_from_proto(value: bt::PadFabricationProperty) -> PadProp {
    PAD_PROPS.iter().find(|(_, proto)| *proto == value).map_or(PadProp::None, |(prop, _)| *prop)
}

pub fn pack_pad(ctx: &BoardCtx, pad: &Pad, footprint: &Footprint) -> bt::Pad {
    let mut symbol_pin = bt::SymbolPinInfo { name: pad.pin_function.clone(), ..Default::default() };
    if let Some((pin_type, no_connect)) = parse_pin_type(&pad.pin_type) {
        symbol_pin.r#type = pin_type as i32;
        symbol_pin.no_connect = no_connect;
    }
    let locked = footprint.locked || ctx.is_locked(pad.uuid, false);
    bt::Pad {
        id: pack_kiid(pad.uuid),
        locked: locked_state(locked),
        number: pad.number.clone(),
        net: ctx.pack_net(pad.net),
        r#type: pad_type_to_proto(pad.attribute) as i32,
        pad_stack: Some(pack_padstack(ctx, &pad.padstack, Some(footprint.uuid))),
        position: pack_vector2(pad.pos),
        copper_clearance_override: pad.padstack.copper_layer(F_CU).clearance.and_then(pack_distance),
        pad_to_die_length: pack_distance(pad.pad_to_die_length),
        symbol_pin: Some(symbol_pin),
        pad_to_die_delay: Some(ct::Time { value_as: i64::from(pad.pad_to_die_delay) }),
        parent: pack_kiid(footprint.uuid),
        teardrop: Some(pack_teardrop(&pad.teardrop)),
        zone_layer_overrides: pack_zone_layer_overrides(&pad.zone_layer_overrides),
        fab_property: pad_prop_to_proto(pad.property) as i32,
    }
}

pub fn unpack_pad(msg: bt::Pad, mut pad: Pad, nets: &mut Nets) -> Result<Pad, UnpackError> {
    pad.uuid = kiid_or_random(msg.id.as_ref());
    pad.pos = unpack_vector2(msg.position.as_ref(), "position")?;
    pad.net = nets.unpack(msg.net.as_ref());
    pad.attribute = pad_type_from_proto(msg.r#type());
    pad.property = pad_prop_from_proto(msg.fab_property());
    pad.number = msg.number;
    pad.pad_to_die_length = unpack_distance(msg.pad_to_die_length.as_ref(), "pad_to_die_length")?;
    pad.pad_to_die_delay = msg.pad_to_die_delay.as_ref().map_or(0, |delay| delay.value_as as i32);
    unpack_padstack(&mut pad.padstack, &msg.pad_stack.unwrap_or_default(), nets)?;
    pad.padstack.copper_layer_mut(F_CU).clearance = msg.copper_clearance_override.as_ref().map(|c| unpack_distance(Some(c), "copper_clearance_override")).transpose()?;
    let symbol_pin = msg.symbol_pin.unwrap_or_default();
    if symbol_pin.r#type() != ct::ElectricalPinType::EptUnknown
        && let Some((name, _)) = PIN_TYPES.iter().find(|(_, value)| *value == symbol_pin.r#type())
    {
        pad.pin_type = name.to_string();
        if symbol_pin.no_connect {
            pad.pin_type.push_str("+no_connect");
        }
    }
    pad.pin_function = symbol_pin.name;
    match &msg.teardrop {
        Some(teardrop) => unpack_teardrop(&mut pad.teardrop, teardrop)?,
        None => pad.teardrop.enabled = false,
    }
    pad.zone_layer_overrides.reset_values();
    unpack_zone_layer_overrides(&mut pad.zone_layer_overrides, &msg.zone_layer_overrides);
    Ok(pad)
}

fn pack_vector3([vx, vy, vz]: [f64; 3]) -> Option<ct::Vector3D> {
    Some(ct::Vector3D { x_nm: vx, y_nm: vy, z_nm: vz })
}

fn unpack_vector3(v: Option<&ct::Vector3D>) -> [f64; 3] {
    v.map_or([0.0; 3], |v| [v.x_nm, v.y_nm, v.z_nm])
}

fn pack_sheet_path(path: &str) -> ct::SheetPath {
    ct::SheetPath { path_human_readable: String::new(), path: path.split('/').filter(|entry| !entry.is_empty()).map(|entry| ct::Kiid { value: entry.to_owned() }).collect() }
}

fn unpack_sheet_path(path: &ct::SheetPath) -> Result<String, UnpackError> {
    let mut entries = String::new();
    for entry in &path.path {
        entries.push_str(&format!("/{}", kiid_or_random(Some(entry))));
    }
    Ok(entries)
}

fn field(footprint: &Footprint, id: FieldId) -> &Field {
    footprint.fields.iter().find(|field| field.id == id).expect("mandatory fields exist")
}

fn field_mut(footprint: &mut Footprint, id: FieldId) -> &mut Field {
    footprint.fields.iter_mut().find(|field| field.id == id).expect("mandatory fields exist")
}

pub fn pack_definition(ctx: &BoardCtx, footprint: &Footprint) -> bt::Footprint {
    let uuid = footprint.uuid;
    let mut items: Vec<prost_types::Any> = Vec::new();
    items.extend(footprint.fields.iter().filter(|field| !field.is_mandatory()).map(|field| pack_any(&pack_field(ctx, field, uuid))));
    items.extend(footprint.pads.iter().map(|pad| pack_any(&pack_pad(ctx, pad, footprint))));
    items.extend(pack_footprint_item(ctx, footprint));
    items.extend(footprint.models.iter().map(|model| {
        pack_any(&bt::Footprint3DModel {
            filename: model.filename.clone(),
            scale: pack_vector3(model.scale),
            rotation: pack_vector3(model.rotation),
            offset: pack_vector3(model.offset),
            visible: model.show,
            opacity: model.opacity,
        })
    }));
    bt::Footprint {
        id: Some(ct::LibraryIdentifier { library_nickname: footprint.fpid.library.clone(), entry_name: footprint.fpid.item.clone() }),
        anchor: None,
        attributes: Some(bt::FootprintAttributes {
            description: footprint.lib_description.clone(),
            keywords: footprint.keywords.clone(),
            ..Default::default()
        }),
        overrides: None,
        net_ties: footprint
            .net_tie_pad_groups
            .iter()
            .map(|group| bt::NetTieDefinition {
                pad_number: group.split([',', ' ', '\t', '\r', '\n']).filter(|token| !token.is_empty()).map(str::to_owned).collect(),
            })
            .collect(),
        private_layers: pack_layer_set(footprint.private_layers),
        reference_field: None,
        value_field: None,
        datasheet_field: None,
        description_field: None,
        items,
        jumpers: Some(bt::JumperSettings {
            duplicate_names_are_jumpered: footprint.duplicate_pad_numbers_are_jumpers,
            groups: footprint.jumper_pad_groups.iter().map(|group| bt::JumperGroup { pad_names: group.iter().cloned().collect() }).collect(),
        }),
    }
}

pub fn pack_footprint(ctx: &BoardCtx, footprint: &Footprint) -> bt::FootprintInstance {
    let uuid = footprint.uuid;
    let attributes = footprint.attributes;
    let mounting_style = if attributes & FP_THROUGH_HOLE != 0 {
        bt::FootprintMountingStyle::FmsThroughHole
    } else if attributes & FP_SMD != 0 {
        bt::FootprintMountingStyle::FmsSmd
    } else {
        bt::FootprintMountingStyle::FmsUnspecified
    };
    let mut overrides = bt::FootprintDesignRuleOverrides {
        copper_clearance: footprint.clearance.and_then(pack_distance),
        zone_connection: zone_connection_to_proto(footprint.zone_connection) as i32,
        ..Default::default()
    };
    if let Some(margin) = footprint.solder_mask_margin {
        overrides.solder_mask.get_or_insert_with(Default::default).solder_mask_margin = pack_distance(margin);
    }
    if let Some(margin) = footprint.solder_paste_margin {
        overrides.solder_paste.get_or_insert_with(Default::default).solder_paste_margin = pack_distance(margin);
    }
    if let Some(ratio) = footprint.solder_paste_margin_ratio {
        overrides.solder_paste.get_or_insert_with(Default::default).solder_paste_margin_ratio = Some(ct::Ratio { value: ratio });
    }
    let mut variants: Vec<&FootprintVariant> = footprint.variants.iter().collect();
    variants.sort_by(|a, b| a.name.cmp(&b.name));
    bt::FootprintInstance {
        id: pack_kiid(uuid),
        position: pack_vector2(footprint.pos),
        orientation: pack_angle(footprint.orient),
        layer: layer_to_proto(footprint.layer),
        locked: locked_state(footprint.locked),
        definition: Some(pack_definition(ctx, footprint)),
        reference_field: Some(pack_field(ctx, field(footprint, FieldId::Reference), uuid)),
        value_field: Some(pack_field(ctx, field(footprint, FieldId::Value), uuid)),
        datasheet_field: Some(pack_field(ctx, field(footprint, FieldId::Datasheet), uuid)),
        description_field: Some(pack_field(ctx, field(footprint, FieldId::Description), uuid)),
        attributes: Some(bt::FootprintAttributes {
            description: String::new(),
            keywords: String::new(),
            not_in_schematic: attributes & FP_BOARD_ONLY != 0,
            exclude_from_position_files: attributes & FP_EXCLUDE_FROM_POS_FILES != 0,
            exclude_from_bill_of_materials: attributes & FP_EXCLUDE_FROM_BOM != 0,
            exempt_from_courtyard_requirement: footprint.allow_missing_courtyard,
            do_not_populate: attributes & FP_DNP != 0,
            mounting_style: mounting_style as i32,
            allow_soldermask_bridges: footprint.allow_solder_mask_bridges,
        }),
        overrides: Some(overrides),
        symbol_path: Some(pack_sheet_path(&footprint.path)),
        symbol_sheet_name: footprint.sheetname.clone(),
        symbol_sheet_filename: footprint.sheetfile.clone(),
        symbol_footprint_filters: footprint.filters.clone(),
        parent: ctx.board_parent(),
        embedded_files: Some(pack_embedded_files(&footprint.embedded_files)),
        variants: variants
            .into_iter()
            .map(|variant| bt::FootprintVariant {
                name: variant.name.clone(),
                do_not_populate: variant.dnp,
                exclude_from_bill_of_materials: variant.excluded_from_bom,
                exclude_from_position_files: variant.excluded_from_pos_files,
                fields: variant.fields.iter().map(|(name, value)| (name.clone(), value.clone())).collect(),
            })
            .collect(),
        symbol_units: footprint.units.iter().map(|unit| bt::FootprintUnitInfo { name: unit.name.clone(), pin_numbers: unit.pins.clone() }).collect(),
    }
}

fn set_attribute(attributes: &mut i32, flag: i32, set: bool) {
    if set {
        *attributes |= flag;
    } else {
        *attributes &= !flag;
    }
}

pub fn unpack_footprint(msg: bt::FootprintInstance, copper_layer_count: i32, nets: &mut Nets) -> Result<Option<Footprint>, UnpackError> {
    let mut footprint = Footprint::new();
    footprint.uuid = kiid_or_random(msg.id.as_ref());
    footprint.set_position(unpack_vector2(msg.position.as_ref(), "position")?);
    footprint.set_orientation(unpack_angle(msg.orientation.as_ref()));
    footprint.layer = layer_from_proto(msg.layer);
    footprint.locked = is_locked(msg.locked);
    for (proto, id) in [
        (msg.reference_field, FieldId::Reference),
        (msg.value_field, FieldId::Value),
        (msg.datasheet_field, FieldId::Datasheet),
        (msg.description_field, FieldId::Description),
    ] {
        if let Some(mut proto) = proto {
            proto.id = Some(bt::FieldId { id: id as i32 });
            unpack_field(proto, field_mut(&mut footprint, id))?;
        }
    }
    let attributes = msg.attributes.unwrap_or_default();
    footprint.attributes = match attributes.mounting_style() {
        bt::FootprintMountingStyle::FmsThroughHole => FP_THROUGH_HOLE,
        bt::FootprintMountingStyle::FmsSmd => FP_SMD,
        _ => 0,
    };
    set_attribute(&mut footprint.attributes, FP_BOARD_ONLY, attributes.not_in_schematic);
    set_attribute(&mut footprint.attributes, FP_EXCLUDE_FROM_BOM, attributes.exclude_from_bill_of_materials);
    set_attribute(&mut footprint.attributes, FP_EXCLUDE_FROM_POS_FILES, attributes.exclude_from_position_files);
    footprint.allow_missing_courtyard = attributes.exempt_from_courtyard_requirement;
    set_attribute(&mut footprint.attributes, FP_DNP, attributes.do_not_populate);
    footprint.allow_solder_mask_bridges = attributes.allow_soldermask_bridges;
    let definition = msg.definition.unwrap_or_default();
    let id = definition.id.unwrap_or_default();
    footprint.fpid = LibId { library: id.library_nickname, item: id.entry_name };
    let definition_attributes = definition.attributes.unwrap_or_default();
    footprint.lib_description = definition_attributes.description;
    footprint.keywords = definition_attributes.keywords;
    let overrides = msg.overrides.unwrap_or_default();
    footprint.clearance = overrides.copper_clearance.as_ref().map(|c| unpack_distance(Some(c), "copper_clearance")).transpose()?;
    footprint.solder_mask_margin = overrides.solder_mask.and_then(|mask| mask.solder_mask_margin).map(|m| unpack_distance(Some(&m), "solder_mask_margin")).transpose()?;
    if let Some(paste) = &overrides.solder_paste {
        footprint.solder_paste_margin = paste.solder_paste_margin.as_ref().map(|m| unpack_distance(Some(m), "solder_paste_margin")).transpose()?;
        footprint.solder_paste_margin_ratio = paste.solder_paste_margin_ratio.as_ref().map(|r| r.value);
    }
    footprint.zone_connection = zone_connection_from_proto(overrides.zone_connection());
    for net_tie in &definition.net_ties {
        let group: String = net_tie.pad_number.iter().map(|pad| format!("{pad}, ")).collect();
        let group = group.trim_end();
        footprint.net_tie_pad_groups.push(group.rfind(',').map_or(String::new(), |at| group[..at].to_string()));
    }
    let jumpers = definition.jumpers.unwrap_or_default();
    footprint.duplicate_pad_numbers_are_jumpers = jumpers.duplicate_names_are_jumpered;
    footprint.jumper_pad_groups = jumpers.groups.into_iter().map(|group| group.pad_names.into_iter().collect()).filter(|group: &std::collections::BTreeSet<String>| !group.is_empty()).collect();
    let mut private_layers = Lset::EMPTY;
    for &value in &definition.private_layers {
        let layer = layer_from_proto(value);
        if layer.0 > UNDEFINED_LAYER.0 {
            private_layers.set(layer);
        }
    }
    footprint.private_layers = private_layers;
    footprint.path = unpack_sheet_path(&msg.symbol_path.unwrap_or_default())?;
    footprint.sheetname = msg.symbol_sheet_name;
    footprint.sheetfile = msg.symbol_sheet_filename;
    footprint.filters = msg.symbol_footprint_filters;
    for item in &definition.items {
        if item.type_url == FOOTPRINT_3D_MODEL_URL {
            if let Some(model) = unpack_any::<bt::Footprint3DModel>(item) {
                footprint.models.push(Model3d {
                    filename: model.filename,
                    show: model.visible,
                    opacity: model.opacity,
                    scale: unpack_vector3(model.scale.as_ref()),
                    rotation: unpack_vector3(model.rotation.as_ref()),
                    offset: unpack_vector3(model.offset.as_ref()),
                });
            }
            continue;
        }
        if let Some(field) = unpack_any::<bt::Field>(item) {
            let ordinal = footprint.next_field_ordinal();
            let text = Text::new_in_footprint(footprint.pos, footprint.layer);
            let mut field_item = Field { text, id: FieldId::User, ordinal, name: String::new() };
            unpack_field(field, &mut field_item)?;
            footprint.fields.push(field_item);
        } else if let Some(pad) = unpack_any::<bt::Pad>(item) {
            let new = Pad::new(footprint.pos, copper_layer_count);
            footprint.pads.push(unpack_pad(pad, new, nets)?);
        } else {
            unpack_footprint_item(&mut footprint, item, nets)?;
        }
    }
    let Some(embedded_files) = unpack_embedded_files(msg.embedded_files.unwrap_or_default()) else { return Ok(None) };
    footprint.embedded_files = embedded_files;
    footprint.variants.clear();
    for variant in msg.variants {
        if variant.name.is_empty() || variant.name.to_lowercase() == DEFAULT_VARIANT_NAME.to_lowercase() {
            continue;
        }
        let entry = match footprint.variants.iter().position(|existing| existing.name == variant.name) {
            Some(at) => &mut footprint.variants[at],
            None => {
                footprint.variants.push(FootprintVariant { name: variant.name, dnp: false, excluded_from_bom: false, excluded_from_pos_files: false, fields: Default::default() });
                footprint.variants.last_mut().expect("just pushed")
            }
        };
        entry.dnp = variant.do_not_populate;
        entry.excluded_from_bom = variant.exclude_from_bill_of_materials;
        entry.excluded_from_pos_files = variant.exclude_from_position_files;
        entry.fields.extend(variant.fields);
    }
    footprint.units = msg.symbol_units.into_iter().map(|unit| UnitInfo { name: unit.name, pins: unit.pin_numbers }).collect();
    Ok(Some(footprint))
}

pub fn adopt_arc_center(shape: &mut EdaShape, candidate: V2) {
    if shape.shape != ShapeType::Arc {
        return;
    }
    let mut trial = shape.clone();
    trial.arc_center = candidate;
    if trial.arc_mid() == shape.arc_mid() {
        shape.arc_center = candidate;
    }
}

pub fn adopt_stored_arc_centers(footprint: &mut Footprint, stored: &Footprint) {
    for drawing in &mut footprint.drawings {
        let Drawing::Shape(shape) = drawing else { continue };
        let Some(Drawing::Shape(old)) = stored.drawings.iter().find(|candidate| matches!(candidate, Drawing::Shape(old) if old.uuid == shape.uuid)) else { continue };
        adopt_arc_center(&mut shape.base, old.base.arc_center);
    }
}

fn pad_group_tokens(group: &str) -> Vec<&str> {
    group.split([',', ' ', '\t', '\r', '\n']).filter(|token| !token.is_empty()).collect()
}

fn adopt_closing_points(poly: &mut PolySet, stored: &PolySet) {
    for (chains, old_chains) in poly.iter_mut().zip(stored) {
        for (chain, old) in chains.iter_mut().zip(old_chains) {
            if old.points.len() == chain.points.len() + 1 && old.points.first() == old.points.last() && old.points[..chain.points.len()] == chain.points[..] {
                *chain = old.clone();
            }
        }
    }
}

fn item_ids(footprint: &Footprint) -> Vec<Kiid> {
    let mut ids: Vec<Kiid> = footprint.fields.iter().map(|field| field.text.uuid).collect();
    ids.extend(footprint.pads.iter().map(|pad| pad.uuid));
    ids.extend(footprint.drawings.iter().map(Drawing::uuid));
    ids.extend(footprint.zones.iter().map(|zone| zone.uuid));
    ids.extend(footprint.points.iter().map(|point| point.uuid));
    ids
}

pub fn adopt_stored_groups(footprint: &mut Footprint, stored: &Footprint) {
    let (own, theirs) = (item_ids(footprint), item_ids(stored));
    let renamed = |member: &Kiid| {
        let at = theirs.iter().position(|id| id == member).filter(|_| own.len() == theirs.len())?;
        Some(own[at]).filter(|id| !theirs.contains(id))
    };
    footprint.groups = stored
        .groups
        .iter()
        .map(|group| {
            let mut group = group.clone();
            group.members = group
                .members
                .iter()
                .filter_map(|member| {
                    let kept = own.contains(member) || stored.groups.iter().any(|other| other.uuid == *member);
                    if kept { Some(*member) } else { renamed(member) }
                })
                .collect();
            group
        })
        .filter(|group| !group.members.is_empty())
        .collect();
}

pub fn adopt_stored_unpacked_details(footprint: &mut Footprint, stored: &Footprint) {
    adopt_stored_groups(footprint, stored);
    for (model, old) in footprint.models.iter_mut().zip(&stored.models).filter(|(model, old)| model.filename == old.filename) {
        let kept = old.offset.iter().chain(&old.rotation).chain(&old.scale);
        for (value, kept) in model.offset.iter_mut().chain(&mut model.rotation).chain(&mut model.scale).zip(kept) {
            if *value == 0.0 && *kept == 0.0 {
                *value = *kept;
            }
        }
    }
    for (group, old) in footprint.net_tie_pad_groups.iter_mut().zip(&stored.net_tie_pad_groups) {
        if pad_group_tokens(group) == pad_group_tokens(old) {
            group.clone_from(old);
        }
    }
    for (drawing, old) in footprint.drawings.iter_mut().zip(&stored.drawings) {
        if let (Drawing::Shape(shape), Drawing::Shape(old_shape)) = (drawing, old) {
            adopt_closing_points(&mut shape.base.poly, &old_shape.base.poly);
        }
    }
    for pad in &mut footprint.pads {
        let Some(old) = stored.pads.iter().find(|candidate| candidate.uuid == pad.uuid) else { continue };
        for (layer, props) in &mut pad.padstack.copper_props {
            let Some(old_props) = old.padstack.copper_props.get(layer) else { continue };
            for (primitive, old_primitive) in props.custom_shapes.iter_mut().zip(&old_props.custom_shapes) {
                adopt_closing_points(&mut primitive.shape.base.poly, &old_primitive.shape.base.poly);
            }
        }
    }
}
