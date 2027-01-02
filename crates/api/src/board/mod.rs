// Port of KiCad 10.0.8 pcbnew/api/api_pcb_utils.cpp, with the parent and lock lookups that the board items'
// Serialize methods make through their parent pointers.

mod dimension;
mod footprint;
mod footprint_update;
mod graphics;
mod items;
mod track;
mod zone;

use std::collections::HashMap;

use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::embedded::{EmbeddedFile, EmbeddedFileType, EmbeddedFiles};
use kelvin_engine::pcb::layer::{Lset, PCB_LAYER_ID_COUNT};
use kelvin_engine::pcb::pad::{ZoneLayerOverride, ZoneLayerOverrides};
use kelvin_engine::pcb::padstack::Teardrop;

pub use dimension::{new_dimension, pack_dimension, unpack_dimension};
pub use footprint::{adopt_arc_center, adopt_stored_arc_centers, adopt_stored_groups, adopt_stored_unpacked_details, pack_definition, pack_footprint, pack_pad, unpack_footprint, unpack_pad};
pub use footprint_update::{changes_side, update_footprint, USE_FLIP};
pub use graphics::{pack_board_shape, pack_board_text, pack_board_text_box, pack_field, unpack_board_shape, unpack_board_text, unpack_board_text_box, unpack_field};
pub use items::{pack_drawing, pack_group, pack_point, unpack_barcode, unpack_drawing, unpack_group, unpack_point};
pub use track::{pack_arc, pack_padstack, pack_track, pack_via, unpack_arc, unpack_padstack, unpack_track, unpack_via};
pub use zone::{pack_zone, unpack_zone};

use crate::enums::{layer_from_proto, layer_to_proto};
use crate::kiapi::board::types as bt;
use crate::kiapi::common::types as ct;
use crate::utils::{OutOfRange, pack_distance, pack_kiid, unpack_distance};

pub struct BoardCtx<'a> {
    pub board: &'a Board,
    pub board_uuid: Kiid,
    parent_group: HashMap<Kiid, Kiid>,
    group_locked: HashMap<Kiid, bool>,
}

impl<'a> BoardCtx<'a> {
    pub fn new(board: &'a Board, board_uuid: Kiid) -> BoardCtx<'a> {
        let mut parent_group = HashMap::new();
        let mut group_locked = HashMap::new();
        for group in &board.groups {
            group_locked.insert(group.uuid, group.locked);
            parent_group.extend(group.members.iter().map(|member| (*member, group.uuid)));
        }
        for generator in &board.generators {
            group_locked.insert(generator.uuid, generator.locked);
            parent_group.extend(generator.members.iter().map(|member| (*member, generator.uuid)));
        }
        for footprint in &board.footprints {
            for group in &footprint.groups {
                group_locked.insert(group.uuid, group.locked);
                parent_group.extend(group.members.iter().map(|member| (*member, group.uuid)));
            }
        }
        BoardCtx { board, board_uuid, parent_group, group_locked }
    }

    pub fn is_locked(&self, uuid: Kiid, own: bool) -> bool {
        let mut current = uuid;
        for _ in 0..=self.group_locked.len() {
            let Some(group) = self.parent_group.get(&current) else { break };
            if self.group_locked[group] {
                return true;
            }
            current = *group;
        }
        own
    }

    pub fn parent_group(&self, uuid: Kiid) -> Option<Kiid> {
        self.parent_group.get(&uuid).copied()
    }

    pub fn board_parent(&self) -> Option<ct::Kiid> {
        pack_kiid(self.board_uuid)
    }

    pub fn pack_net(&self, code: i32) -> Option<bt::Net> {
        Some(bt::Net { code: None, name: self.board.net_name(code).to_owned() })
    }
}

pub struct Nets<'a>(pub &'a mut Vec<String>);

impl Nets<'_> {
    pub fn unpack(&mut self, net: Option<&bt::Net>) -> i32 {
        let name = net.map_or("", |net| net.name.as_str());
        if let Some(code) = self.0.iter().position(|existing| existing == name) {
            return code as i32;
        }
        self.0.push(name.to_owned());
        self.0.len() as i32 - 1
    }
}

pub fn pack_layer_set(set: Lset) -> Vec<i32> {
    set.seq().map(layer_to_proto).collect()
}

pub fn unpack_layer_set(layers: &[i32]) -> Lset {
    let mut set = Lset::EMPTY;
    for &value in layers {
        if !(0..PCB_LAYER_ID_COUNT).contains(&value) {
            continue;
        }
        let layer = layer_from_proto(value);
        if layer.0 >= 0 && layer.0 < PCB_LAYER_ID_COUNT {
            set.set(layer);
        }
    }
    set
}

