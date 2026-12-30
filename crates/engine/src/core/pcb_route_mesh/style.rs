use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::units::mm_to_iu;
use crate::project::project_file::ProjectFile;

use super::blind::Blind;
use super::super::pcb_route_auto::Plan;
use super::super::pcb_route_spec::{NOWHERE, Spec};

#[derive(Clone, PartialEq, Debug)]
pub(super) struct Style {
    pub(super) class: String,
    pub(super) unit: i32,
    pub(super) width: Vec<i32>,
    pub(super) neck: Vec<i32>,
    clearance: Vec<i32>,
    pub(super) via: (i32, i32),
    pub(super) small: (i32, i32),
    pub(super) local: Vec<bool>,
}

impl Style {
    pub(super) fn of(plan: &Plan, spec: &mut Spec, layers: &[PcbLayerId], net: i32, at: V2, narrowest: &[i32], presets: &[(i32, i32)], sites: &[V2]) -> Style {
        let intent = plan.net_intent(net);
        let sizes: Vec<_> = layers.iter().map(|&layer| spec.sizes(net, layer, at)).collect();
        let width: Vec<i32> = sizes.iter().zip(narrowest).map(|(sizes, &least)| intent.map_or(sizes.width, |intent| intent.width(sizes.width)).max(least)).collect();
        let least = intent.and_then(|intent| intent.min_width_nm).unwrap_or(0);
        let plain = if sites.is_empty() { sizes[0] } else { spec.sizes(net, layers[0], NOWHERE) };
        let via = (plain.via_diameter, plain.via_drill);
        let areas: Vec<_> = sites.iter().map(|&point| {
            let sizes = spec.sizes(net, layers[0], point);
            (sizes.via_diameter, sizes.via_drill)
        }).collect();
        let small = presets.iter().chain(&areas).copied().filter(|&(size, drill)| size < via.0 && drill <= via.1).min().unwrap_or(via);
        let local = if small == via || presets.contains(&small) { Vec::new() } else { areas.iter().map(|&size| size == small).collect() };
        Style {
            class: spec.class_name(net),
            unit: width.iter().zip(&sizes).map(|(width, size)| width + size.clearance).min().unwrap_or(0),
            neck: width.iter().zip(narrowest).map(|(&width, &rule)| least.max(width / 2).max(rule).min(width)).collect(),
            width,
            clearance: sizes.iter().zip(layers).map(|(size, &layer)| size.clearance.max(spec.sizes(net, layer, NOWHERE).clearance)).collect(),
            small,
            local,
            via,
        }
    }

    pub(super) fn width_at(&self, layer: usize, thin: bool) -> i32 {
        if thin { self.neck[layer] } else { self.width[layer] }
    }

    pub(super) fn via_at(&self, thin: bool) -> (i32, i32) {
        if thin { self.small } else { self.via }
    }

    pub(super) fn necks(&self) -> bool {
        self.neck != self.width
    }

    pub(super) fn escape(&mut self, pad: i32, minima: &[i32], smallest: (i32, i32)) {
        for (neck, &minimum) in self.neck.iter_mut().zip(minima) {
            *neck = (*neck).min(pad.max(minimum));
        }
        if smallest.0 < self.small.0 && smallest.0 > smallest.1 && smallest.1 > 0 && smallest.1 <= self.small.1 {
            self.small = smallest;
            self.local.clear();
        }
    }

    pub(super) fn grade(&self, thin: bool) -> Grade {
        let width = if thin { &self.neck } else { &self.width };
        let (via, drill) = self.via_at(thin);
        Grade { width: width.clone(), clearance: self.clearance.clone(), via, drill }
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct Grade {
    width: Vec<i32>,
    clearance: Vec<i32>,
    via: i32,
    drill: i32,
}

impl Grade {
    pub(super) fn layers(&self) -> usize {
        self.width.len()
    }

    pub(super) fn drilled(&self, blind: &Blind) -> Grade {
        Grade { via: blind.diameter, drill: blind.drill, ..self.clone() }
    }

    pub(super) fn track_gap(&self, other: &Grade, layer: usize) -> f64 {
        f64::from(self.width[layer] + other.width[layer]) / 2.0 + f64::from(self.clearance[layer].max(other.clearance[layer]))
    }

    pub(super) fn via_gap(&self, track: &Grade, layer: usize, gaps: &Gaps) -> f64 {
        let ring = f64::from(self.via + track.width[layer]) / 2.0 + f64::from(self.clearance[layer].max(track.clearance[layer]));
        ring.max(f64::from(self.drill + track.width[layer]) / 2.0 + f64::from(gaps.hole_clearance))
    }

    pub(super) fn vias_gap(&self, other: &Grade, gaps: &Gaps) -> f64 {
        self.vias_gap_on(other, 0..=self.layers() - 1, gaps)
    }

    pub(super) fn vias_gap_on(&self, other: &Grade, shared: std::ops::RangeInclusive<usize>, gaps: &Gaps) -> f64 {
        let overlap = shared.clone().count() > 1;
        let Some(clearance) = shared.map(|layer| self.clearance[layer].max(other.clearance[layer])).max() else { return 0.0 };
        let ring = f64::from(self.via + other.via) / 2.0 + f64::from(clearance);
        let hole = (f64::from(self.drill + other.via) / 2.0).max(f64::from(self.via + other.drill) / 2.0) + f64::from(gaps.hole_clearance);
        let drills = if overlap { f64::from(self.drill + other.drill) / 2.0 + f64::from(gaps.hole_to_hole) } else { 0.0 };
        ring.max(hole).max(drills)
    }
}

pub(super) struct Gaps {
    pub(super) hole_clearance: i32,
    pub(super) hole_to_hole: i32,
}

pub(super) struct ViaSizes {
    pub(super) presets: Vec<(i32, i32)>,
    pub(super) minimum: (i32, i32),
}

pub(super) fn via_sizes(board: &Board, project: Option<&ProjectFile>) -> ViaSizes {
    let design = BoardDesignSettings::load(project, board);
    let lists = project.map(|file| file.board_design_settings()).unwrap_or_default();
    let sizes = lists.via_dimensions.iter().map(|size| (mm_to_iu(size.diameter), mm_to_iu(size.drill)));
    let presets = sizes.filter(|&(size, drill)| size >= design.vias_min_size && drill >= design.min_through_drill.max(1) && size - drill >= 2 * design.vias_min_annular_width).collect();
    let drill = design.min_through_drill;
    ViaSizes { presets, minimum: (design.vias_min_size.max(drill + 2 * design.vias_min_annular_width), drill) }
}

impl Gaps {
    pub(super) fn of(board: &Board, project: Option<&ProjectFile>) -> Gaps {
        let design = BoardDesignSettings::load(project, board);
        Gaps { hole_clearance: design.hole_clearance, hole_to_hole: design.hole_to_hole_min }
    }
}
