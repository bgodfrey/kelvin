use std::path::Path;

use crate::pcb::drc::report::note_unread;
use crate::libeval::drc_rule::Severity;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::drc::engine::{DrcEngine, RulesError};
use crate::pcb::drc::job::DrcBoard;
use crate::pcb::drc::provider::RunOptions;
use crate::pcb::drc::report::{effective_exclusions, resolve_exclusions, Violation};
use crate::pcb::drc::run::run_tests;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{copper_stack, PcbLayerId, B_CU, B_SILKS, F_CU, F_SILKS};
use crate::pcb::pad::{PadAttrib, PadProp};
use crate::pcb::shape::{Shape, ShapeType};
use crate::pcb::track::BoardTrack;
use crate::pcb::board::Board;
use crate::project::project_file::ProjectFile;

use super::assembly::Assembly;
use super::house::{ounces, Bound, Copper, House};
use super::house_rules;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Pass,
    Info,
    Warn,
    Fail,
}

impl Level {
    pub fn word(self) -> &'static str {
        match self {
            Level::Pass => "pass",
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Fail => "FAIL",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Check {
    pub level: Level,
    pub title: String,
    pub detail: String,
}

impl Check {
    pub(crate) fn new(level: Level, title: &str, detail: impl Into<String>) -> Check {
        Check { level, title: title.to_string(), detail: detail.into() }
    }
}

pub(super) fn millimetres(iu: i32) -> String {
    let text = format!("{:.4}", f64::from(iu) / 1e6);
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn minimum(title: &str, found: Option<i32>, limit: i32) -> Check {
    match found {
        None => Check::new(Level::Pass, title, "none on the board"),
        Some(found) if found >= limit => Check::new(Level::Pass, title, format!("smallest {} mm, minimum {} mm", millimetres(found), millimetres(limit))),
        Some(found) => Check::new(Level::Fail, title, format!("smallest {} mm is under the minimum {} mm", millimetres(found), millimetres(limit))),
    }
}

fn named_minimum(title: &str, items: &[(i32, String)], limit: i32) -> Option<Check> {
    let (found, label) = items.iter().min_by_key(|(value, _)| *value)?;
    let below = items.iter().filter(|(value, _)| *value < limit).count();
    let check = if *found >= limit {
        Check::new(Level::Pass, title, format!("smallest {} mm ({label}), minimum {} mm", millimetres(*found), millimetres(limit)))
    } else {
        Check::new(Level::Fail, title, format!("smallest {} mm is under the minimum {} mm: {label} ({} below the minimum)", millimetres(*found), millimetres(limit), counted(below, "item")))
    };
    Some(check)
}

fn shape_label(shape: &Shape) -> String {
    let kind = match shape.base.shape {
        ShapeType::Segment => "gr_line",
        ShapeType::Rectangle => "gr_rect",
        ShapeType::Arc => "gr_arc",
        ShapeType::Circle => "gr_circle",
        ShapeType::Poly => "gr_poly",
        ShapeType::Bezier => "gr_curve",
        ShapeType::Ellipse => "gr_ellipse",
        ShapeType::EllipseArc => "gr_ellipse_arc",
    };
    format!("{kind} at ({}, {})", millimetres(shape.base.start.x), millimetres(shape.base.start.y))
}

fn ring_check(title: &str, found: Option<i32>, ring: Bound) -> Check {
    match found {
        Some(found) if found >= ring.least && found < ring.advised => {
            Check::new(Level::Warn, title, format!("smallest {} mm is under the advised {} mm (least {} mm)", millimetres(found), millimetres(ring.advised), millimetres(ring.least)))
        }
        found => minimum(title, found, ring.least),
    }
}

pub struct Outline {
    pub closed: bool,
    pub width: i32,
    pub height: i32,
}

pub fn outline(board: &Board) -> Outline {
    let (closed, set) = crate::pcb::board_outline::board_polygon_outlines(board, false);
    let bounds = set.bbox(0);
    Outline { closed: closed && set.outline_count() > 0, width: bounds.width() as i32, height: bounds.height() as i32 }
}

fn weights(copper: Copper) -> String {
    let side = |thickness: i32| format!("{} oz ({} um)", (ounces(thickness) * 10.0).round() / 10.0, f64::from(thickness) / 1000.0);
    if copper.layers > 2 { format!("{} outer, {} inner", side(copper.outer), side(copper.inner)) } else { side(copper.outer) }
}

fn track_checks(copper: Copper, outer: Option<i32>, inner: Option<i32>, limits: (i32, i32)) -> Vec<Check> {
    if copper.layers <= 2 || limits.0 == limits.1 {
        return vec![minimum("Track width", outer.into_iter().chain(inner).min(), limits.0)];
    }
    vec![minimum("Track width, outer layers", outer, limits.0), minimum("Track width, inner layers", inner, limits.1)]
}

fn on_copper<'a>(board: &Board, holds: impl Fn(PcbLayerId) -> bool + 'a) -> impl Iterator<Item = PcbLayerId> + 'a {
    copper_stack(board.copper_layer_count).into_iter().filter(move |layer| holds(*layer))
}

pub(super) struct Smallest {
    pub outer_track: Option<i32>,
    pub inner_track: Option<i32>,
    pub via_drill: Option<i32>,
    pub via_diameter: Option<i32>,
    pub via_ring: Option<i32>,
    pub pad_ring: Option<i32>,
    pub pad_drill: Option<i32>,
    pub npth_drill: Option<i32>,
}

pub(super) fn smallest(board: &Board) -> Smallest {
    let (mut outer_track, mut inner_track) = (None, None);
    let (mut via_drill, mut via_diameter, mut via_ring, mut pad_ring) = (None, None, None, None);
    let (mut pad_drill, mut npth_drill) = (None, None);
    let lower = |slot: &mut Option<i32>, value: i32| *slot = Some(slot.map_or(value, |old: i32| old.min(value)));
    for item in &board.tracks {
        match item {
            BoardTrack::Track(segment) if segment.layer.is_copper() => {
                lower(if matches!(segment.layer, F_CU | B_CU) { &mut outer_track } else { &mut inner_track }, segment.width);
            }
            BoardTrack::Track(_) => {}
            BoardTrack::Via(via) => {
                let drill = via.padstack.drill.size.x;
                let diameter = on_copper(board, |layer| via.is_on_layer(layer, board)).map(|layer| via.width(layer)).min().unwrap_or_else(|| via.width(F_CU));
                lower(&mut via_drill, drill);
                lower(&mut via_diameter, diameter);
                lower(&mut via_ring, (diameter - drill) / 2);
            }
        }
    }
    for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads) {
        let drill = pad.padstack.drill.size;
        if drill.x <= 0 {
            continue;
        }
        let narrow = if drill.y > 0 { drill.x.min(drill.y) } else { drill.x };
        match pad.attribute {
            PadAttrib::Npth => lower(&mut npth_drill, narrow),
            _ => {
                lower(&mut pad_drill, narrow);
                let ring_on = |layer| {
                    let size = pad.padstack.copper_layer(layer).shape.size;
                    (size.x - drill.x).min(size.y - if drill.y > 0 { drill.y } else { drill.x }) / 2
                };
                let ring = on_copper(board, |layer| pad.is_on_layer(layer)).map(ring_on).min().unwrap_or_else(|| ring_on(F_CU));
                let slot = if pad.property == PadProp::Heatsink { &mut via_ring } else { &mut pad_ring };
                lower(slot, ring);
            }
        }
    }
    Smallest { outer_track, inner_track, via_drill, via_diameter, via_ring, pad_ring, pad_drill, npth_drill }
}