pub fn pack_teardrop(params: &Teardrop) -> bt::PadTeardropSettings {
    let mode = if params.enabled { bt::PadTeardropMode::PtmEnabled } else { bt::PadTeardropMode::PtmDisabled };
    bt::PadTeardropSettings {
        mode: mode as i32,
        curved_edges: params.curved_edges,
        allow_multiple_track_segments: params.allow_two_tracks,
        prefer_zone_connection: !params.on_pads_in_zones,
        max_length: pack_distance(params.max_len),
        max_width: pack_distance(params.max_width),
        best_length_ratio: params.best_length_ratio,
        best_width_ratio: params.best_width_ratio,
        max_track_width_ratio: params.filter_ratio,
    }
}

pub fn unpack_teardrop(params: &mut Teardrop, proto: &bt::PadTeardropSettings) -> Result<(), OutOfRange> {
    params.enabled = proto.mode() == bt::PadTeardropMode::PtmEnabled;
    params.curved_edges = proto.curved_edges;
    params.allow_two_tracks = proto.allow_multiple_track_segments;
    params.on_pads_in_zones = !proto.prefer_zone_connection;
    params.max_len = unpack_distance(proto.max_length.as_ref(), "max_length")?;
    params.max_width = unpack_distance(proto.max_width.as_ref(), "max_width")?;
    params.best_length_ratio = proto.best_length_ratio;
    params.best_width_ratio = proto.best_width_ratio;
    params.filter_ratio = proto.max_track_width_ratio;
    Ok(())
}

pub fn pack_zone_layer_overrides(overrides: &ZoneLayerOverrides) -> Vec<bt::ZoneLayerOverrideEntry> {
    overrides
        .iter()
        .filter_map(|(layer, value)| {
            let proto = match value {
                ZoneLayerOverride::ForceFlashed => bt::ZoneLayerOverride::ZloForceFlashed,
                ZoneLayerOverride::ForceNoZoneConnection => bt::ZoneLayerOverride::ZloForceNoZoneConnection,
                ZoneLayerOverride::None => return None,
            };
            Some(bt::ZoneLayerOverrideEntry { layer: layer_to_proto(layer), r#override: proto as i32 })
        })
        .collect()
}

pub fn unpack_zone_layer_overrides(overrides: &mut ZoneLayerOverrides, entries: &[bt::ZoneLayerOverrideEntry]) {
    for entry in entries {
        let value = match entry.r#override() {
            bt::ZoneLayerOverride::ZloForceFlashed => ZoneLayerOverride::ForceFlashed,
            bt::ZoneLayerOverride::ZloForceNoZoneConnection => ZoneLayerOverride::ForceNoZoneConnection,
            _ => ZoneLayerOverride::None,
        };
        overrides.insert(layer_from_proto(entry.layer), value);
    }
}

fn embedded_file_type_to_proto(value: EmbeddedFileType) -> ct::EmbeddedFileType {
    match value {
        EmbeddedFileType::Font => ct::EmbeddedFileType::EftFont,
        EmbeddedFileType::Model => ct::EmbeddedFileType::EftModel,
        EmbeddedFileType::Worksheet => ct::EmbeddedFileType::EftWorksheet,
        EmbeddedFileType::Datasheet => ct::EmbeddedFileType::EftDatasheet,
        EmbeddedFileType::Other => ct::EmbeddedFileType::EftOther,
    }
}

fn embedded_file_type_from_proto(value: ct::EmbeddedFileType) -> EmbeddedFileType {
    match value {
        ct::EmbeddedFileType::EftFont => EmbeddedFileType::Font,
        ct::EmbeddedFileType::EftModel => EmbeddedFileType::Model,
        ct::EmbeddedFileType::EftWorksheet => EmbeddedFileType::Worksheet,
        ct::EmbeddedFileType::EftDatasheet => EmbeddedFileType::Datasheet,
        _ => EmbeddedFileType::Other,
    }
}

pub fn pack_embedded_files(files: &EmbeddedFiles) -> ct::EmbeddedFiles {
    let files = files
        .iter()
        .filter(|(_, file)| !file.compressed_encoded_data.is_empty())
        .map(|(name, file)| ct::EmbeddedFile {
            name: name.clone(),
            r#type: embedded_file_type_to_proto(file.file_type) as i32,
            data: file.compressed_encoded_data.clone().into_bytes(),
            data_hash: file.data_hash.clone(),
        })
        .collect();
    ct::EmbeddedFiles { files }
}

pub fn unpack_embedded_files(proto: ct::EmbeddedFiles) -> Option<EmbeddedFiles> {
    let mut files = EmbeddedFiles::new();
    for file in proto.files {
        let file_type = embedded_file_type_from_proto(file.r#type());
        let data = String::from_utf8(file.data).ok()?;
        kelvin_engine::pcb::embedded::add_file(
            &mut files,
            EmbeddedFile {
                name: file.name,
                file_type,
                compressed_encoded_data: data,
                data_hash: file.data_hash,
            },
        );
    }
    Some(files)
}
