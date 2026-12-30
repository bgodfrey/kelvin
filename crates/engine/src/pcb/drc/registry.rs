// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider.h (DRC_TEST_PROVIDER_REGISTRY). KiCad registers each provider
// from a static object, so the providers run in the link order of pcbnew/CMakeLists.txt; this list keeps that order.

use super::code::DrcCode;
use super::code::DrcCode::*;
use super::provider::Provider;
use super::{
    annular_width, connection_width, connectivity, copper_clearance, courtyard_clearance, creepage, diff_pair_coupling, disallow, edge_clearance, footprint_checks, hole_size, hole_to_hole, library_parity, line_width, matched_length, misc, physical_clearance, schematic_parity, silk_clearance, sliver_checker, solder_mask, text_dims, text_mirroring, track_angle, track_segment_length, track_width, via_diameter, via_stack, zone_connections,
};

pub struct ProviderEntry {
    pub name: &'static str,
    pub run: Option<Provider>,
    pub codes: &'static [DrcCode],
    pub phase: Option<&'static str>,
}

pub const PROVIDERS: &[ProviderEntry] = &[
    ProviderEntry {
        name: "annular_width",
        run: Some(annular_width::run),
        codes: &[AnnularWidth],
        phase: Some("Checking pad & via annular rings..."),
    },
    ProviderEntry {
        name: "disallow",
        run: Some(disallow::run),
        codes: &[AllowedItems, TextOnEdgecuts],
        phase: Some("Checking keepouts & disallow constraints..."),
    },
    ProviderEntry { name: "creepage", run: Some(creepage::run), codes: &[Creepage], phase: Some("Checking creepage...") },
    ProviderEntry {
        name: "connectivity",
        run: Some(connectivity::run),
        codes: &[DanglingTrack, DanglingVia, TrackOnPostMachinedLayer, TrackNotCenteredOnVia, IsolatedCopper, UnconnectedItems],
        phase: Some("Checking pad, via and zone connections..."),
    },
    ProviderEntry {
        name: "connection_width",
        run: Some(connection_width::run),
        codes: &[ConnectionWidth],
        phase: Some("Checking nets for minimum connection width..."),
    },
    ProviderEntry {
        name: "copper_clearance",
        run: Some(copper_clearance::run),
        codes: &[Clearance, HoleClearance, ShortingItems, TracksCrossing, ZonesIntersect],
        phase: Some("Checking track & via clearances..."),
    },
    ProviderEntry {
        name: "physical_clearance",
        run: Some(physical_clearance::run),
        codes: &[Clearance, HoleClearance],
        phase: Some("Gathering physical items..."),
    },
    ProviderEntry {
        name: "courtyard_clearance",
        run: Some(courtyard_clearance::run),
        codes: &[MalformedCourtyard, MissingCourtyard, NpthInCourtyard, OverlappingFootprints, PthInCourtyard],
        phase: Some("Checking footprint courtyard definitions..."),
    },
    ProviderEntry {
        name: "edge_clearance",
        run: Some(edge_clearance::run),
        codes: &[EdgeClearance, SilkEdgeClearance, CopperOutsideBoard],
        phase: Some("Checking copper to board edge clearances..."),
    },
    ProviderEntry {
        name: "footprint_checks",
        run: Some(footprint_checks::run),
        codes: &[FootprintTypeMismatch, PadThWithNoHole, Padstack, PadstackInvalid, ShortingItems, Footprint, FootprintScaledWithPads],
        phase: Some("Checking footprints..."),
    },
    ProviderEntry {
        name: "hole_to_hole",
        run: Some(hole_to_hole::run),
        codes: &[DrilledHolesColocated, DrilledHolesTooClose],
        phase: Some("Checking hole to hole clearances..."),
    },
    ProviderEntry {
        name: "hole_size",
        run: Some(hole_size::run),
        codes: &[DrillOutOfRange, MicroviaDrillOutOfRange],
        phase: Some("Checking pad holes..."),
    },
    ProviderEntry {
        name: "library_parity",
        run: Some(library_parity::run),
        codes: &[LibFootprintIssues, LibFootprintMismatch],
        phase: Some("Loading footprint library table..."),
    },
    ProviderEntry { name: "line_width", run: Some(line_width::run), codes: &[TextThickness], phase: Some("Checking graphic line widths...") },
    ProviderEntry {
        name: "schematic_parity",
        run: Some(schematic_parity::run),
        codes: &[DuplicateFootprint, ExtraFootprint, FootprintFilters, MissingFootprint, NetConflict, SchematicFieldsParity, SchematicParity],
        phase: Some("Checking PCB to schematic parity..."),
    },
    ProviderEntry {
        name: "misc",
        run: Some(misc::run),
        codes: &[AssertionFailure, DisabledLayerItem, GenericError, GenericWarning, InvalidOutline, MissingTuningProfile, UnresolvedVariable],
        phase: Some("Checking board outline..."),
    },
    ProviderEntry { name: "text_dims", run: Some(text_dims::run), codes: &[TextHeight, TextThickness, LineWidth], phase: Some("Checking text dimensions...") },
    ProviderEntry { name: "track_angle", run: Some(track_angle::run), codes: &[TrackAngle], phase: Some("Checking track angles...") },
    ProviderEntry { name: "track_width", run: Some(track_width::run), codes: &[TrackWidth], phase: Some("Checking track widths...") },
    ProviderEntry {
        name: "track_segment_length",
        run: Some(track_segment_length::run),
        codes: &[TrackSegmentLength],
        phase: Some("Checking track segment lengths..."),
    },
    ProviderEntry {
        name: "zone_connections",
        run: Some(zone_connections::run),
        codes: &[StarvedThermal],
        phase: Some("Checking thermal reliefs..."),
    },
    ProviderEntry { name: "via_diameter", run: Some(via_diameter::run), codes: &[ViaDiameter], phase: Some("Checking via diameters...") },
    ProviderEntry {
        name: "microvia_stack",
        run: Some(via_stack::run),
        codes: &[MicroviaStackNotFilled, MicroviaStackDepth],
        phase: Some("Checking hole aspect ratios and microvia stacks..."),
    },
    ProviderEntry { name: "microvia_constructability", run: Some(via_stack::run_constructability), codes: &[HoleAspectRatio, MicroviaCrossesCore, MicroviaSpansDielectrics], phase: None },
    ProviderEntry {
        name: "solder_mask",
        run: Some(solder_mask::run),
        codes: &[SilkMaskClearance, SoldermaskBridge],
        phase: Some("Building solder mask..."),
    },
    ProviderEntry {
        name: "silk_clearance",
        run: Some(silk_clearance::run),
        codes: &[SilkClearance, SilkMaskClearance],
        phase: Some("Checking silkscreen for overlapping items..."),
    },
    ProviderEntry {
        name: "matched_length",
        run: Some(matched_length::run),
        codes: &[LengthOutOfRange, SkewOutOfRange, ViaCountOutOfRange, NetChainReturnPath, NetChainStubLength],
        phase: Some("Gathering length-constrained connections..."),
    },
    ProviderEntry {
        name: "diff_pair_coupling",
        run: Some(diff_pair_coupling::run),
        codes: &[DiffPairGapOutOfRange, DiffPairUncoupledLengthTooLong, ViaCountOutOfRange],
        phase: None,
    },
    ProviderEntry {
        name: "sliver_checker",
        run: Some(sliver_checker::run),
        codes: &[CopperSliver],
        phase: Some("Running sliver detection on copper layers..."),
    },
    ProviderEntry {
        name: "text_mirroring",
        run: Some(text_mirroring::run),
        codes: &[MirroredTextOnFrontLayer, NonmirroredTextOnBackLayer],
        phase: Some("Checking text mirroring..."),
    },
];

const BACKPLANE_PROVIDERS: [&str; 3] = ["line_width", "microvia_stack", "microvia_constructability"];

pub fn providers() -> impl Iterator<Item = &'static ProviderEntry> {
    PROVIDERS.iter().filter(|entry| crate::backplane::compatible() || !BACKPLANE_PROVIDERS.contains(&entry.name))
}

pub fn ported_codes() -> Vec<DrcCode> {
    let mut codes: Vec<DrcCode> = PROVIDERS.iter().filter(|p| p.run.is_some()).flat_map(|p| p.codes.iter().copied()).collect();
    codes.retain(|code| PROVIDERS.iter().all(|p| p.run.is_some() || !p.codes.contains(code)));
    codes.sort();
    codes.dedup();
    codes
}