pub fn board_checks(house: House, board: &Board) -> Vec<Check> {
    let stacked = Copper::of(board);
    let copper = stacked.layers;
    let limits = house.limits(stacked);
    let mut checks = Vec::new();
    let offered = house.layer_counts().contains(&copper);
    checks.push(Check::new(if offered { Level::Pass } else { Level::Fail }, "Copper layers", if offered { format!("{copper}") } else { format!("{copper} layers are not offered by {}", house.name()) }));
    let listed = house.offers_weight(stacked);
    checks.push(Check::new(
        if listed { Level::Pass } else { Level::Warn },
        "Copper weight",
        if listed { weights(stacked) } else { format!("{} is not a weight {} lists for {copper} layers: choose one when you order", weights(stacked), house.name()) },
    ));
    let thickness = f64::from(board.design.board_thickness) / 1e6;
    let stocked = house.thicknesses_mm().iter().any(|offered| (offered - thickness).abs() <= offered * limits.thickness_tolerance_percent / 100.0);
    checks.push(Check::new(
        if stocked { Level::Pass } else { Level::Warn },
        "Board thickness",
        if stocked { format!("{thickness:.2} mm") } else { format!("the board says {thickness:.3} mm, which is not a listed thickness: choose one when you order") },
    ));
    let outline = outline(board);
    if !outline.closed {
        checks.push(Check::new(Level::Fail, "Board outline", "Edge.Cuts does not form a closed outline"));
    } else {
        let (long, short) = (outline.width.max(outline.height), outline.width.min(outline.height));
        let (max_long, max_short) = (limits.max_board.0.max(limits.max_board.1), limits.max_board.0.min(limits.max_board.1));
        let min_short = limits.min_board.0.min(limits.min_board.1);
        let fits = long <= max_long && short <= max_short && short >= min_short;
        let size = format!("closed, {} x {} mm", millimetres(outline.width), millimetres(outline.height));
        let range = format!("allowed from {} mm up to {} x {} mm", millimetres(min_short), millimetres(max_long), millimetres(max_short));
        checks.push(Check::new(if fits { Level::Pass } else { Level::Fail }, "Board outline", if fits { size } else { format!("{size}; {range}") }));
    }

    let found = smallest(board);
    checks.extend(track_checks(stacked, found.outer_track, found.inner_track, (limits.outer.track, limits.inner.track)));
    checks.push(minimum("Via drill", found.via_drill, limits.drill));
    if let Some(least) = limits.via_diameter {
        checks.push(minimum("Via diameter", found.via_diameter, least));
    }
    checks.push(ring_check("Via annular ring", found.via_ring, limits.via_ring));
    checks.push(ring_check("Pad annular ring", found.pad_ring, limits.pad_ring));
    checks.push(minimum("Plated hole", found.pad_drill, limits.drill));
    if let Some(least) = limits.npth {
        checks.push(minimum("Non-plated hole", found.npth_drill, least));
    }
    if let Some(limit) = limits.zone_width {
        let copper = copper_stack(board.copper_layer_count);
        let items: Vec<(i32, String)> = board
            .zones
            .iter()
            .filter(|zone| !zone.is_rule_area && copper.iter().any(|layer| zone.layers.contains(*layer)))
            .map(|zone| {
                let label = if !zone.name.is_empty() {
                    zone.name.clone()
                } else if !board.net_name(zone.net).is_empty() {
                    board.net_name(zone.net).to_string()
                } else {
                    "unnamed".to_string()
                };
                let centre = zone.outline.first().and_then(|chain| chain.points.first()).copied().unwrap_or_default();
                (zone.min_thickness, format!("zone {label} at ({}, {})", millimetres(centre.x), millimetres(centre.y)))
            })
            .collect();
        if let Some(check) = named_minimum("Zone minimum width", &items, limit) {
            checks.push(check);
        }
    }
    let on_silk = |layer: PcbLayerId| matches!(layer, F_SILKS | B_SILKS);
    if let Some(limit) = limits.copper_graphic {
        let items: Vec<(i32, String)> = board
            .drawings
            .iter()
            .filter_map(|drawing| match drawing {
                Drawing::Shape(shape) if shape.layer.is_copper() => Some((shape.base.stroke.width, shape_label(shape))),
                _ => None,
            })
            .collect();
        if let Some(check) = named_minimum("Copper graphic width", &items, limit) {
            checks.push(check);
        }
    }
    let mut silk_lines: Vec<(i32, String)> = board
        .drawings
        .iter()
        .filter_map(|drawing| match drawing {
            Drawing::Shape(shape) if on_silk(shape.layer) => Some((shape.base.stroke.width, shape_label(shape))),
            _ => None,
        })
        .collect();
    let mut silk_texts: Vec<(String, i32, i32)> = Vec::new();
    for drawing in &board.drawings {
        match drawing {
            Drawing::Text(text) if on_silk(text.layer) && text.base.visible => {
                silk_texts.push((
                    format!("text {:?} at ({}, {})", text.base.text, millimetres(text.base.pos.x), millimetres(text.base.pos.y)),
                    text.base.size.y,
                    text.base.effective_pen_width(),
                ));
            }
            Drawing::TextBox(textbox) if on_silk(textbox.layer) && textbox.text.visible => {
                silk_texts.push((
                    format!("text {:?} at ({}, {})", textbox.text.text, millimetres(textbox.text.pos.x), millimetres(textbox.text.pos.y)),
                    textbox.text.size.y,
                    textbox.text.effective_pen_width(),
                ));
            }
            _ => {}
        }
    }
    for footprint in &board.footprints {
        for field in &footprint.fields {
            if on_silk(field.text.layer) && field.text.base.visible {
                silk_texts.push((
                    format!(
                        "{} {} at ({}, {})",
                        field.name(),
                        footprint.reference(),
                        millimetres(field.text.base.pos.x),
                        millimetres(field.text.base.pos.y)
                    ),
                    field.text.base.size.y,
                    field.text.base.effective_pen_width(),
                ));
            }
        }
    }
    if let Some(limit) = limits.silk_stroke {
        silk_lines.extend(silk_texts.iter().map(|(label, _, stroke)| (*stroke, label.clone())));
        if let Some(check) = named_minimum("Silkscreen line width", &silk_lines, limit) {
            checks.push(check);
        }
    }
    if let Some(height_limit) = limits.silk_text_height
        && !silk_texts.is_empty()
    {
        let stroke_limit = limits.silk_stroke.unwrap_or(i32::MAX);
        let below: Vec<&(String, i32, i32)> =
            silk_texts.iter().filter(|(_, height, stroke)| *height < height_limit || *stroke < stroke_limit).collect();
        let check = if below.is_empty() {
            let smallest = silk_texts.iter().map(|(_, height, _)| *height).min().unwrap();
            Check::new(Level::Pass, "Silkscreen text size", format!("smallest text {} mm high, minimum {} mm", millimetres(smallest), millimetres(height_limit)))
        } else {
            let worst = below.iter().min_by(|left, right| (left.1, left.2).cmp(&(right.1, right.2))).unwrap();
            let detail = if worst.1 < height_limit {
                format!(
                    "{}: text {} mm high with {} mm stroke is under the minimum {} mm high ({} below the minimum)",
                    worst.0,
                    millimetres(worst.1),
                    millimetres(worst.2),
                    millimetres(height_limit),
                    counted(below.len(), "text")
                )
            } else {
                format!(
                    "{}: stroke {} mm is under the minimum {} mm ({} below the minimum)",
                    worst.0,
                    millimetres(worst.2),
                    millimetres(stroke_limit),
                    counted(below.len(), "text")
                )
            };
            Check::new(Level::Fail, "Silkscreen text size", detail)
        };
        checks.push(check);
    }
    if let Some(web) = limits.mask_web {
        let found = board.design.solder_mask_min_width;
        if found >= web {
            checks.push(Check::new(Level::Pass, "Mask web", format!("{} mm, minimum {} mm", millimetres(found), millimetres(web))));
        } else {
            checks.push(Check::new(
                Level::Warn,
                "Mask web",
                format!(
                    "the board's minimum mask web is {} mm, under {}'s {} mm: the plotted mask can keep slivers that the fab cannot make. Set it in Board Setup > Solder Mask/Paste",
                    millimetres(found),
                    house.name(),
                    millimetres(web)
                ),
            ));
        }
    }
    checks
}

