// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider.cpp (forEachGeometryItem, isInvisibleText, formatMsg,
// reportViolation) and the violation path of pcbnew/drc/drc_engine.cpp (ReportViolation).

use crate::pcb::board::indices;
use std::collections::{BTreeMap, BTreeSet};

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rayon::prelude::*;

use crate::geom::eda_angle::EdaAngle;
use crate::kiid::Kiid;
use crate::geom::shape::ShapeRef;
use crate::geom::vector2d::V2;
use crate::libeval::drc_rule::Severity;
use crate::libeval::units::{EdaDataType, EdaUnits, IuScale, PCB_IU_SCALE};
use crate::project::drawing_sheet::DrawingSheet;
use crate::properties::units::{message_text_from_value, string_from_value};
use crate::properties::ItemRef;

use super::super::board_connected_item::ItemRef as CnItemRef;
use super::super::connectivity::algo::IsolatedIslands;
use super::super::connectivity::UnconnectedEdge;
use super::super::expr::item::ItemId;
use super::super::expr::ExprBoard;
use super::super::item::{
    Drawing, PCB_ARC_T, PCB_BARCODE_T, PCB_DIMENSION_T, PCB_FIELD_T, PCB_FOOTPRINT_T, PCB_PAD_T, PCB_SHAPE_T, PCB_TABLECELL_T, PCB_TABLE_T,
    PCB_TARGET_T, PCB_TEXTBOX_T, PCB_TEXT_T, PCB_TRACE_T, PCB_VIA_T, PCB_ZONE_T,
};
use super::super::layer::{Lset, PcbLayerId, UNDEFINED_LAYER};
use super::super::length_delay::length_delay_calculation::LengthDelayCalculation;
use super::super::netlist_reader::Netlist;
use super::super::track::{Via, ViaType};
use super::cache::DrcCaches;
use super::code::DrcCode;
use super::engine::{Constraint, DrcEngine, ErrorLimits};
use super::library_parity::FootprintLibraries;
use super::report::{MarkerLayer, Violation, ViolatingRule};

const UNITY_SCALE: IuScale = IuScale::new(1.0);

pub const UNSELECTED_LAYER: PcbLayerId = PcbLayerId(-2);

#[derive(Debug, Clone, Copy)]
pub struct RunOptions {
    pub units: EdaUnits,
    pub report_all_track_errors: bool,
    pub test_footprints: bool,
}

#[derive(Debug, Clone)]
pub struct BoardState {
    pub isolated_islands: BTreeMap<u32, BTreeMap<PcbLayerId, IsolatedIslands>>,
    pub unconnected: Vec<UnconnectedEdge>,
    pub netlist: Option<Arc<Netlist>>,
    pub footprint_libraries: FootprintLibraries,
    pub tuning_profile_names: BTreeSet<String>,
    pub board_uuid: Kiid,
    pub length_calculation: LengthDelayCalculation,
    pub drawing_sheet: Option<DrawingSheet>,
}

pub struct DrcRun<'a> {
    pub engine: &'a DrcEngine,
    pub board: &'a ExprBoard<'a>,
    pub caches: &'a DrcCaches,
    pub state: &'a BoardState,
    pub options: RunOptions,
    pub violations: Vec<Violation>,
    pub progress: Option<&'a crate::progress_reporter::ProgressReporter>,
    pub cancelled: bool,
    paused: bool,
    speculative_limits: Option<ErrorLimits>,
    parallel_unit: bool,
    ordered_run: bool,
    used_codes: [AtomicU64; 2],
}

pub struct OutOfRange {
    pub bound: &'static str,
    pub limit: i32,
    pub source: String,
}

const _: () = assert!(std::mem::size_of::<ErrorLimits>() / std::mem::size_of::<i32>() <= 128);

fn changed_codes(limits: &ErrorLimits, start: &ErrorLimits) -> u128 {
    let mut changed = 0;
    for (code, (&limit, &first)) in limits.iter().zip(start).enumerate() {
        if (limit <= 0) != (first <= 0) {
            changed |= 1 << code;
        }
    }
    changed
}

fn same_used_codes(limits: &ErrorLimits, start: &ErrorLimits, used: u128) -> bool {
    limits.iter().zip(start).enumerate().all(|(code, (&limit, &first))| used >> code & 1 == 0 || limit == first)
}

