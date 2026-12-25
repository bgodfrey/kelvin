// Port of KiCad 10.0.8 common/netclass.cpp and include/netclass.h (the board parameters of a net class).

use std::borrow::Cow;

use crate::libeval::units::wild_compare_string;
use crate::settings::color4d::Color4d;

use super::units::mm_to_iu;

pub const DEFAULT: &str = "Default";

pub fn default_clearance() -> i32 {
    mm_to_iu(0.2)
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Param {
    pub value: Option<i32>,
    pub parent: String,
}

impl Param {
    pub fn get(&self) -> i32 {
        self.value.unwrap_or(0)
    }

    pub fn has(&self) -> bool {
        self.value.is_some()
    }

    pub fn set(&mut self, value: i32, parent: &str) {
        self.value = Some(value);
        self.parent = parent.to_string();
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NetClass {
    name: String,
    pub priority: i32,
    pub pcb_color: Color4d,
    pub schematic_color: Color4d,
    pub tuning_profile: String,
    pub tuning_profile_parent: String,
    pub clearance: Param,
    pub track_width: Param,
    pub via_diameter: Param,
    pub via_drill: Param,
    pub uvia_diameter: Param,
    pub uvia_drill: Param,
    pub diff_pair_width: Param,
    pub diff_pair_gap: Param,
    pub diff_pair_via_gap: Param,
    pub wire_width: Param,
    pub bus_width: Param,
    pub line_style: Param,
    constituents: Vec<String>,
}

impl NetClass {
    pub fn new(name: &str, init_with_defaults: bool) -> NetClass {
        let mut nc = NetClass {
            name: name.to_string(),
            priority: -1,
            pcb_color: Color4d::UNSPECIFIED,
            schematic_color: Color4d::UNSPECIFIED,
            tuning_profile: String::new(),
            tuning_profile_parent: name.to_string(),
            clearance: Param::default(),
            track_width: Param::default(),
            via_diameter: Param::default(),
            via_drill: Param::default(),
            uvia_diameter: Param::default(),
            uvia_drill: Param::default(),
            diff_pair_width: Param::default(),
            diff_pair_gap: Param::default(),
            diff_pair_via_gap: Param::default(),
            wire_width: Param::default(),
            bus_width: Param::default(),
            line_style: Param::default(),
            constituents: vec![name.to_string()],
        };
        if init_with_defaults {
            nc.clearance.value = Some(default_clearance());
            nc.via_drill.value = Some(mm_to_iu(0.3));
            nc.uvia_drill.value = Some(mm_to_iu(0.1));
            nc.track_width.value = Some(mm_to_iu(0.2));
            nc.via_diameter.value = Some(mm_to_iu(0.6));
            nc.uvia_diameter.value = Some(mm_to_iu(0.3));
            nc.diff_pair_width.value = Some(mm_to_iu(0.2));
            nc.diff_pair_gap.value = Some(mm_to_iu(0.25));
            nc.diff_pair_via_gap.value = Some(mm_to_iu(0.25));
            nc.wire_width.value = Some(6 * 254);
            nc.bus_width.value = Some(12 * 254);
            nc.line_style.value = Some(0);
        }
        nc.reset_parents();
        nc
    }

    pub fn reset_parents(&mut self) {
        let name = self.name.clone();
        for param in self.params_mut() {
            param.parent = name.clone();
        }
        self.tuning_profile_parent = name;
    }

    fn params_mut(&mut self) -> [&mut Param; 12] {
        [
            &mut self.clearance,
            &mut self.track_width,
            &mut self.via_diameter,
            &mut self.via_drill,
            &mut self.uvia_diameter,
            &mut self.uvia_drill,
            &mut self.diff_pair_width,
            &mut self.diff_pair_gap,
            &mut self.diff_pair_via_gap,
            &mut self.wire_width,
            &mut self.bus_width,
            &mut self.line_style,
        ]
    }

    pub fn is_default(&self) -> bool {
        self.name == DEFAULT
    }

    pub fn has_tuning_profile(&self) -> bool {
        !self.tuning_profile.is_empty()
    }

    pub fn constituent_names(&self) -> &[String] {
        &self.constituents
    }

    pub fn set_constituents(&mut self, names: Vec<String>) {
        self.constituents = names;
    }

    pub fn raw_name(&self) -> &str {
        &self.name
    }

    pub fn name(&self) -> String {
        self.shared_name().into_owned()
    }

    pub fn shared_name(&self) -> Cow<'_, str> {
        if self.constituents.len() == 1 { Cow::Borrowed(&self.name) } else { Cow::Owned(self.constituents.join(",")) }
    }

    pub fn human_readable_name(&self) -> String {
        let c = &self.constituents;
        match c.len() {
            1 => self.name.clone(),
            2 => format!("{} and {}", c[0], c[1]),
            3 => format!("{}, {} and {}", c[0], c[1], c[2]),
            n => format!("{}, {} and {} more", c[0], c[1], n - 2),
        }
    }

    pub fn contains_netclass_with_name(&self, pattern: &str) -> bool {
        self.constituents.iter().any(|name| wild_compare_string(pattern, name, true))
    }

    pub fn same_as(&self, other: &NetClass) -> bool {
        self.constituents == other.constituents
    }

    pub fn take_set_parameters(&mut self, nc: &NetClass) {
        let parent = nc.name.clone();
        let source = [
            &nc.clearance,
            &nc.track_width,
            &nc.via_diameter,
            &nc.via_drill,
            &nc.uvia_diameter,
            &nc.uvia_drill,
            &nc.diff_pair_width,
            &nc.diff_pair_gap,
            &nc.diff_pair_via_gap,
            &nc.wire_width,
            &nc.bus_width,
            &nc.line_style,
        ];
        for (target, source) in self.params_mut().into_iter().zip(source) {
            if let Some(value) = source.value {
                target.set(value, &parent);
            }
        }
        if !nc.is_default() && nc.pcb_color != Color4d::UNSPECIFIED {
            self.pcb_color = nc.pcb_color.clone();
        }
        if !nc.is_default() && nc.schematic_color != Color4d::UNSPECIFIED {
            self.schematic_color = nc.schematic_color.clone();
        }
        if nc.has_tuning_profile() {
            self.tuning_profile = nc.tuning_profile.clone();
            self.tuning_profile_parent = parent;
        }
    }

    fn sets(&self, default: &NetClass, own: &Param, usual: &Param) -> bool {
        !self.is_default() && own.has() && own.parent != default.name && own.value != usual.value
    }

    pub fn sets_track_width_only(&self, default: &NetClass) -> bool {
        self.sets(default, &self.track_width, &default.track_width) && !self.sets_pair_sizes(default)
    }

    pub fn sets_pair_sizes(&self, default: &NetClass) -> bool {
        self.sets(default, &self.diff_pair_width, &default.diff_pair_width) || self.sets(default, &self.diff_pair_gap, &default.diff_pair_gap)
    }

    pub fn add_missing_defaults(&mut self, default: &NetClass) -> bool {
        let parent = default.name.clone();
        let mut added = false;
        let pairs = [
            (&mut self.clearance, &default.clearance),
            (&mut self.track_width, &default.track_width),
            (&mut self.via_diameter, &default.via_diameter),
            (&mut self.via_drill, &default.via_drill),
            (&mut self.uvia_diameter, &default.uvia_diameter),
            (&mut self.uvia_drill, &default.uvia_drill),
            (&mut self.diff_pair_width, &default.diff_pair_width),
            (&mut self.diff_pair_gap, &default.diff_pair_gap),
            (&mut self.wire_width, &default.wire_width),
            (&mut self.bus_width, &default.bus_width),
        ];
        for (target, source) in pairs {
            if !target.has() {
                added = true;
                target.value = Some(source.get());
                target.parent = parent.clone();
            }
        }
        if !self.has_tuning_profile() && default.has_tuning_profile() {
            added = true;
            self.tuning_profile = default.tuning_profile.clone();
            self.tuning_profile_parent = parent;
        }
        added
    }
}