fn board_holes(board: &Board) -> usize {
    let pads = board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.padstack.drill.size.x > 0).count();
    let vias = board.tracks.iter().filter(|item| matches!(item, BoardTrack::Via(_))).count();
    pads + vias
}

pub fn produced_checks(board: &Board, produced: &[super::preflight::Produced]) -> Vec<Check> {
    let files = super::preflight::drill_hits(produced);
    let holes = board_holes(board);
    let detail = format!("{} in the files, {holes} on the board", counted(files, "hole"));
    vec![Check::new(if files == holes { Level::Pass } else { Level::Warn }, "Drill holes", detail)]
}

#[derive(Clone, Copy)]
pub(crate) enum Rules<'a> {
    Beside,
    Text(Option<&'a str>, &'a str),
}

pub(crate) struct Examined {
    pub board: DrcBoard,
    built: bool,
    rules_error: Option<RulesError>,
}

impl Examined {
    pub fn new(path: &Path, board: Board, project: Option<ProjectFile>) -> Examined {
        Examined { board: DrcBoard::new(path, board, project), built: true, rules_error: None }
    }

    pub fn run(&mut self, rules: Rules, every_error: bool) -> Vec<Violation> {
        if std::mem::take(&mut self.built) {
            self.board.finish_connectivity();
        } else {
            self.board.rebuild_connectivity();
        }
        let expr = self.board.expr_board();
        let (mut engine, rules_error) = match rules {
            Rules::Beside => DrcEngine::new(&expr, Some(&self.board.path.with_extension("kicad_dru"))),
            Rules::Text(text, source) => DrcEngine::with_rules_text(&expr, text, source),
        };
        if every_error {
            engine.report_every_error();
        }
        engine.skip_zone_marker_paths();
        let exclusions = effective_exclusions(&expr);
        let options = RunOptions { units: crate::libeval::units::EdaUnits::Mm, report_all_track_errors: every_error, test_footprints: false };
        self.rules_error = rules_error;
        let mut violations = run_tests(&engine, &expr, &self.board.state, options, None);
        resolve_exclusions(&mut violations, &exclusions);
        note_unread(expr.board, &mut violations);
        violations
    }
}