pub type Provider = fn(&mut DrcRun) -> bool;

pub fn format_s(format: &str, args: &[&str]) -> String {
    let mut out = String::new();
    let mut rest = format;
    let mut args = args.iter();
    while let Some(index) = rest.find("%s") {
        out.push_str(&rest[..index]);
        out.push_str(args.next().copied().unwrap_or_default());
        rest = &rest[index + 2..];
    }
    out.push_str(rest);
    out
}

pub fn extract_layer(layers: Lset) -> PcbLayerId {
    match layers.count() {
        0 => UNSELECTED_LAYER,
        1 => layers.first(),
        _ => UNDEFINED_LAYER,
    }
}

pub fn cn_item(item: ItemId) -> Option<CnItemRef> {
    match item {
        ItemId::Track(index) => Some(CnItemRef::Track(index)),
        ItemId::Pad { footprint, pad } => Some(CnItemRef::Pad { footprint, pad }),
        ItemId::Zone(index) => Some(CnItemRef::Zone(index)),
        ItemId::Drawing(index) => Some(CnItemRef::Shape(index)),
        _ => None,
    }
}

pub fn item_of(item: CnItemRef) -> ItemId {
    match item {
        CnItemRef::Track(index) => ItemId::Track(index),
        CnItemRef::Pad { footprint, pad } => ItemId::Pad { footprint, pad },
        CnItemRef::Zone(index) => ItemId::Zone(index),
        CnItemRef::Shape(index) => ItemId::Drawing(index),
    }
}

