use std::path::Path;

use crate::jobs::{DrillFormat, DrillOrigin, DrillUnits, ExportPcbDrill, ExportPcbGerbers, ZerosFormat};
use crate::pcb::board::Board;
use crate::pcb::board_stackup::board_stackup;
use crate::pcb::layer::*;
use crate::pcb::setup::StackupItemType;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum House {
    Jlcpcb,
    Pcbway,
    Oshpark,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bound {
    pub least: i32,
    pub advised: i32,
}

const fn bound(least: i32, advised: i32) -> Bound {
    Bound { least, advised }
}

const fn exactly(value: i32) -> Bound {
    bound(value, value)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Conductor {
    pub track: i32,
    pub space: i32,
}

const fn conductor(track: i32, space: i32) -> Conductor {
    Conductor { track, space }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Copper {
    pub layers: i32,
    pub outer: i32,
    pub inner: i32,
}

pub const ONE_OUNCE: i32 = 35_000;

pub fn ounces(thickness: i32) -> f64 {
    f64::from(thickness) / f64::from(ONE_OUNCE)
}

impl Copper {
    pub const fn standard(layers: i32) -> Copper {
        Copper { layers, outer: ONE_OUNCE, inner: ONE_OUNCE }
    }

    pub fn of(board: &Board) -> Copper {
        let stackup = board_stackup(board);
        let heaviest = |outer: bool| {
            stackup
                .items
                .iter()
                .filter(|item| item.item_type == StackupItemType::Copper && matches!(item.layer, F_CU | B_CU) == outer)
                .map(|item| item.sublayers.iter().map(|sublayer| sublayer.thickness).sum::<i32>())
                .filter(|thickness| *thickness > 0)
                .max()
        };
        let outer = heaviest(true).unwrap_or(ONE_OUNCE);
        Copper { layers: board.copper_layer_count, outer, inner: heaviest(false).unwrap_or(outer) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    pub outer: Conductor,
    pub inner: Conductor,
    pub drill: i32,
    pub via_diameter: Option<i32>,
    pub via_ring: Bound,
    pub pad_ring: Bound,
    pub npth: Option<i32>,
    pub edge: Bound,
    pub via_hole_gap: Bound,
    pub pad_hole_gap: Bound,
    pub pad_to_track: Option<Bound>,
    pub inner_drill_gap: Option<i32>,
    pub min_board: (i32, i32),
    pub max_board: (i32, i32),
    pub zone_width: Option<i32>,
    pub copper_graphic: Option<i32>,
    pub mask_web: Option<i32>,
    pub silk_stroke: Option<i32>,
    pub silk_text_height: Option<i32>,
    pub thickness_tolerance_percent: f64,
}

const fn um(value: i32) -> i32 {
    value * 1000
}

const fn mm(width: i32, height: i32) -> (i32, i32) {
    (um(width), um(height))
}

fn jlc_conductor(thickness: i32, multi: bool) -> Conductor {
    let both = |value: i32| conductor(value, value);
    match ounces(thickness) {
        weight if weight <= 1.5 => both(if multi { um(90) } else { um(100) }),
        weight if weight <= 2.25 => both(if multi { um(150) } else { um(160) }),
        weight if weight <= 3.0 => both(um(200)),
        weight if weight <= 4.0 => both(um(250)),
        _ => both(um(300)),
    }
}

fn jlc_limits(copper: Copper) -> Limits {
    let multi = copper.layers > 2;
    let single = copper.layers == 1;
    let light = ounces(copper.outer) <= 1.5;
    let outer = jlc_conductor(copper.outer, multi);
    Limits {
        outer,
        inner: if multi { jlc_conductor(copper.inner, true) } else { outer },
        drill: if single { um(300) } else { um(150) },
        via_diameter: Some(if single { um(500) } else { um(250) }),
        via_ring: bound(um(50), um(75)),
        pad_ring: match (light, multi) {
            (false, _) => exactly(um(254)),
            (true, true) => bound(um(150), um(200)),
            (true, false) => bound(um(180), um(250)),
        },
        npth: Some(um(500)),
        edge: exactly(um(200)),
        via_hole_gap: exactly(um(200)),
        pad_hole_gap: exactly(um(450)),
        pad_to_track: light.then(|| bound(um(90), um(100))),
        inner_drill_gap: None,
        min_board: mm(3000, 3000),
        max_board: match copper.layers {
            1 => mm(606_000, 510_000),
            2 => mm(670_000, 600_000),
            4 => mm(663_000, 593_000),
            _ => mm(656_000, 586_000),
        },
        zone_width: Some(if copper.layers <= 2 { 101_600 } else { 88_900 }),
        copper_graphic: Some(if copper.layers <= 2 { 101_600 } else { 88_900 }),
        mask_web: Some(um(100)),
        silk_stroke: Some(um(150)),
        silk_text_height: Some(1_000_000),
        thickness_tolerance_percent: 10.0,
    }
}

fn pcbway_conductor(thickness: i32) -> Conductor {
    match ounces(thickness) {
        weight if weight <= 1.5 => conductor(um(100), um(100)),
        weight if weight <= 2.5 => conductor(152_400, 177_800),
        _ => conductor(203_200, 254_000),
    }
}

fn pcbway_limits(copper: Copper) -> Limits {
    let multi = copper.layers > 2;
    let weight = ounces(copper.outer);
    let (via_ring, pad_ring) = if weight <= 1.5 {
        (bound(101_600, um(150)), exactly(um(150)))
    } else if weight <= 2.5 {
        (bound(152_400, 177_800), bound(um(254), 304_800))
    } else {
        (bound(152_400, 203_200), bound(304_800, 355_600))
    };
    Limits {
        outer: pcbway_conductor(copper.outer),
        inner: pcbway_conductor(if multi { copper.inner } else { copper.outer }),
        drill: um(150),
        via_diameter: None,
        via_ring,
        pad_ring,
        npth: None,
        edge: bound(um(200), um(250)),
        via_hole_gap: bound(0, 279_400),
        pad_hole_gap: bound(330_200, 406_400),
        pad_to_track: None,
        inner_drill_gap: None,
        min_board: mm(3000, 3000),
        max_board: if multi { mm(560_000, 1_150_000) } else { mm(600_000, 1_200_000) },
        zone_width: Some(127_000),
        copper_graphic: Some(127_000),
        mask_web: Some(if weight < 2.0 { 101_600 } else { 127_000 }),
        silk_stroke: Some(um(150)),
        silk_text_height: Some(800_000),
        thickness_tolerance_percent: 10.0,
    }
}

fn oshpark_limits(copper: Copper) -> Limits {
    let multi = copper.layers > 2;
    let space = if multi { um(127) } else { 152_400 };
    let ring = exactly(if multi { 101_600 } else { um(127) });
    let drill = if copper.layers >= 6 { 203_200 } else { um(254) };
    Limits {
        outer: conductor(space, space),
        inner: conductor(space, space),
        drill,
        via_diameter: None,
        via_ring: ring,
        pad_ring: ring,
        npth: Some(drill),
        edge: exactly(um(381)),
        via_hole_gap: bound(0, um(127)),
        pad_hole_gap: bound(0, um(127)),
        pad_to_track: None,
        inner_drill_gap: multi.then_some(um(254)),
        min_board: mm(6350, 6350),
        max_board: mm(406_400, 558_800),
        zone_width: Some(space),
        copper_graphic: Some(space),
        mask_web: Some(101_600),
        silk_stroke: Some(127_000),
        silk_text_height: None,
        thickness_tolerance_percent: 10.0,
    }
}

impl House {
    pub const ALL: [House; 3] = [House::Jlcpcb, House::Pcbway, House::Oshpark];

    pub fn from_id(id: &str) -> Option<House> {
        House::ALL.into_iter().find(|house| house.id() == id)
    }

    pub fn id(self) -> &'static str {
        match self {
            House::Jlcpcb => "jlcpcb",
            House::Pcbway => "pcbway",
            House::Oshpark => "oshpark",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            House::Jlcpcb => "JLCPCB",
            House::Pcbway => "PCBWay",
            House::Oshpark => "OSH Park",
        }
    }

    pub fn sources(self) -> &'static [&'static str] {
        match self {
            House::Jlcpcb => &[
                "https://jlcpcb.com/help/article/how-to-generate-gerber-and-drill-files-in-kicad-9",
                "https://jlcpcb.com/help/article/bill-of-materials-for-pcb-assembly",
                "https://jlcpcb.com/help/article/pick-place-file-for-pcb-assembly",
                "https://jlcpcb.com/capabilities/pcb-capabilities",
                "https://github.com/bennymeg/Fabrication-Toolkit/blob/master/plugins/transformations.csv",
            ],
            House::Pcbway => &[
                "https://www.pcbway.com/helpcenter/generate_gerber/How_to_Export_Gerber__BOM__and_Pick_and_Place_Files_in_KiCad_9_0.html",
                "https://www.pcbway.com/assembly-file-requirements.html",
                "https://www.pcbway.com/img/images/pcbway/Sample_BOM_PCBWay.xlsx",
                "https://www.pcbway.com/capabilities.html",
                "https://www.pcbway.com/multi-layer-laminated-structure.html",
            ],
            House::Oshpark => &[
                "https://docs.oshpark.com/design-tools/kicad/generating-kicad-gerbers/",
                "http://docs.oshpark.com/troubleshooting/naming-pattern/",
                "https://docs.oshpark.com/services/two-layer/",
                "https://docs.oshpark.com/services/four-layer/",
                "https://docs.oshpark.com/services/six-layer/",
            ],
        }
    }

    pub fn assembles(self) -> bool {
        self != House::Oshpark
    }

    pub fn layer_counts(self) -> &'static [i32] {
        match self {
            House::Jlcpcb => &[1, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30, 32],
            House::Pcbway => &[1, 2, 4, 6, 8, 10, 12, 14],
            House::Oshpark => &[2, 4, 6],
        }
    }

    pub fn thicknesses_mm(self) -> &'static [f64] {
        match self {
            House::Jlcpcb => &[0.4, 0.6, 0.8, 1.0, 1.2, 1.6, 2.0],
            House::Pcbway => &[0.2, 0.4, 0.6, 0.8, 1.0, 1.2, 1.6, 2.0, 2.4, 2.6, 2.8, 3.0, 3.2],
            House::Oshpark => &[1.6],
        }
    }

    pub fn limits(self, copper: Copper) -> Limits {
        match self {
            House::Jlcpcb => jlc_limits(copper),
            House::Pcbway => pcbway_limits(copper),
            House::Oshpark => oshpark_limits(copper),
        }
    }

    pub fn offers_weight(self, copper: Copper) -> bool {
        let multi = copper.layers > 2;
        let (outer, inner): (&[f64], &[f64]) = match self {
            House::Jlcpcb if multi => (&[1.0, 2.0], &[0.5, 1.0, 2.0]),
            House::Jlcpcb => (&[1.0, 2.0, 2.5, 3.5, 4.5], &[]),
            House::Pcbway => (&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0], &[0.5, 1.0, 1.5, 2.0, 3.0, 4.0]),
            House::Oshpark => (&[1.0], &[0.5]),
        };
        let listed = |offered: &[f64], thickness: i32| offered.iter().any(|weight| (weight - ounces(thickness)).abs() <= 0.25);
        listed(outer, copper.outer) && (!multi || listed(inner, copper.inner))
    }

    pub fn layers(self, enabled: Lset) -> Vec<PcbLayerId> {
        let mut layers: Vec<PcbLayerId> = enabled.cu_stack();
        for layer in [F_PASTE, B_PASTE, F_SILKS, B_SILKS, F_MASK, B_MASK, EDGE_CUTS] {
            if enabled.contains(layer) {
                layers.push(layer);
            }
        }
        layers
    }

    fn x2(self) -> bool {
        self != House::Pcbway
    }

    fn protel_names(self) -> bool {
        self != House::Pcbway
    }

    fn combined_drill(self) -> bool {
        self != House::Jlcpcb
    }

    fn routed_slots(self) -> bool {
        self == House::Pcbway
    }

    pub fn gerber_job(self, board: &Path, layers: &[PcbLayerId], output: &Path, check_zones: bool) -> ExportPcbGerbers {
        let mut job = plain_gerber_job(board, layers, output, check_zones);
        job.gerber.use_x2_format = self.x2();
        job.gerber.use_protel_file_extension = self.protel_names();
        job
    }

    pub fn drill_job(self, board: &Path, output: &Path) -> ExportPcbDrill {
        let mut job = ExportPcbDrill::default();
        job.filename = board.to_string_lossy().into_owned();
        job.base.set_configured_output_path(&directory(output));
        job.format = DrillFormat::Excellon;
        job.drill_units = DrillUnits::Mm;
        job.zero_format = ZerosFormat::Decimal;
        job.drill_origin = DrillOrigin::Abs;
        job.excellon_oval_drill_route = self.routed_slots();
        job.excellon_mirror_y = false;
        job.excellon_minimal_header = false;
        job.excellon_combine_pth_npth = self.combined_drill();
        job.generate_map = false;
        job.generate_report = false;
        job.generate_tenting = false;
        job.gerber_precision = 6;
        job
    }

    pub fn gerber_cli_args(self, board: &Path, layers: &[PcbLayerId], output: &Path, check_zones: bool) -> Vec<String> {
        let mut args: Vec<String> = ["pcb", "export", "gerbers", "--layers"].map(String::from).to_vec();
        args.push(layer_list(layers));
        args.extend(["--precision".into(), "6".into()]);
        if check_zones {
            args.push("--check-zones".into());
        }
        if !self.x2() {
            args.push("--no-x2".into());
        }
        if !self.protel_names() {
            args.push("--no-protel-ext".into());
        }
        args.extend(["--output".into(), directory(output), board.to_string_lossy().into_owned()]);
        args
    }

    pub fn drill_cli_args(self, board: &Path, output: &Path) -> Vec<String> {
        let mut args: Vec<String> = ["pcb", "export", "drill", "--format", "excellon", "--excellon-units", "mm", "--excellon-zeros-format", "decimal", "--drill-origin", "absolute", "--excellon-oval-format"]
            .map(String::from)
            .to_vec();
        args.push(if self.routed_slots() { "route" } else { "alternate" }.into());
        if !self.combined_drill() {
            args.push("--excellon-separate-th".into());
        }
        args.extend(["--output".into(), directory(output), board.to_string_lossy().into_owned()]);
        args
    }

    pub fn upload_name(self, stem: &str, file_name: &str) -> String {
        let safe = safe_name(stem);
        let renamed = match file_name.strip_prefix(stem) {
            Some(rest) => format!("{safe}{rest}"),
            None => file_name.to_string(),
        };
        if self != House::Oshpark {
            return renamed;
        }
        let Some((_, extension)) = renamed.rsplit_once('.') else { return renamed };
        let suffix = match extension {
            "gtl" => "GTL",
            "gbl" => "GBL",
            "gto" => "GTO",
            "gbo" => "GBO",
            "gts" => "GTS",
            "gbs" => "GBS",
            "gtp" => "GTP",
            "gbp" => "GBP",
            "gm1" => "GKO",
            "drl" => "XLN",
            other => match other.strip_prefix('g').and_then(|ordinal| ordinal.parse::<u32>().ok()) {
                Some(ordinal) => return format!("{safe}.G{}L", ordinal + 1),
                None => return renamed,
            },
        };
        format!("{safe}.{suffix}")
    }
}