pub(super) fn counted(number: usize, noun: &str) -> String {
    format!("{number} {noun}{}", if number == 1 { "" } else { "s" })
}

pub(super) fn places(violations: &[&Violation]) -> String {
    let shown: Vec<String> = violations.iter().take(3).map(|violation| format!("({}, {})", millimetres(violation.position.x), millimetres(violation.position.y))).collect();
    shown.join(" ")
}

pub fn drc_checks(house: House, path: &Path, board: &Board) -> Vec<Check> {
    let project = std::fs::read_to_string(path.with_extension("kicad_pro")).ok().and_then(|text| ProjectFile::load(&text).ok());
    let copper = Copper::of(board);
    let limits = house.limits(copper);
    let (own, house_found) = rayon::join(
        || {
            let mut examined = Examined::new(path, board.clone(), project);
            let violations = examined.run(Rules::Beside, false);
            let mut counts = (0, 0, 0);
            for violation in &violations {
                match violation.severity(&examined.board.design) {
                    Severity::Error if violation.code == DrcCode::UnconnectedItems => counts.1 += 1,
                    Severity::Error => counts.0 += 1,
                    Severity::Warning => counts.2 += 1,
                    _ => {}
                }
            }
            (counts, examined.rules_error)
        },
        || house_rules::checks(&limits, copper, path, board),
    );
    let ((errors, unconnected, warnings), rules_error) = own;
    let design = match (&rules_error, errors, warnings) {
        (None, 0, 0) => Level::Pass,
        (None, 0, _) => Level::Warn,
        _ => Level::Fail,
    };
    let rules = rules_error.map_or_else(|| "under the project's own rules".to_string(), |error| format!("without the custom rules, which do not compile: {error}"));
    let mut checks = house_found;
    checks.push(Check::new(if unconnected == 0 { Level::Pass } else { Level::Fail }, "Unrouted connections", if unconnected == 0 { "none".to_string() } else { format!("{unconnected}") }));
    checks.push(Check::new(design, "Design rules", format!("{}, {} {rules}", counted(errors, "error"), counted(warnings, "warning"))));
    checks
}

