// Port of KiCad 10.0.8 pcbnew/router/pns_kicad_iface.cpp (PNS_KICAD_IFACE_BASE::inheritTrackWidth and ImportSizes),
// with the current-size choice of pcbnew/board_design_settings.cpp (UseNetClassTrack, GetCurrentTrackWidth and the
// other current sizes).

use crate::geom::seg::Seg;
use crate::geom::vector2d::V2D;
use crate::geom::V2;
use crate::pcb::netclass::NetClass;
use crate::pcb::units::mm_to_iu;
use crate::project::project_file::ProjectFile;
use crate::router::pns_item::{Item, ItemId, ItemRef, NetHandle, ARC_T, SEGMENT_T, SOLID_T, VIA_T};
use crate::router::pns_layerset::PnsLayerRange;
use crate::router::pns_node::{Constraint, ConstraintType, RuleResolver, World};
use crate::router::pns_segment::Segment;
use crate::router::pns_sizes_settings::SizesSettings;
use crate::router::pns_via::{Via, ViaType};

use super::KicadIface;

impl KicadIface<'_> {
    pub fn inherit_track_width(&self, world: &World<'_>, item: ItemRef<'_>, start_position: V2) -> Option<i32> {
        let try_get_track_width = |i: ItemRef<'_>| match i.kind() {
            SEGMENT_T | ARC_T => i.width(),
            _ => -1,
        };

        let item_track_width = try_get_track_width(item);
        if item_track_width > 0 {
            return Some(item_track_width);
        }

        let p = match item.kind() {
            VIA_T | SOLID_T => item.anchor(0),
            _ => return None,
        };

        let node = item.owning_node(world).expect("an item that inherits a width belongs to a node");
        let jt = world.find_joint_for(node, p, &item).expect("a pad or via has a joint at its position");
        let linked: Vec<ItemId> = jt
            .link_list()
            .iter()
            .copied()
            .filter(|id| Some(*id) != item.id)
            .filter(|id| world.item(*id).of_kind(SEGMENT_T | ARC_T))
            .collect();

        if linked.is_empty() {
            return None;
        }

        let start_layer = self.start_layer.get();

        if start_position != V2::ZERO {
            let mut closest = None;
            let mut min_dist = i64::MAX;

            for id in &linked {
                let li = world.item(*id);
                if li.layer() != start_layer {
                    continue;
                }
                let anchor0 = li.anchor(0);
                let anchor1 = li.anchor(1);
                let other_end = if (anchor0 - p).squared_euclidean_norm() > (anchor1 - p).squared_euclidean_norm() { anchor0 } else { anchor1 };
                let dist = (other_end - start_position).squared_euclidean_norm();
                if dist < min_dist {
                    min_dist = dist;
                    closest = Some(li);
                }
            }

            if let Some(closest) = closest {
                let w = try_get_track_width(closest);
                if w > 0 {
                    return Some(w);
                }
            }
        }

        let mut min_current_layer = i32::MAX;
        let mut min_all_layers = i32::MAX;

        for id in &linked {
            let li = world.item(*id);
            let w = try_get_track_width(li);
            if w > 0 {
                min_all_layers = min_all_layers.min(w);
                if li.layer() == start_layer {
                    min_current_layer = min_current_layer.min(w);
                }
            }
        }

        if min_all_layers == i32::MAX {
            return None;
        }

        Some(if min_current_layer < i32::MAX { min_current_layer } else { min_all_layers })
    }

    fn query_dummy(&self, ty: ConstraintType, a: &Item, b: Option<&Item>, layer: i32, constraint: &mut Constraint) -> bool {
        self.resolver.query_constraint(ty, Some(a.as_ref()), b.map(Item::as_ref), layer, constraint)
    }

    pub fn width_rule_min(&self, net: NetHandle, at: V2, layer: i32) -> Option<i32> {
        let mut segment = Segment::new(Seg::new(at, at), net);
        segment.base.layers = PnsLayerRange::new(layer, layer);
        let mut constraint = Constraint::default();
        let found = self.query_dummy(ConstraintType::Width, &Item::Segment(segment), None, layer, &mut constraint);
        (found && constraint.value.has_min()).then(|| constraint.value.min())
    }

    pub fn import_sizes(
        &self,
        world: &World<'_>,
        sizes: &mut SizesSettings,
        start_item: Option<ItemRef<'_>>,
        start_position: V2D,
    ) -> bool {
        let bds = self.design_settings();
        let default = &self.rules.net_settings().default_net_class;
        let mut constraint = Constraint::default();

        if let Some(item) = start_item {
            if self.start_layer.get() < 0 {
                self.start_layer.set(item.layer());
            }
        }
        let start_layer = self.start_layer.get();

        sizes.clearance = bds.min_clearance;
        sizes.min_clearance = bds.min_clearance;
        sizes.clearance_source = "board minimum clearance".to_string();

        let mut start_anchor = 0;
        let start_pos_int = V2::new(start_position.x as i32, start_position.y as i32);

        if let Some(item) = start_item.filter(|i| i.kind() == SEGMENT_T) {
            let anchor0_distance = start_pos_int.distance(item.anchor(0));
            let anchor1_distance = start_pos_int.distance(item.anchor(1));
            if anchor1_distance < anchor0_distance {
                start_anchor = 1;
            }
        }

        let dummy_track = |net: NetHandle, anchor: V2| {
            let mut segment = Segment::new(Seg::new(anchor, anchor), net);
            segment.base.layers = PnsLayerRange::new(start_layer, start_layer);
            Item::Segment(segment)
        };

        if let Some(item) = start_item {
            let dummy = dummy_track(item.net(), item.anchor(start_anchor));
            if self.query_dummy(ConstraintType::Clearance, &dummy, None, start_layer, &mut constraint)
                && constraint.value.min() >= bds.min_clearance
            {
                sizes.clearance = constraint.value.min();
                sizes.clearance_source = constraint.rule_name.clone();
            }
        }

        let mut track_width = bds.track_min_width;
        let mut found = false;
        sizes.width_source = "board minimum track width".to_string();

        let choice = self.size_choice.borrow();

        if choice.use_connected_track_width && !choice.temp_override_track_width {
            if let Some(item) = start_item {
                if let Some(w) = self.inherit_track_width(world, item, start_pos_int) {
                    track_width = w;
                    found = true;
                    sizes.width_source = "existing track".to_string();
                }
            }
        }

        if !found && choice.use_net_class_track() {
            if let Some(item) = start_item {
                let dummy = dummy_track(item.net(), item.anchor(start_anchor));
                if self.query_dummy(ConstraintType::Width, &dummy, None, start_layer, &mut constraint) {
                    track_width = track_width.max(constraint.value.opt());
                    found = true;
                    if track_width == constraint.value.opt() {
                        sizes.width_source = constraint.rule_name.clone();
                    }
                }
            }
        }

        if !found {
            let current = choice.current_track_width(default);
            track_width = track_width.max(current);
            if choice.use_net_class_track() {
                sizes.width_source = "netclass 'Default'".to_string();
            } else if track_width == current {
                sizes.width_source = "user choice".to_string();
            }
        }

        sizes.track_width = track_width;
        sizes.board_min_track_width = bds.track_min_width;
        sizes.track_width_is_explicit = !choice.use_connected_track_width || choice.temp_override_track_width;

        let mut via_diameter = bds.vias_min_size;
        let mut via_drill = bds.min_through_drill;
        let item_net = start_item.map_or(NetHandle::NULL, |i| i.net());
        let dummy_via = Item::Via(Via::new(V2::ZERO, PnsLayerRange::default(), 0, 0, item_net, ViaType::Through));
        let coupled_net = start_item.map_or(NetHandle::NULL, |i| self.resolver.dp_coupled_net(i.net()));
        let coupled_via = Item::Via(Via::new(V2::ZERO, PnsLayerRange::default(), 0, 0, coupled_net, ViaType::Through));

        if choice.use_net_class_via() && start_item.is_some() {
            if self.query_dummy(ConstraintType::ViaDiameter, &dummy_via, None, start_layer, &mut constraint) {
                via_diameter = via_diameter.max(constraint.value.opt());
            }
            if self.query_dummy(ConstraintType::ViaHole, &dummy_via, None, start_layer, &mut constraint) {
                via_drill = via_drill.max(constraint.value.opt());
            }
        } else {
            via_diameter = choice.current_via_size(default);
            via_drill = choice.current_via_drill(default);
        }

        sizes.via_diameter = via_diameter;
        sizes.via_drill = via_drill;

        let mut diff_pair_width = bds.track_min_width;
        let mut diff_pair_gap = bds.min_clearance;
        let mut diff_pair_via_gap = bds.min_clearance;
        sizes.diff_pair_width_source = "board minimum track width".to_string();
        sizes.diff_pair_gap_source = "board minimum clearance".to_string();
        found = false;

        if choice.use_connected_track_width {
            if let Some(item) = start_item {
                if let Some(w) = self.inherit_track_width(world, item, start_pos_int) {
                    diff_pair_width = w;
                    found = true;
                }
            }
        }

        match start_item.filter(|_| choice.use_net_class_diff_pair()) {
            Some(item) => {
                let dummy = dummy_track(item.net(), item.anchor(0));
                let coupled = dummy_track(coupled_net, item.anchor(0));

                if !found && self.query_dummy(ConstraintType::Width, &dummy, Some(&coupled), start_layer, &mut constraint) {
                    diff_pair_width = diff_pair_width.max(constraint.value.opt());
                    if diff_pair_width == constraint.value.opt() {
                        sizes.diff_pair_width_source = constraint.rule_name.clone();
                    }
                }

                if self.query_dummy(ConstraintType::DiffPairGap, &dummy, Some(&coupled), start_layer, &mut constraint) {
                    diff_pair_gap = diff_pair_gap.max(constraint.value.opt());
                    diff_pair_via_gap = diff_pair_via_gap.max(constraint.value.opt());
                    if diff_pair_gap == constraint.value.opt() {
                        sizes.diff_pair_gap_source = constraint.rule_name.clone();
                    }
                }
            }
            None => {
                diff_pair_width = choice.current_diff_pair_width(default);
                diff_pair_gap = choice.current_diff_pair_gap(default);
                diff_pair_via_gap = choice.current_diff_pair_via_gap(default);
                sizes.diff_pair_width_source = "user choice".to_string();
                sizes.diff_pair_gap_source = "user choice".to_string();
            }
        }

        sizes.diff_pair_width = diff_pair_width;
        sizes.diff_pair_gap = diff_pair_gap;
        sizes.diff_pair_via_gap = diff_pair_via_gap;
        sizes.diff_pair_via_gap_same_as_trace_gap = false;

        let mut hole_to_hole_min = bds.hole_to_hole_min;
        if self.query_dummy(ConstraintType::HoleToHole, &dummy_via, Some(&dummy_via), -1, &mut constraint) {
            hole_to_hole_min = constraint.value.min();
        }
        sizes.hole_to_hole = hole_to_hole_min;

        if self.query_dummy(ConstraintType::HoleToHole, &dummy_via, Some(&coupled_via), -1, &mut constraint) {
            hole_to_hole_min = constraint.value.min();
        }
        sizes.diff_pair_hole_to_hole = hole_to_hole_min.max(sizes.hole_to_hole);

        let mut copper_to_hole = bds.hole_clearance;
        for ty in [ConstraintType::HoleClearance, ConstraintType::PhysicalHoleClearance] {
            if self.query_dummy(ty, &dummy_via, Some(&coupled_via), -1, &mut constraint) {
                copper_to_hole = copper_to_hole.max(constraint.value.min());
            }
            if self.query_dummy(ty, &coupled_via, Some(&dummy_via), -1, &mut constraint) {
                copper_to_hole = copper_to_hole.max(constraint.value.min());
            }
        }
        sizes.diff_pair_copper_to_hole = copper_to_hole;

        true
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SizeChoice {
    pub track_widths: Vec<i32>,
    pub via_dimensions: Vec<ViaSize>,
    pub diff_pair_dimensions: Vec<DiffPairSize>,
    pub track_width_index: usize,
    pub via_size_index: usize,
    pub diff_pair_index: usize,
    pub use_custom_track_via: bool,
    pub custom_track_width: i32,
    pub custom_via_size: ViaSize,
    pub use_custom_diff_pair: bool,
    pub custom_diff_pair: DiffPairSize,
    pub use_connected_track_width: bool,
    pub temp_override_track_width: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViaSize {
    pub diameter: i32,
    pub drill: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiffPairSize {
    pub width: i32,
    pub gap: i32,
    pub via_gap: i32,
}

impl SizeChoice {
    pub fn new(project: Option<&ProjectFile>, use_connected_track_width: bool) -> SizeChoice {
        let lists = project.map(ProjectFile::board_design_settings).unwrap_or_default();
        SizeChoice {
            track_widths: lists.track_widths.iter().map(|&w| mm_to_iu(w)).collect(),
            via_dimensions: lists.via_dimensions.iter().map(|v| ViaSize { diameter: mm_to_iu(v.diameter), drill: mm_to_iu(v.drill) }).collect(),
            diff_pair_dimensions: lists
                .diff_pair_dimensions
                .iter()
                .map(|d| DiffPairSize { width: mm_to_iu(d.width), gap: mm_to_iu(d.gap), via_gap: mm_to_iu(d.via_gap) })
                .collect(),
            track_width_index: 0,
            via_size_index: 0,
            diff_pair_index: 0,
            use_custom_track_via: false,
            custom_track_width: mm_to_iu(0.2),
            custom_via_size: ViaSize { diameter: mm_to_iu(0.5), drill: mm_to_iu(0.3) },
            use_custom_diff_pair: false,
            custom_diff_pair: DiffPairSize { width: mm_to_iu(0.125), gap: mm_to_iu(0.18), via_gap: mm_to_iu(0.18) },
            use_connected_track_width,
            temp_override_track_width: false,
        }
    }

    pub fn use_custom_sizes(&mut self, track_width: Option<i32>, via_diameter: Option<i32>, via_drill: Option<i32>) {
        if let Some(width) = track_width {
            self.custom_track_width = width;
        }
        if let Some(diameter) = via_diameter {
            self.custom_via_size.diameter = diameter;
        }
        if let Some(drill) = via_drill {
            self.custom_via_size.drill = drill;
        }
        self.temp_override_track_width = true;
        self.use_custom_track_via = true;
    }

    pub fn use_auto_width(&mut self) {
        self.use_custom_track_via = false;
        self.use_connected_track_width = true;
        self.temp_override_track_width = false;
    }

    pub fn toggle_auto_width(&mut self) {
        if self.use_custom_track_via {
            self.use_custom_track_via = false;
            self.use_connected_track_width = true;
        } else {
            self.use_connected_track_width = !self.use_connected_track_width;
        }
    }

    pub fn step_diff_pair(&mut self, forward: bool) {
        let len = self.diff_pair_dimensions.len() as i64;
        let mut index = self.diff_pair_index as i64 + if forward { 1 } else { -1 };
        if index >= len {
            index = 0;
        }
        if index < 0 {
            index = len - 1;
        }
        self.choose_diff_pair(index.max(0) as usize);
    }

    pub fn use_net_class_values(&mut self) {
        self.use_custom_track_via = false;
        self.use_connected_track_width = false;
        self.set_via_size_index(0);
        self.set_track_width_index(0);
    }

    pub fn choose_track_width(&mut self, index: usize) {
        self.use_custom_track_via = false;
        self.temp_override_track_width = true;
        self.set_track_width_index(index);
    }

    pub fn step_track_width(&mut self, forward: bool, routing_track: bool) {
        let mut index = self.track_width_index as i64;
        if routing_track && self.use_connected_track_width && !self.temp_override_track_width {
            self.temp_override_track_width = true;
        } else {
            index += if forward { 1 } else { -1 };
        }
        let len = self.track_widths.len() as i64;
        if index >= len {
            index = 0;
        }
        if index < 0 {
            index = len - 1;
        }
        self.set_track_width_index(index.max(0) as usize);
    }

    pub fn step_via_size(&mut self, forward: bool) {
        let len = self.via_dimensions.len() as i64;
        let mut index = 0;
        if forward {
            index = self.via_size_index as i64 + 1;
            if index >= len {
                index = 0;
            }
        } else if len > 0 {
            index = self.via_size_index as i64 - 1;
            if index < 0 {
                index = len - 1;
            }
        }
        self.set_via_size_index(index as usize);
    }

    pub fn describe(&self) -> String {
        let mm = |iu: i32| (f64::from(iu) / 1e6).to_string();
        let track = match self.track_widths.get(self.track_width_index) {
            Some(&width) if self.track_width_index > 0 && !self.use_custom_track_via => format!("{} mm", mm(width)),
            _ if self.use_custom_track_via => format!("{} mm", mm(self.custom_track_width)),
            _ => "net class width".to_string(),
        };
        let via = match self.via_dimensions.get(self.via_size_index) {
            Some(via) if self.via_size_index > 0 && !self.use_custom_track_via => format!("{} / {} mm", mm(via.diameter), mm(via.drill)),
            _ if self.use_custom_track_via => format!("{} / {} mm", mm(self.custom_via_size.diameter), mm(self.custom_via_size.drill)),
            _ => "net class via size".to_string(),
        };
        format!("Track {track}, via {via}")
    }

    pub fn use_custom_diff_pair_sizes(&mut self, size: DiffPairSize) {
        self.custom_diff_pair = size;
        self.use_custom_diff_pair = true;
    }

    pub fn use_net_class_diff_pair_values(&mut self) {
        self.use_custom_diff_pair = false;
        self.diff_pair_index = 0;
    }

    pub fn choose_diff_pair(&mut self, index: usize) {
        self.use_custom_diff_pair = false;
        self.diff_pair_index = index;
    }

    pub fn choose_via_size(&mut self, index: usize) {
        self.use_custom_track_via = false;
        self.set_via_size_index(index);
    }

    fn set_track_width_index(&mut self, index: usize) {
        self.track_width_index = index.min(self.track_widths.len().saturating_sub(1));
        self.use_custom_track_via = false;
    }

    fn set_via_size_index(&mut self, index: usize) {
        self.via_size_index = index.min(self.via_dimensions.len().saturating_sub(1));
        self.use_custom_track_via = false;
    }

    pub fn use_net_class_track(&self) -> bool {
        self.track_width_index == 0 && !self.use_custom_track_via
    }

    pub fn chosen_via_size(&self) -> Option<ViaSize> {
        if self.use_custom_track_via {
            Some(self.custom_via_size)
        } else if self.via_size_index == 0 {
            None
        } else {
            self.via_dimensions.get(self.via_size_index).copied()
        }
    }

    pub fn chosen_track_width(&self) -> Option<i32> {
        if self.use_custom_track_via {
            Some(self.custom_track_width)
        } else if self.track_width_index == 0 {
            None
        } else {
            self.track_widths.get(self.track_width_index).copied()
        }
    }

    pub fn use_net_class_via(&self) -> bool {
        self.via_size_index == 0 && !self.use_custom_track_via
    }

    pub fn use_net_class_diff_pair(&self) -> bool {
        self.diff_pair_index == 0 && !self.use_custom_diff_pair
    }

    pub fn current_track_width(&self, default: &NetClass) -> i32 {
        if self.use_custom_track_via {
            self.custom_track_width
        } else if self.track_width_index == 0 || self.track_width_index >= self.track_widths.len() {
            default.track_width.get()
        } else {
            self.track_widths[self.track_width_index]
        }
    }

    pub fn current_via_size(&self, default: &NetClass) -> i32 {
        if self.use_custom_track_via {
            self.custom_via_size.diameter
        } else if self.via_size_index == 0 || self.via_size_index >= self.via_dimensions.len() {
            default.via_diameter.get()
        } else {
            self.via_dimensions[self.via_size_index].diameter
        }
    }

    pub fn current_via_drill(&self, default: &NetClass) -> i32 {
        let drill = if self.use_custom_track_via {
            self.custom_via_size.drill
        } else if self.via_size_index == 0 || self.via_size_index >= self.via_dimensions.len() {
            default.via_drill.get()
        } else {
            self.via_dimensions[self.via_size_index].drill
        };
        if drill > 0 { drill } else { -1 }
    }

    pub fn current_diff_pair_width(&self, default: &NetClass) -> i32 {
        if self.use_custom_diff_pair {
            self.custom_diff_pair.width
        } else if self.diff_pair_index == 0 || self.diff_pair_index >= self.diff_pair_dimensions.len() {
            if default.diff_pair_width.has() { default.diff_pair_width.get() } else { default.track_width.get() }
        } else {
            self.diff_pair_dimensions[self.diff_pair_index].width
        }
    }

    pub fn current_diff_pair_gap(&self, default: &NetClass) -> i32 {
        if self.use_custom_diff_pair {
            self.custom_diff_pair.gap
        } else if self.diff_pair_index == 0 || self.diff_pair_index >= self.diff_pair_dimensions.len() {
            if default.diff_pair_gap.has() { default.diff_pair_gap.get() } else { default.clearance.get() }
        } else {
            self.diff_pair_dimensions[self.diff_pair_index].gap
        }
    }

    pub fn current_diff_pair_via_gap(&self, default: &NetClass) -> i32 {
        if self.use_custom_diff_pair {
            self.custom_diff_pair.via_gap
        } else if self.diff_pair_index == 0 || self.diff_pair_index >= self.diff_pair_dimensions.len() {
            if default.diff_pair_via_gap.has() { default.diff_pair_via_gap.get() } else { self.current_diff_pair_gap(default) }
        } else {
            self.diff_pair_dimensions[self.diff_pair_index].via_gap
        }
    }
}