impl<'a> DrcRun<'a> {
    pub fn new(
        engine: &'a DrcEngine,
        board: &'a ExprBoard<'a>,
        caches: &'a DrcCaches,
        state: &'a BoardState,
        options: RunOptions,
        progress: Option<&'a crate::progress_reporter::ProgressReporter>,
    ) -> DrcRun<'a> {
        DrcRun {
            engine,
            board,
            caches,
            state,
            options,
            violations: Vec::new(),
            progress,
            cancelled: false,
            paused: false,
            speculative_limits: None,
            parallel_unit: false,
            ordered_run: false,
            used_codes: Default::default(),
        }
    }

    fn mark_used(&self, codes: u128) {
        if self.speculative_limits.is_some() {
            self.used_codes[0].fetch_or(codes as u64, Ordering::Relaxed);
            self.used_codes[1].fetch_or((codes >> 64) as u64, Ordering::Relaxed);
        }
    }

    fn used(&self) -> u128 {
        u128::from(self.used_codes[0].load(Ordering::Relaxed)) | u128::from(self.used_codes[1].load(Ordering::Relaxed)) << 64
    }

    pub fn is_speculative(&self) -> bool {
        self.parallel_unit
    }

    pub fn require_ordered_run(&mut self) {
        if self.parallel_unit {
            self.ordered_run = true;
        }
    }

    fn error_limits(&self) -> ErrorLimits {
        self.speculative_limits.unwrap_or_else(|| self.engine.error_limits())
    }

    fn set_error_limits(&mut self, limits: ErrorLimits) {
        match &mut self.speculative_limits {
            Some(speculative) => *speculative = limits,
            None => self.engine.set_error_limits(limits),
        }
    }

    fn take_error_slot(&mut self, code: DrcCode) -> bool {
        self.mark_used(1 << code as usize);
        match &mut self.speculative_limits {
            Some(limits) => {
                let limit = &mut limits[code as usize];
                let taken = *limit > 0;
                if taken {
                    *limit -= 1;
                }
                taken
            }
            None => self.engine.take_error_slot(code),
        }
    }

    pub fn for_each_unit<T: Sync>(&mut self, units: &[T], work: impl Fn(&mut DrcRun<'a>, &T) + Sync) {
        let mut rest = units;
        while !rest.is_empty() && !self.cancelled {
            self.pause_slow_board();
            rest = self.run_units(rest, &work);
        }
    }

    fn pause_slow_board(&mut self) {
        if self.paused {
            return;
        }
        self.paused = true;
        let Some(name) = std::env::var_os("KELVIN_SLOW_BOARD").filter(|_| cfg!(debug_assertions)) else { return };
        if !self.board.board.file_name.contains(&name.to_string_lossy().into_owned()) {
            return;
        }
        let until = std::time::Instant::now() + std::time::Duration::from_secs(4);
        while std::time::Instant::now() < until {
            if self.progress.is_some_and(|progress| progress.is_cancelled()) {
                self.cancelled = true;
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn run_units<'u, T: Sync>(&mut self, units: &'u [T], work: &(impl Fn(&mut DrcRun<'a>, &T) + Sync)) -> &'u [T] {
        let start = self.error_limits();
        let shared = &*self;
        let results: Vec<(Vec<Violation>, bool, bool, u128)> = units
            .par_iter()
            .map(|unit| {
                let mut child = DrcRun {
                    violations: Vec::new(),
                    cancelled: false,
                    speculative_limits: Some(start),
                    parallel_unit: true,
                    ordered_run: false,
                    used_codes: Default::default(),
                    ..*shared
                };
                work(&mut child, unit);
                let used = child.used();
                (child.violations, child.ordered_run, child.cancelled, used)
            })
            .collect();
        let used: Vec<u128> = results.iter().map(|result| result.3).collect();
        for (index, (violations, ordered_run, cancelled, unit_used)) in results.into_iter().enumerate() {
            if cancelled || self.cancelled {
                self.cancelled = true;
                return &[];
            }
            if !ordered_run {
                let before = self.error_limits();
                let mut kept = Vec::with_capacity(violations.len());
                for violation in violations {
                    if self.take_error_slot(violation.code) {
                        kept.push(violation);
                    }
                }
                if changed_codes(&self.error_limits(), &start) & unit_used == 0 {
                    self.mark_used(unit_used);
                    self.violations.append(&mut kept);
                    continue;
                }
                if same_used_codes(&before, &start, unit_used) {
                    self.mark_used(unit_used);
                    self.violations.append(&mut kept);
                    let changed = changed_codes(&self.error_limits(), &start);
                    if used[index + 1..].iter().any(|&later| later & changed != 0) {
                        return &units[index + 1..];
                    }
                    continue;
                }
                self.set_error_limits(before);
            }
            let parallel_unit = std::mem::replace(&mut self.parallel_unit, false);
            work(self, &units[index]);
            self.parallel_unit = parallel_unit;
            let changed = changed_codes(&self.error_limits(), &start);
            if used[index + 1..].iter().any(|&later| later & changed != 0) {
                return &units[index + 1..];
            }
        }
        &[]
    }

    pub fn report_progress_every(&mut self, done: usize, count: usize, delta: usize) -> bool {
        if done % delta == 0 || done + 1 == count {
            return self.report_progress(done, count);
        }
        !self.cancelled
    }

    pub fn report_progress(&mut self, done: usize, count: usize) -> bool {
        let Some(progress) = self.progress else { return true };
        if count > 0 {
            progress.set_current_progress(done as f64 / count as f64);
        }
        if !progress.keep_refreshing() {
            self.cancelled = true;
        }
        !self.cancelled
    }

    pub fn report_violation(&mut self, violation: Violation) {
        if self.take_error_slot(violation.code) {
            self.violations.push(violation);
        }
    }

    pub fn is_error_limit_exceeded(&self, code: DrcCode) -> bool {
        self.mark_used(1 << code as usize);
        match &self.speculative_limits {
            Some(limits) => limits[code as usize] <= 0,
            None => self.engine.is_error_limit_exceeded(code),
        }
    }

    pub fn item(&self, code: DrcCode, items: &[ItemId], position: V2, layer: PcbLayerId) -> Violation {
        let uuids = items.iter().map(|item| item.uuid(self.board.board)).collect();
        Violation::new(code, uuids, position, MarkerLayer::Board(layer))
    }

    pub fn two_shape_path(pos: V2, first: ShapeRef, second: ShapeRef, distance: i32) -> Option<(V2, V2)> {
        if distance == 0 {
            return Some((pos, pos));
        }
        let (mut a, mut b) = (V2::ZERO, V2::ZERO);
        first.nearest_points(&second, &mut a, &mut b).then_some((a, b))
    }

    pub fn out_of_range(&self, constraint: &Constraint, actual: i32) -> Option<OutOfRange> {
        if constraint.severity(self.engine) == Severity::Ignore {
            return None;
        }
        let value = &constraint.value;
        let below = value.has_min() && actual < value.min();
        let above = value.has_max() && actual > value.max();
        if !below && !above {
            return None;
        }
        let source = if below && constraint.implicit_min { "board setup constraints".to_string() } else { constraint.name(self.engine) };
        Some(OutOfRange { bound: if below { "min" } else { "max" }, limit: if above { value.max() } else { value.min() }, source })
    }

    pub fn out_of_range_detail(&self, constraint: &Constraint, what: &str, actual: i32) -> Option<String> {
        let OutOfRange { bound, limit, source } = self.out_of_range(constraint, actual)?;
        Some(self.format_msg(&format!("(%s {bound} {what} %s; actual %s)"), &source, f64::from(limit), f64::from(actual)))
    }

    pub fn violating_rule(&self, constraint: &Constraint) -> Option<ViolatingRule> {
        constraint.parent_rule.map(|rule| self.rule_of(rule))
    }

    pub fn rule_of(&self, rule: usize) -> ViolatingRule {
        let rule = &self.engine.rules[rule];
        ViolatingRule { name: rule.name.clone(), severity: rule.severity, implicit: rule.is_implicit() }
    }

    fn units_from_type(&self, data_type: EdaDataType) -> EdaUnits {
        match data_type {
            EdaDataType::Time => EdaUnits::Ps,
            _ => self.options.units,
        }
    }

    pub fn message_text(&self, value: f64) -> String {
        self.message_text_of(value, EdaDataType::Distance)
    }

    pub fn message_text_of(&self, value: f64, data_type: EdaDataType) -> String {
        message_text_from_value(&PCB_IU_SCALE, self.units_from_type(data_type), value, true, data_type)
    }

    pub fn string_from_value(&self, value: f64, add_unit_label: bool) -> String {
        self.string_from_value_of(value, add_unit_label, EdaDataType::Distance)
    }

    pub fn string_from_value_of(&self, value: f64, add_unit_label: bool, data_type: EdaDataType) -> String {
        string_from_value(&PCB_IU_SCALE, self.units_from_type(data_type), value, add_unit_label, data_type)
    }

    pub fn format_msg(&self, format: &str, source: &str, constraint: f64, actual: f64) -> String {
        self.format_msg_typed(format, source, constraint, actual, EdaDataType::Distance)
    }

    pub fn format_msg_typed(&self, format: &str, source: &str, constraint: f64, actual: f64, data_type: EdaDataType) -> String {
        let mut constraint_text = self.message_text_of(constraint, data_type);
        let mut actual_text = self.message_text_of(actual, data_type);
        if constraint_text == actual_text {
            constraint_text = self.string_from_value_of(constraint, true, data_type);
            actual_text = self.string_from_value_of(actual, true, data_type);
        }
        format_s(format, &[source, &constraint_text, &actual_text])
    }

    pub fn format_msg_with(&self, format: &str, source: &str, constraint: f64, actual: f64, additional: Option<&str>) -> String {
        let mut constraint_text = self.message_text(constraint);
        let mut actual_text = self.message_text(actual);
        if constraint_text == actual_text {
            constraint_text = self.string_from_value(constraint, true);
            actual_text = self.string_from_value(actual, true);
        }
        match additional {
            Some(additional) => format_s(format, &[source, &constraint_text, &actual_text, additional]),
            None => format_s(format, &[source, &constraint_text, &actual_text]),
        }
    }

    pub fn format_msg_angle(&self, format: &str, source: &str, constraint: EdaAngle, actual: EdaAngle) -> String {
        let text = |angle: EdaAngle| message_text_from_value(&UNITY_SCALE, EdaUnits::Degrees, angle.as_degrees(), true, EdaDataType::Distance);
        let mut constraint_text = text(constraint);
        let mut actual_text = text(actual);
        if constraint_text == actual_text {
            let precise =
                |angle: EdaAngle| string_from_value(&UNITY_SCALE, EdaUnits::Degrees, angle.as_degrees(), true, EdaDataType::Distance);
            constraint_text = precise(constraint);
            actual_text = precise(actual);
        }
        format_s(format, &[source, &constraint_text, &actual_text])
    }

    pub fn is_invisible_text(&self, item: ItemId) -> bool {
        matches!(item.view(self.board.board), ItemRef::PcbField(field) if !field.text.base.visible)
    }

    pub fn via_drill_value(&self, via: &Via, item: ItemId) -> i32 {
        if via.padstack.drill.size.x > 0 {
            return via.padstack.drill.size.x;
        }
        let netclass = self.board.effective_net_class(item);
        if via.via_type == ViaType::Micro { netclass.uvia_drill.get() } else { netclass.via_drill.get() }
    }

    pub fn for_each_geometry_item(&self, types: &[i32], layers: Lset, mut func: impl FnMut(ItemId) -> bool) -> i32 {
        for_each_geometry_item(self.board, types, layers, &mut func)
    }
}

pub fn for_each_geometry_item(board: &ExprBoard, types: &[i32], layers: Lset, func: &mut dyn FnMut(ItemId) -> bool) -> i32 {
    let pcb = board.board;
    let wants = |ty: i32| types.is_empty() || types.contains(&ty);
    let table = board.item_layers();
    let on = |set: Lset| set.and(layers).any();
    let mut n = 0;
    for index in indices(&pcb.tracks) {
        let item = ItemId::Track(index);
        if on(table.tracks[index as usize]) {
            let ty = item.kicad_type(pcb);
            if matches!(ty, PCB_TRACE_T | PCB_VIA_T | PCB_ARC_T) && wants(ty) {
                func(item);
                n += 1;
            }
        }
    }
    for (index, drawing) in pcb.drawings.iter().enumerate() {
        let item = ItemId::Drawing(index as u32);
        if !on(table.drawings[index]) {
            continue;
        }
        let ty = item.kicad_type(pcb);
        let is_dimension = matches!(drawing, Drawing::Dimension(_));
        if is_dimension && wants(PCB_DIMENSION_T)
            || (matches!(ty, PCB_SHAPE_T | PCB_TEXT_T | PCB_TEXTBOX_T | PCB_TARGET_T | PCB_BARCODE_T) && wants(ty))
        {
            if !func(item) {
                return n;
            }
            n += 1;
        } else if let Drawing::Table(table) = drawing {
            if wants(PCB_TABLE_T) {
                if !func(item) {
                    return n;
                }
                n += 1;
            }
            if wants(PCB_TABLECELL_T) {
                for cell in indices(&table.cells) {
                    if !func(ItemId::TableCell { table: index as u32, cell }) {
                        return n;
                    }
                    n += 1;
                }
            }
        }
    }
    if wants(PCB_ZONE_T) {
        for index in indices(&pcb.zones) {
            let item = ItemId::Zone(index);
            if on(table.zones[index as usize]) {
                if !func(item) {
                    return n;
                }
                n += 1;
            }
        }
    }
    for (f, fp) in pcb.footprints.iter().enumerate() {
        let footprint = f as u32;
        let fp_layers = &table.footprints[f];
        if wants(PCB_FIELD_T) {
            for field in indices(&fp.fields) {
                let item = ItemId::Field { footprint, field };
                if on(fp_layers.fields[field as usize]) {
                    if !func(item) {
                        return n;
                    }
                    n += 1;
                }
            }
        }
        if wants(PCB_PAD_T) {
            for (p, pad) in fp.pads.iter().enumerate() {
                let item = ItemId::Pad { footprint, pad: p as u32 };
                let has_hole = pad.padstack.drill.size.x > 0 && pad.padstack.drill.size.y > 0;
                if has_hole || on(fp_layers.pads[p]) {
                    if !func(item) {
                        return n;
                    }
                    n += 1;
                }
            }
        }
        for (d, drawing) in fp.drawings.iter().enumerate() {
            let item = ItemId::FpDrawing { footprint, drawing: d as u32 };
            if !on(fp_layers.drawings[d]) {
                continue;
            }
            let ty = item.kicad_type(pcb);
            let is_dimension = matches!(drawing, Drawing::Dimension(_));
            if is_dimension && wants(PCB_DIMENSION_T) || (matches!(ty, PCB_TEXT_T | PCB_TEXTBOX_T | PCB_SHAPE_T) && wants(ty)) {
                if !func(item) {
                    return n;
                }
                n += 1;
            }
        }
        if wants(PCB_ZONE_T) {
            for zone in indices(&fp.zones) {
                let item = ItemId::FpZone { footprint, zone };
                if on(fp_layers.zones[zone as usize]) {
                    if !func(item) {
                        return n;
                    }
                    n += 1;
                }
            }
        }
        if wants(PCB_FOOTPRINT_T) {
            if !func(ItemId::Footprint(footprint)) {
                return n;
            }
            n += 1;
        }
    }
    n
}