fn listed(names: &[String]) -> String {
    let mut text = names.iter().take(12).cloned().collect::<Vec<_>>().join(", ");
    if names.len() > 12 {
        text.push_str(&format!(" and {} more", names.len() - 12));
    }
    text
}

pub fn assembly_checks(house: House, assembly: &Assembly) -> Vec<Check> {
    let mut checks = vec![Check::new(Level::Info, "Assembly files", format!("{} BOM lines, {} placements", assembly.bom_lines, assembly.placements))];
    if !assembly.unannotated.is_empty() {
        checks.push(Check::new(Level::Fail, "Reference designators", format!("not annotated: {}", listed(&assembly.unannotated))));
    }
    if !assembly.duplicates.is_empty() {
        checks.push(Check::new(Level::Warn, "Reference designators", format!("used more than once, numbered _1, _2: {}", listed(&assembly.duplicates))));
    }
    let numbers = if house == House::Jlcpcb { "LCSC part number" } else { "manufacturer part number" };
    if house.assembles() && !assembly.missing_part_numbers.is_empty() {
        checks.push(Check::new(Level::Warn, "Part numbers", format!("{} without a {numbers}: {}", assembly.missing_part_numbers.len(), listed(&assembly.missing_part_numbers))));
    }
    if !assembly.odd_part_numbers.is_empty() {
        checks.push(Check::new(Level::Warn, "Part numbers", format!("not of the form C1234: {}", listed(&assembly.odd_part_numbers))));
    }
    if !assembly.not_populated.is_empty() {
        checks.push(Check::new(Level::Info, "Not populated", listed(&assembly.not_populated)));
    }
    if !assembly.not_placed.is_empty() {
        checks.push(Check::new(Level::Info, "Not in the placement file", format!("in the BOM, excluded from position files: {}", listed(&assembly.not_placed))));
    }
    if !assembly.left_out.is_empty() {
        checks.push(Check::new(Level::Warn, "Left out of assembly", format!("with pads but excluded from the BOM or placement files: {}", listed(&assembly.left_out))));
    }
    if !assembly.ambiguous.is_empty() {
        checks.push(Check::new(Level::Warn, "Same part?", format!("the assembler cannot tell these apart without a part number: {}", listed(&assembly.ambiguous))));
    }
    if house == House::Jlcpcb {
        if !assembly.rotated.is_empty() {
            checks.push(Check::new(Level::Info, "Rotations", format!("{} turned by the JLCPCB table: {}", counted(assembly.rotated.len(), "part"), listed(&assembly.rotated))));
        }
        if !assembly.rotation_unchecked.is_empty() {
            checks.push(Check::new(Level::Warn, "Rotation not in the table", format!("Check {} in JLCPCB's 3D preview. If a part needs turning, set ft_rotation_offset on its symbol to the degrees to add and check the new export.", assembly.rotation_unchecked.join(", "))));
        }
        if !assembly.rotation_by_name.is_empty() {
            checks.push(Check::new(Level::Warn, "Rotation by package name", format!("Check {} in JLCPCB's 3D preview. Parts with the same package can face different ways. Leave correct placements unchanged. For kelvin-parts imports, ft_rotation_offset replaces the table rotation. Add any adjustment to the value shown above. For other libraries, enter just the adjustment. Recheck the preview after any change.", assembly.rotation_by_name.join(", "))));
        }
    }
    if !house.assembles() {
        checks.push(Check::new(Level::Warn, "Assembly", format!("{} does not assemble boards: the BOM and placement files are for another assembler", house.name())));
    }
    checks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::V2;
    use crate::pcb::padstack::{PadstackMode, INNER_LAYERS};

        #[test]
    fn fab_ring_levels() {
        let cases: &[(&str, fn())] = &[
            ("pcbway_rings_follow_its_published_rows", || {
        let limits = House::Pcbway.limits(Copper::standard(2));
        let level = |found: i32| ring_check("Via annular ring", Some(found), limits.via_ring).level;
        assert_eq!((level(80_000), level(101_600), level(120_000), level(150_000)), (Level::Fail, Level::Warn, Level::Warn, Level::Pass));
        let heavy = House::Pcbway.limits(Copper { layers: 2, outer: 70_000, inner: 70_000 });
        assert_eq!(ring_check("Via annular ring", Some(120_000), heavy.via_ring).level, Level::Fail);
    }),
            ("a_common_via_passes_where_a_pad_ring_of_its_size_would_not", || {
        let limits = House::Jlcpcb.limits(Copper::standard(2));
        assert_eq!(ring_check("Via annular ring", Some(100_000), limits.via_ring).level, Level::Pass);
        assert_eq!(ring_check("Pad annular ring", Some(100_000), limits.pad_ring).level, Level::Fail);
        assert_eq!(ring_check("Pad annular ring", Some(200_000), limits.pad_ring).level, Level::Warn);

    }),
        ];
        crate::test_ref::run_cases(cases);
    }

    #[test]
    fn limits_follow_layer_count_and_copper_weight() {
        let single = House::Jlcpcb.limits(Copper::standard(1));
        assert_eq!((single.drill, single.via_diameter, single.max_board), (300_000, Some(500_000), (606_000_000, 510_000_000)));
        let heavy = House::Jlcpcb.limits(Copper { layers: 2, outer: 70_000, inner: 70_000 });
        assert_eq!((heavy.outer.track, heavy.outer.space, heavy.pad_ring.least), (160_000, 160_000, 254_000));
        let stacked = House::Jlcpcb.limits(Copper { layers: 4, outer: 35_000, inner: 70_000 });
        assert_eq!((stacked.outer.track, stacked.inner.track), (90_000, 150_000));
        let drills: Vec<i32> = [2, 4, 6].map(|layers| House::Oshpark.limits(Copper::standard(layers)).drill).to_vec();
        assert_eq!(drills, [254_000, 254_000, 203_200]);
        assert!(!House::Oshpark.offers_weight(Copper { layers: 4, outer: 70_000, inner: 17_500 }));
        assert!(House::Oshpark.offers_weight(Copper { layers: 4, outer: 43_200, inner: 17_500 }));
    }

    #[test]
    fn rings_and_diameters_are_taken_over_every_copper_layer_of_a_padstack() {
        let via = "(via (at 10 10) (size 0.7) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (uuid \"eeeeeeee-0000-4000-8000-000000000001\"))";
        let footprint = "(footprint \"T\" (layer \"F.Cu\") (uuid \"eeeeeeee-0000-4000-8000-000000000100\") (at 0 0) (pad \"1\" thru_hole circle (at 20 20) (size 1.2 1.2) (drill 0.8) (layers \"*.Cu\") (uuid \"eeeeeeee-0000-4000-8000-000000000101\")))";
        let (_, mut board) = super::super::house_rules::tests::board("padstack-layers", None, &[via, footprint]);
        let square = |size: i32| V2::new(size, size);
        for item in board.tracks.iter_mut() {
            if let BoardTrack::Via(via) = item {
                via.padstack.mode = PadstackMode::FrontInnerBack;
                via.padstack.set_size(square(700_000), F_CU);
                via.padstack.set_size(square(360_000), INNER_LAYERS);
                via.padstack.set_size(square(700_000), B_CU);
            }
        }
        let found = |board: &Board, title: &str| {
            let checks = board_checks(House::Jlcpcb, board);
            checks.into_iter().find(|check| check.title == title).unwrap_or_else(|| panic!("no {title} row"))
        };
        assert_eq!(found(&board, "Via annular ring").level, Level::Pass, "a 2 layer board has no inner layer");
        board.set_copper_layer_count(4);
        let ring = found(&board, "Via annular ring");
        assert_eq!((ring.level, ring.detail.contains("0.03 mm")), (Level::Fail, true), "{}", ring.detail);
        let diameter = found(&board, "Via diameter");
        assert!(diameter.detail.contains("0.36 mm"), "{}", diameter.detail);
        for (mode, layer) in [(PadstackMode::FrontInnerBack, B_CU), (PadstackMode::Custom, PcbLayerId(6))] {
            let mut board = board.clone();
            let pad = &mut board.footprints[0].pads[0];
            pad.padstack.mode = mode;
            pad.padstack.set_size(square(1_200_000), F_CU);
            pad.padstack.set_size(square(1_200_000), INNER_LAYERS);
            pad.padstack.set_size(square(1_200_000), B_CU);
            pad.padstack.set_size(square(850_000), layer);
            let ring = found(&board, "Pad annular ring");
            assert_eq!((ring.level, ring.detail.contains("0.025 mm")), (Level::Fail, true), "{mode:?}: {}", ring.detail);
        }
    }

    #[test]
    fn the_preflight_checks_zone_copper_graphics_and_silk() {
        let zone = |thickness: &str| {
            format!("(zone (net \"GND\") (name \"GNDPOUR\") (layer \"F.Cu\") (uuid \"eeeeeeee-0000-4000-8000-000000000050\") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness {thickness}) (filled_areas_thickness no) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 5 5) (xy 35 5) (xy 35 25) (xy 5 25))))")
        };
        let line = |width: &str| {
            format!("(gr_line (start 5 5) (end 30 5) (stroke (width {width}) (type solid)) (layer \"F.Cu\") (uuid \"eeeeeeee-0000-4000-8000-000000000051\"))")
        };
        let silk = |size: &str, stroke: &str| {
            format!("(gr_text \"SILK\" (at 10 10) (layer \"F.SilkS\") (uuid \"eeeeeeee-0000-4000-8000-000000000052\") (effects (font (size {size}) (thickness {stroke}) (bold no) (italic no))))")
        };
        let row = |board: &Board, title: &str| board_checks(House::Jlcpcb, board).into_iter().find(|check| check.title == title);
        let (_, thin) = super::super::house_rules::tests::board("preflight-thin", None, &[&zone("0.1"), &line("0.1"), &silk("1 0.5", "0.05")]);
        let zone_row = row(&thin, "Zone minimum width").expect("a zone row appears with a zone");
        assert_eq!((zone_row.level, zone_row.detail.contains("GNDPOUR")), (Level::Fail, true), "{}", zone_row.detail);
        let copper_row = row(&thin, "Copper graphic width").expect("a copper graphic row appears with a copper drawing");
        assert_eq!(copper_row.level, Level::Fail, "{}", copper_row.detail);
        let silk_line = row(&thin, "Silkscreen line width").expect("a silkscreen line row appears with silk");
        assert_eq!(silk_line.level, Level::Fail, "{}", silk_line.detail);
        let silk_text = row(&thin, "Silkscreen text size").expect("a silkscreen text row appears with silk text");
        assert_eq!(silk_text.level, Level::Fail, "{}", silk_text.detail);
        let (_, sound) = super::super::house_rules::tests::board("preflight-sound", None, &[&zone("0.25"), &line("0.15"), &silk("1.2 1.0", "0.15")]);
        for title in ["Zone minimum width", "Copper graphic width", "Silkscreen line width", "Silkscreen text size"] {
            let check = row(&sound, title).unwrap_or_else(|| panic!("no {title} row"));
            assert_eq!(check.level, Level::Pass, "{title}: {}", check.detail);
        }
        let (_, bare) = super::super::house_rules::tests::board("preflight-bare", None, &[]);
        for title in ["Zone minimum width", "Copper graphic width", "Silkscreen line width", "Silkscreen text size"] {
            assert!(row(&bare, title).is_none(), "no {title} row without items of that kind");
        }
    }

    #[test]
    fn a_mask_web_under_the_house_minimum_warns() {
        let (_, mut board) = super::super::house_rules::tests::board("mask-web", None, &[]);
        let row = |board: &Board| board_checks(House::Jlcpcb, board).into_iter().find(|check| check.title == "Mask web").expect("a Mask web row");
        let under = row(&board);
        assert_eq!((under.level, under.detail.contains("is 0 mm"), under.detail.contains("0.1 mm")), (Level::Warn, true, true), "{}", under.detail);
        board.design.solder_mask_min_width = 200_000;
        let over = row(&board);
        assert_eq!((over.level, over.detail.contains("0.2 mm")), (Level::Pass, true), "{}", over.detail);
    }

    #[test]
    fn the_drill_count_matches_a_board_with_a_slot_and_a_via() {
        let via = |at: i32, uuid: &str| format!("(via (at {at} {at}) (size 0.7) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (uuid \"{uuid}\"))");
        let pad = |n: u32| format!("(pad \"{n}\" thru_hole circle (at {} 20) (size 1.2 1.2) (drill 0.8) (layers \"*.Cu\") (uuid \"eeeeeeee-0000-4000-8000-0000000001{n:02}\"))", 20 + n * 10);
        let footprint = format!("(footprint \"T\" (layer \"F.Cu\") (uuid \"eeeeeeee-0000-4000-8000-000000000100\") (at 0 0) {} {} {} {})", pad(1), pad(2), pad(3), pad(4));
        let first_via = via(10, "eeeeeeee-0000-4000-8000-000000000201");
        let second_via = via(30, "eeeeeeee-0000-4000-8000-000000000202");
        let items = [first_via.as_str(), second_via.as_str(), footprint.as_str()];
        let (_, mut board) = super::super::house_rules::tests::board("drill-count", None, &items);
        board.footprints[0].pads[3].padstack.drill.size = V2::new(1_600_000, 800_000);
        let excellon = "M48\nINCH,LZ\nT1F00S00C0.032\n%\nG05\nT1\nX100Y100\nX200Y100\nX300Y100\nX400Y100\nX450Y100\nX500Y100G85X600Y100G05\nM30\n";
        let produced = super::super::preflight::read(&[("board.drl".to_owned(), excellon.as_bytes().to_vec())]);
        assert_eq!(super::super::preflight::drill_hits(&produced), 6);
        let checks = produced_checks(&board, &produced);
        assert_eq!(checks.len(), 1);
        assert_eq!((checks[0].level, checks[0].detail.as_str()), (Level::Pass, "6 holes in the files, 6 on the board"), "{}", checks[0].detail);
    }
}