pub(super) fn plain_gerber_job(board: &Path, layers: &[PcbLayerId], output: &Path, check_zones: bool) -> ExportPcbGerbers {
    let mut job = ExportPcbGerbers::default();
    job.plot.filename = board.to_string_lossy().into_owned();
    job.base.set_configured_output_path(&directory(output));
    job.plot.arg_layers = Some(layer_list(layers));
    job.plot.arg_common_layers = Some(String::new());
    job.plot.plot_footprint_values = true;
    job.plot.plot_ref_des = true;
    job.plot.plot_drawing_sheet = false;
    job.plot.sketch_pads_on_fab_layers = false;
    job.plot.hide_dnp_fps_on_fab_layers = false;
    job.plot.sketch_dnp_fps_on_fab_layers = false;
    job.plot.crossout_dnp_fps_on_fab_layers = false;
    job.plot.subtract_solder_mask_from_silk = false;
    job.plot.use_drill_origin = false;
    job.plot.check_zones_before_plot = check_zones;
    job.gerber.disable_aperture_macros = false;
    job.gerber.include_netlist_attributes = true;
    job.gerber.use_x2_format = true;
    job.gerber.use_protel_file_extension = true;
    job.gerber.precision = 6;
    job
}

pub fn safe_name(stem: &str) -> String {
    stem.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' }).collect()
}

pub fn layer_list(layers: &[PcbLayerId]) -> String {
    layers.iter().map(|layer| layer.name()).collect::<Vec<_>>().join(",")
}

fn directory(output: &Path) -> String {
    let mut text = output.to_string_lossy().into_owned();
    if !text.ends_with('/') && !text.ends_with('\\') {
        text.push('/');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oshpark_names_follow_its_pattern() {
        let house = House::Oshpark;
        for (from, to) in [("my board-F_Cu.gtl", "my_board.GTL"), ("my board-In1_Cu.g1", "my_board.G2L"), ("my board-Edge_Cuts.gm1", "my_board.GKO"), ("my board.drl", "my_board.XLN")] {
            assert_eq!(house.upload_name("my board", from), to);
        }
        assert_eq!(House::Jlcpcb.upload_name("über", "über-F_Cu.gtl"), "_ber-F_Cu.gtl");
    }
}
