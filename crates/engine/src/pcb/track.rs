// Port of KiCad 10.0.8 pcbnew/pcb_track.cpp, with parsePCB_TRACK, parseARC, parsePCB_VIA and parseViastack from pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp and format( const PCB_TRACK* ) of pcb_io_kicad_sexpr.cpp.

use crate::geom::V2;
use crate::kiid::Kiid;

use super::board::Board;
use super::legacy_settings::LegacySettings;
use super::item::{PCB_ARC_T, PCB_TRACE_T, PCB_VIA_T};
use super::layer::*;
use super::lexer::{Result, Tok};
use super::out::{iu, quote, xy, Out, CTL_OMIT_PAD_NETS};
use super::pad::{ZoneLayerOverride, ZoneLayerOverrides};
use super::padstack::{PadShape, Padstack, PadstackMode, Teardrop, UnconnectedLayerMode, INNER_LAYERS};
use super::parser::Parser;
use super::shared::Shared;
use super::units::mm_to_iu;

pub const UNDEFINED_DRILL_DIAMETER: i32 = -1;
pub const DEFAULT_VIA_DRILL: i32 = 300_000;
pub const DEFAULT_UVIA_DRILL: i32 = 100_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub start: V2,
    pub mid: Option<V2>,
    pub end: V2,
    pub width: i32,
    pub layer: PcbLayerId,
    pub has_solder_mask: bool,
    pub local_solder_mask_margin: Option<i32>,
    pub net: i32,
    pub locked: bool,
    pub uuid: Kiid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViaType {
    Through,
    Blind,
    Buried,
    Micro,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Via {
    pub pos: V2,
    pub via_type: ViaType,
    pub padstack: Shared<Padstack>,
    pub net: i32,
    pub locked: bool,
    pub is_free: bool,
    pub zone_layer_overrides: ZoneLayerOverrides,
    pub teardrop: Teardrop,
    pub uuid: Kiid,
}

pub(crate) fn share_via_padstacks(board: &mut super::board::Board) {
    let mut seen: std::collections::HashMap<String, Shared<Padstack>> = std::collections::HashMap::new();
    for track in &mut board.tracks {
        if let BoardTrack::Via(via) = track {
            match seen.entry(format!("{:?}", via.padstack)) {
                std::collections::hash_map::Entry::Occupied(kept) => via.padstack = kept.get().clone(),
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(via.padstack.clone());
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum BoardTrack {
    Track(Track),
    Via(Via),
}

impl BoardTrack {
    fn kicad_type(&self) -> i32 {
        match self {
            BoardTrack::Track(track) if track.mid.is_some() => PCB_ARC_T,
            BoardTrack::Track(_) => PCB_TRACE_T,
            BoardTrack::Via(_) => PCB_VIA_T,
        }
    }

    pub fn layer(&self) -> PcbLayerId {
        match self {
            BoardTrack::Track(track) => track.layer,
            BoardTrack::Via(via) => via.padstack.drill.start,
        }
    }

    pub fn layer_set(&self, copper_count: i32, tent_front: bool, tent_back: bool) -> Lset {
        match self {
            BoardTrack::Via(via) => via.layer_set(copper_count, tent_front, tent_back),
            BoardTrack::Track(track) => track.layer_set(),
        }
    }

    pub fn net(&self) -> i32 {
        match self {
            BoardTrack::Track(track) => track.net,
            BoardTrack::Via(via) => via.net,
        }
    }

    pub fn uuid(&self) -> Kiid {
        match self {
            BoardTrack::Track(track) => track.uuid,
            BoardTrack::Via(via) => via.uuid,
        }
    }
}

impl Track {
    pub fn layer_set(&self) -> Lset {
        let mut layers = Lset::of(&[self.layer]);
        if self.has_solder_mask {
            if self.layer == F_CU {
                layers.set(F_MASK);
            } else if self.layer == B_CU {
                layers.set(B_MASK);
            }
        }
        layers
    }
}

pub fn cmp_tracks(a: &&BoardTrack, b: &&BoardTrack) -> bool {
    if a.net() != b.net() {
        return a.net() < b.net();
    }
    if a.layer() != b.layer() {
        return a.layer() < b.layer();
    }
    if a.kicad_type() != b.kicad_type() {
        return a.kicad_type() < b.kicad_type();
    }
    a.uuid() < b.uuid()
}

pub(crate) fn layer_range(start: PcbLayerId, stop: PcbLayerId, copper_count: i32) -> Vec<PcbLayerId> {
    let count = copper_count.max(2);
    let last_inner = F_CU.0 + 2 * (count - 2) + 2;
    let next = |layer: i32, reverse: bool| -> i32 {
        if reverse {
            if layer == B_CU.0 {
                if count == 2 { F_CU.0 } else { last_inner }
            } else if layer == stop.0 || layer == UNDEFINED_LAYER.0 {
                UNDEFINED_LAYER.0
            } else if layer == IN1_CU.0 {
                F_CU.0
            } else {
                layer - 2
            }
        } else if layer == F_CU.0 && count == 2 {
            B_CU.0
        } else if layer == stop.0 || layer == UNDEFINED_LAYER.0 {
            UNDEFINED_LAYER.0
        } else if layer == last_inner {
            B_CU.0
        } else if layer == F_CU.0 {
            IN1_CU.0
        } else {
            layer + 2
        }
    };
    let reverse = (start == B_CU && stop != B_CU) || !(stop == B_CU || stop.0 >= start.0);
    let end = next(stop.0, false);
    let mut layers = Vec::new();
    let mut layer = start.0;
    while layer != end && layers.len() < PCB_LAYER_ID_COUNT as usize {
        layers.push(PcbLayerId(layer));
        layer = next(layer, reverse);
    }
    layers
}

pub fn is_copper_layer_lower_than(a: PcbLayerId, b: PcbLayerId) -> bool {
    if a == b {
        return false;
    }
    if a == B_CU {
        return true;
    }
    if b == B_CU {
        return false;
    }
    a > b
}

impl Via {
    pub fn new() -> Via {
        let mut padstack = Padstack::new();
        padstack.drill.size = V2 { x: UNDEFINED_DRILL_DIAMETER, y: UNDEFINED_DRILL_DIAMETER };
        padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Circle;
        Via {
            pos: V2::default(),
            via_type: ViaType::Through,
            padstack: padstack.into(),
            net: 0,
            locked: false,
            is_free: false,
            zone_layer_overrides: ZoneLayerOverrides::default(),
            teardrop: Teardrop::default(),
            uuid: Kiid::random(),
        }
    }

    pub fn sanitize_layers(&mut self, copper_count: i32) {
        let drill = &mut self.padstack.drill;
        if self.via_type == ViaType::Through {
            drill.start = F_CU;
            drill.end = B_CU;
        }
        if !is_copper_layer_lower_than(drill.end, drill.start) {
            std::mem::swap(&mut drill.start, &mut drill.end);
        }
        let copper = Lset::all_cu_mask(copper_count);
        let padstack = &mut *self.padstack;
        for backdrill in [&mut padstack.secondary_drill, &mut padstack.tertiary_drill] {
            for layer in [&mut backdrill.start, &mut backdrill.end] {
                if *layer != UNDEFINED_LAYER && (!layer.is_copper() || (copper_count > 0 && !copper.contains(*layer))) {
                    *layer = UNDEFINED_LAYER;
                }
            }
            if backdrill.end == UNDEFINED_LAYER {
                backdrill.size = V2::default();
            }
        }
    }

    pub fn layer_set(&self, copper_count: i32, tent_front: bool, tent_back: bool) -> Lset {
        let drill = &self.padstack.drill;
        let mut layers = Lset::EMPTY;
        if drill.start.0 < 0 {
            return layers;
        }
        if self.via_type == ViaType::Through {
            layers = Lset::all_cu_mask(copper_count);
        } else {
            for layer in layer_range(drill.start, drill.end, copper_count).into_iter().take(copper_count.max(1) as usize) {
                layers.set(layer);
            }
        }
        if !self.padstack.front_mask.unwrap_or(tent_front) && layers.contains(F_CU) {
            layers.set(F_MASK);
        }
        if !self.padstack.back_mask.unwrap_or(tent_back) && layers.contains(B_CU) {
            layers.set(B_MASK);
        }
        layers
    }

    pub fn drill_value(&self, legacy: &LegacySettings, net_name: &str) -> i32 {
        match self.padstack.drill.size.x {
            drill if drill > 0 => drill,
            _ => legacy.via_drill(net_name, self.via_type == ViaType::Micro),
        }
    }

    pub fn layer_pair(&self) -> (PcbLayerId, PcbLayerId) {
        if self.via_type == ViaType::Through {
            return (F_CU, B_CU);
        }
        let (mut top, mut bottom) = (self.padstack.drill.start, self.padstack.drill.end);
        if !is_copper_layer_lower_than(bottom, top) {
            std::mem::swap(&mut top, &mut bottom);
        }
        (top, bottom)
    }
}

pub(crate) fn via_layer_set(board: &Board, via: &Via) -> Lset {
    via.layer_set(board.copper_layer_count, board.design.tent_vias_front, board.design.tent_vias_back)
}

impl Parser<'_> {
    fn copper_count(&self) -> i32 {
        self.board.as_ref().map_or(MAX_CU_LAYERS, |b| b.copper_layer_count)
    }

    pub fn parse_track(&mut self, is_arc: bool) -> Result<Option<Track>> {
        let mut track = Track {
            start: V2::default(),
            mid: is_arc.then(V2::default),
            end: V2::default(),
            width: mm_to_iu(0.2),
            layer: F_CU,
            has_solder_mask: false,
            local_solder_mask_margin: None,
            net: 0,
            locked: false,
            uuid: Kiid::random(),
        };
        loop {
            let mut tok = self.next()?;
            if tok == Tok::Right {
                break;
            }
            if self.is("locked") {
                track.locked = true;
                tok = self.next()?;
            }
            if tok != Tok::Left {
                return Err(self.lx.expecting("("));
            }
            self.next()?;
            let key = self.keyword();
            match key.as_str() {
                "start" | "end" => {
                    let point = V2 { x: self.parse_board_units(&key)?, y: self.parse_board_units(&key)? };
                    if key == "start" {
                        track.start = point;
                    } else {
                        track.end = point;
                    }
                    self.need_right()?;
                }
                "mid" if is_arc => {
                    track.mid = Some(V2 { x: self.parse_board_units("mid x")?, y: self.parse_board_units("mid y")? });
                    self.need_right()?;
                }
                "width" => track.width = self.closing(|p| p.parse_board_units("width"))?,
                "layer" => track.layer = self.closing(Self::parse_board_item_layer)?,
                "layers" => {
                    let mask = self.parse_layers_for_cu_item_with_soldermask()?;
                    for layer in mask.seq() {
                        if layer.is_copper() {
                            track.layer = layer;
                        } else if layer == F_MASK || layer == B_MASK {
                            track.has_solder_mask = true;
                        }
                    }
                }
                "solder_mask_margin" => track.local_solder_mask_margin = Some(self.closing(|p| p.parse_board_units("local solder mask margin value"))?),
                "net" => track.net = self.parse_net(track.layer.is_copper())?.unwrap_or(-1),
                "tstamp" | "uuid" => track.uuid = self.parse_uuid()?,
                "status" => {
                    self.lx.parse_hex()?;
                    self.need_right()?;
                }
                "locked" => track.locked = self.parse_maybe_absent_bool(true)?,
                _ if is_arc => return Err(self.lx.expecting("start, mid, end, width, layer, solder_mask_margin, net, tstamp, uuid or status")),
                _ => return Err(self.lx.expecting("start, end, width, layer, solder_mask_margin, net, tstamp, uuid or locked")),
            }
        }
        Ok(track.layer.is_copper().then_some(track))
    }

    pub fn parse_via(&mut self) -> Result<Via> {
        let copper_count = self.copper_count();
        let mut via = Via::new();
        if self.required_version < 20250228 {
            let ps = &mut via.padstack;
            (ps.front_covering, ps.back_covering, ps.front_plugging, ps.back_plugging) = (Some(false), Some(false), Some(false), Some(false));
            (ps.drill.is_filled, ps.drill.is_capped) = (Some(false), Some(false));
        }
        loop {
            let mut tok = self.next()?;
            if tok == Tok::Right {
                break;
            }
            if self.is("locked") {
                via.locked = true;
                tok = self.next()?;
            }
            if tok == Tok::Left {
                self.next()?;
            }
            let key = self.keyword();
            match key.as_str() {
                "blind" | "buried" | "micro" => {
                    via.via_type = match key.as_str() {
                        "blind" => ViaType::Blind,
                        "buried" => ViaType::Buried,
                        _ => ViaType::Micro,
                    };
                    via.sanitize_layers(copper_count);
                }
                "at" => {
                    via.pos = V2 { x: self.parse_board_units("start x")?, y: self.parse_board_units("start y")? };
                    self.need_right()?;
                }
                "size" => {
                    let width = self.parse_board_units("via width")?;
                    via.padstack.copper_layer_mut(F_CU).shape.size = V2 { x: width, y: width };
                    self.need_right()?;
                }
                "drill" => {
                    let drill = self.parse_board_units("drill diameter")?;
                    via.padstack.drill.size = V2 { x: drill, y: drill };
                    self.need_right()?;
                }
                "layers" => {
                    let first = self.parse_board_item_layer()?;
                    let second = self.parse_board_item_layer()?;
                    via.padstack.drill.start = first;
                    via.padstack.drill.end = second;
                    via.sanitize_layers(copper_count);
                    self.need_right()?;
                }
                "net" => via.net = self.parse_net(true)?.unwrap_or(-1),
                "remove_unused_layers" => {
                    if self.parse_maybe_absent_bool(true)? {
                        via.padstack.set_remove_unconnected(true);
                    }
                }
                "keep_end_layers" => {
                    if self.parse_maybe_absent_bool(true)? {
                        via.padstack.set_keep_start_end(true);
                    }
                }
                "start_end_only" => {
                    if self.parse_maybe_absent_bool(true)? {
                        via.padstack.unconnected_layer_mode = UnconnectedLayerMode::StartEndOnly;
                    }
                }
                "zone_layer_connections" => {
                    for layer in via.layer_set(copper_count, false, false).and(Lset::all_cu()).seq() {
                        via.zone_layer_overrides.insert(layer, ZoneLayerOverride::ForceNoZoneConnection);
                    }
                    while self.next()? != Tok::Right {
                        let layer = self.look_up_layer();
                        if !layer.is_copper() {
                            return Err(self.lx.expecting("copper layer name"));
                        }
                        via.zone_layer_overrides.insert(layer, ZoneLayerOverride::ForceFlashed);
                    }
                }
                "padstack" => self.parse_viastack(&mut via.padstack)?,
                "teardrops" => self.parse_teardrop_parameters(&mut via.teardrop)?,
                "tenting" => (via.padstack.front_mask, via.padstack.back_mask) = self.parse_front_back_opt_bool(true)?,
                "covering" => (via.padstack.front_covering, via.padstack.back_covering) = self.parse_front_back_opt_bool(false)?,
                "plugging" => (via.padstack.front_plugging, via.padstack.back_plugging) = self.parse_front_back_opt_bool(false)?,
                "filling" | "capping" => {
                    let value = self.parse_opt_bool()?;
                    if key == "filling" {
                        via.padstack.drill.is_filled = value;
                    } else {
                        via.padstack.drill.is_capped = value;
                    }
                    self.need_right()?;
                }
                "tstamp" | "uuid" => via.uuid = self.parse_uuid()?,
                "status" => {
                    self.lx.parse_hex()?;
                    self.need_right()?;
                }
                "locked" => via.locked = self.parse_maybe_absent_bool(true)?,
                "free" => via.is_free = self.parse_maybe_absent_bool(true)?,
                "backdrill" => self.parse_drill_layers(&mut via.padstack.secondary_drill, "backdrill size")?,
                "tertiary_drill" => self.parse_drill_layers(&mut via.padstack.tertiary_drill, "tertiary drill size")?,
                "front_post_machining" => self.parse_post_machining(&mut via.padstack.front_post_machining)?,
                "back_post_machining" => self.parse_post_machining(&mut via.padstack.back_post_machining)?,
                _ => {
                    return Err(self.lx.expecting(
                        "blind, micro, at, size, drill, layers, net, free, tstamp, uuid, status, teardrops, backdrill, tertiary_drill, front_post_machining, or back_post_machining",
                    ))
                }
            }
        }
        Ok(via)
    }

    fn parse_viastack(&mut self, padstack: &mut Padstack) -> Result<()> {
        while self.next_list()? {
            if self.is("mode") {
                self.next()?;
                padstack.mode = if self.is("front_inner_back") {
                    PadstackMode::FrontInnerBack
                } else if self.is("custom") {
                    PadstackMode::Custom
                } else {
                    return Err(self.lx.expecting("front_inner_back or custom"));
                };
                self.need_right()?;
            } else if self.is("layer") {
                self.next()?;
                let layer = if self.lx.text() == "Inner" {
                    if padstack.mode != PadstackMode::FrontInnerBack {
                        return Err(self.lx.error("Invalid padstack layer"));
                    }
                    INNER_LAYERS
                } else {
                    self.look_up_layer()
                };
                if !layer.is_copper() {
                    return Err(self.lx.error(format!("Invalid padstack layer '{}'", self.lx.text())));
                }
                while self.next_list()? {
                    if !self.is("size") {
                        return Err(self.lx.expecting("size"));
                    }
                    let diameter = self.parse_board_units("via width")?;
                    padstack.copper_layer_mut(layer).shape.size = V2 { x: diameter, y: diameter };
                    self.need_right()?;
                }
            } else {
                return Err(self.lx.expecting("mode or layer"));
            }
        }
        Ok(())
    }
}

impl Out<'_> {
    pub fn format_track(&mut self, track: &BoardTrack, board_cu_stack: &[PcbLayerId]) {
        match track {
            BoardTrack::Via(via) => self.format_via(via, board_cu_stack),
            BoardTrack::Track(track) => {
                match track.mid {
                    Some(mid) => self.print(&format!(
                        "(arc (start {}) (mid {}) (end {}) (width {})",
                        xy(track.start),
                        xy(mid),
                        xy(track.end),
                        iu(track.width)
                    )),
                    None => self.print(&format!("(segment (start {}) (end {}) (width {})", xy(track.start), xy(track.end), iu(track.width))),
                }
                if track.locked || self.group_locked.contains(&track.uuid) {
                    self.format_bool("locked", true);
                }
                let layers = track.layer_set();
                if layers.count() > 1 {
                    self.format_layers(layers, false, false);
                } else {
                    self.format_layer(track.layer, false);
                }
                if let Some(margin) = track.local_solder_mask_margin.filter(|_| track.has_solder_mask && track.layer.is_external_copper()) {
                    self.print(&format!("(solder_mask_margin {})", iu(margin)));
                }
                self.format_track_tail(track.net, &track.uuid);
            }
        }
    }

    fn format_track_tail(&mut self, net: i32, uuid: &Kiid) {
        if self.ctl & CTL_OMIT_PAD_NETS == 0 {
            let name = quote(self.net_name(net));
            self.print(&format!("(net {name})"));
        }
        self.format_uuid(uuid);
        self.print(")");
    }

    fn format_via(&mut self, via: &Via, board_cu_stack: &[PcbLayerId]) {
        let ps = &via.padstack;
        self.print("(via");
        match via.via_type {
            ViaType::Through => {}
            ViaType::Blind => self.print(" blind "),
            ViaType::Buried => self.print(" buried "),
            ViaType::Micro => self.print(" micro "),
        }
        self.print(&format!("(at {}) (size {})", xy(via.pos), iu(ps.copper_layer(F_CU).shape.size.x)));
        let drill = match (ps.drill.size.x, self.legacy) {
            (UNDEFINED_DRILL_DIAMETER, Some(legacy)) => via.drill_value(legacy, self.net_name(via.net)),
            (UNDEFINED_DRILL_DIAMETER, None) => via.drill_value(&LegacySettings::default(), ""),
            (stored, _) => stored,
        };
        self.print(&format!("(drill {})", iu(drill)));
        self.format_extra_drilling(ps);
        let (top, bottom) = via.layer_pair();
        self.print(&format!("(layers {} {})", quote(&top.name()), quote(&bottom.name())));
        match ps.unconnected_layer_mode {
            UnconnectedLayerMode::RemoveAll => {
                self.format_bool("remove_unused_layers", true);
                self.format_bool("keep_end_layers", false);
            }
            UnconnectedLayerMode::RemoveExceptStartAndEnd => {
                self.format_bool("remove_unused_layers", true);
                self.format_bool("keep_end_layers", true);
            }
            UnconnectedLayerMode::StartEndOnly => self.format_bool("start_end_only", true),
            UnconnectedLayerMode::KeepAll => {}
        }
        if via.locked || self.group_locked.contains(&via.uuid) {
            self.format_bool("locked", true);
        }
        if via.is_free {
            self.format_bool("free", true);
        }
        if ps.remove_unconnected() {
            self.print("(zone_layer_connections");
            for layer in board_cu_stack {
                if via.zone_layer_overrides.get(*layer) == Some(ZoneLayerOverride::ForceFlashed) {
                    self.print(&format!(" {}", quote(&layer.name())));
                }
            }
            self.print(")");
        }
        for (key, front, back) in [
            ("tenting", ps.front_mask, ps.back_mask),
            ("capping", None, None),
            ("covering", ps.front_covering, ps.back_covering),
            ("plugging", ps.front_plugging, ps.back_plugging),
            ("filling", None, None),
        ] {
            match key {
                "capping" | "filling" => {
                    let value = if key == "capping" { ps.drill.is_capped } else { ps.drill.is_filled };
                    if value.is_some() {
                        self.format_opt_bool(key, value);
                    }
                }
                _ if front.is_some() || back.is_some() => {
                    self.print(&format!(" ({key} "));
                    self.format_opt_bool("front", front);
                    self.format_opt_bool("back", back);
                    self.print(")");
                }
                _ => {}
            }
        }
        if ps.mode != PadstackMode::Normal {
            self.print("(padstack");
            if ps.mode == PadstackMode::FrontInnerBack {
                self.print("(mode front_inner_back)");
                self.print(&format!("(layer \"Inner\"(size {}))", iu(ps.copper_layer(INNER_LAYERS).shape.size.x)));
                self.print(&format!("(layer \"B.Cu\"(size {}))", iu(ps.copper_layer(B_CU).shape.size.x)));
            } else {
                self.print("(mode custom)");
                for layer in copper_stack(self.copper_layer_count.unwrap_or(MAX_CU_LAYERS)) {
                    if layer == F_CU {
                        continue;
                    }
                    self.print(&format!("(layer {}(size {}))", quote(&layer.name()), iu(ps.copper_layer(layer).shape.size.x)));
                }
            }
            self.print(")");
        }
        if via.teardrop != Teardrop::default() {
            self.format_teardrop_parameters(&via.teardrop);
        }
        self.format_track_tail(via.net, &via.uuid);
    }
}

#[cfg(test)]
mod tests {
    use super::{BoardTrack, Via};
    use crate::pcb::shared::Shared;

    #[test]
    fn vias_of_one_specification_share_a_padstack_until_one_changes() {
        let via = |x: i32, size: &str| format!("(via (at {x} 10) (size {size}) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 0) (uuid \"00000000-0000-4000-8000-0000000000{x:02}\"))");
        let text = format!("(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") {} {} {})", via(10, "0.6"), via(20, "0.6"), via(30, "0.8"));
        let mut board = crate::pcb::parse_board(&text).unwrap();
        let written = crate::pcb::write_board(&board);
        let of = |track: &BoardTrack| -> Via {
            let BoardTrack::Via(via) = track else { panic!("a via") };
            via.clone()
        };
        let vias: Vec<Via> = board.tracks.iter().map(of).collect();
        assert!(Shared::ptr_eq(&vias[0].padstack, &vias[1].padstack));
        assert!(!Shared::ptr_eq(&vias[0].padstack, &vias[2].padstack));
        let BoardTrack::Via(first) = &mut board.tracks[0] else { panic!("a via") };
        first.padstack.drill.size.x += 1;
        let after: Vec<Via> = board.tracks.iter().map(of).collect();
        assert_eq!(after[1].padstack, vias[1].padstack);
        assert_ne!(after[0].padstack, after[1].padstack);
        assert_ne!(written, crate::pcb::write_board(&board));
    }
}
