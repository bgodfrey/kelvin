// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/openems/openems_csxcad_xml.cpp.

use std::f64::consts::PI;
use std::fmt::Write;

use super::settings::{BoundaryType, ExcitationType, GlobalSettings, PortConfig};
use super::solver::Complex;
use super::{BoardEmModel, CopperPad, CopperPoly, CopperSegment, Point, StackupLayer};
use crate::pcb::layer::F_CU;

const EPS0: f64 = 8.8541878128e-12;

fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

fn scientific(value: f64) -> String {
    let text = format!("{value:.6e}");
    let (digits, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let (sign, exponent) = exponent.strip_prefix('-').map_or(('+', exponent), |exponent| ('-', exponent));
    format!("{digits}e{sign}{exponent:0>2}")
}

fn coord_list(lines: &[f64]) -> String {
    lines.iter().map(|line| format!("{line:.4}")).collect::<Vec<_>>().join(",")
}

fn boundary_name(boundary: BoundaryType) -> &'static str {
    match boundary {
        BoundaryType::Pml8 => "PML_8",
        BoundaryType::Mur => "MUR",
        BoundaryType::Pec => "PEC",
        BoundaryType::Pmc => "PMC",
    }
}

struct Xml(String);

type Corner = (f64, f64, f64);

impl Xml {
    fn line(&mut self, depth: usize, text: std::fmt::Arguments<'_>) {
        writeln!(self.0, "{:1$}{text}", "", depth * 2).expect("text grows");
    }

    fn corners(&mut self, from: Corner, to: Corner) {
        for (name, at) in [("P1", from), ("P2", to)] {
            self.line(6, format_args!("<{name} X=\"{:.4}\" Y=\"{:.4}\" Z=\"{:.4}\"/>", at.0, at.1, at.2));
        }
    }

    fn solid_box(&mut self, priority: i32, from: Corner, to: Corner) {
        self.line(5, format_args!("<Box Priority=\"{priority}\">"));
        self.corners(from, to);
        self.line(5, format_args!("</Box>"));
    }

    fn cylinder(&mut self, priority: i32, radius: f64, at: Point, (bottom, top): (f64, f64)) {
        self.line(5, format_args!("<Cylinder Priority=\"{priority}\" Radius=\"{radius:.4}\">"));
        self.corners((at.0, at.1, bottom), (at.0, at.1, top));
        self.line(5, format_args!("</Cylinder>"));
    }

    fn polygon(&mut self, priority: i32, z: f64, vertices: &[Point]) {
        self.line(5, format_args!("<LinPoly Priority=\"{priority}\" Elevation=\"{z:.4}\" Length=\"0.0000\" NormDir=\"2\">"));
        for vertex in vertices {
            self.line(6, format_args!("<Vertex X1=\"{:.4}\" X2=\"{:.4}\"/>", vertex.0, vertex.1));
        }
        self.line(5, format_args!("</LinPoly>"));
    }

    fn property(&mut self, tag: &str, attributes: &str, head: &str, primitives: impl FnOnce(&mut Xml)) {
        self.line(3, format_args!("<{tag} {attributes}>"));
        if !head.is_empty() {
            self.line(4, format_args!("{head}"));
        }
        self.line(4, format_args!("<Primitives>"));
        primitives(self);
        self.line(4, format_args!("</Primitives>"));
        self.line(3, format_args!("</{tag}>"));
    }

    fn segment(&mut self, segment: &CopperSegment, z: f64) {
        let ((x0, y0), (x1, y1)) = (segment.start, segment.end);
        let (dx, dy, half) = (x1 - x0, y1 - y0, segment.width_mm * 0.5);
        let length = dx.hypot(dy);
        if length < 1e-4 {
            return self.solid_box(100, (x0 - half, y0 - half, z), (x0 + half, y0 + half, z));
        }
        let (nx, ny) = (-dy / length * half, dx / length * half);
        self.polygon(100, z, &[(x0 + nx, y0 + ny), (x1 + nx, y1 + ny), (x1 - nx, y1 - ny), (x0 - nx, y0 - ny)]);
    }

    fn pad(&mut self, pad: &CopperPad, layer: &StackupLayer) {
        let ((x, y), z) = (pad.pos, layer.z_mid_mm());
        let (half_x, half_y) = (0.5 * pad.size_mm.0, 0.5 * pad.size_mm.1);
        if pad.is_round {
            self.cylinder(110, half_x, pad.pos, (layer.z_bottom_mm, layer.z_top_mm));
        } else {
            self.solid_box(110, (x - half_x, y - half_y, z), (x + half_x, y + half_y, z));
        }
    }

    fn port(&mut self, port: &PortConfig, model: &BoardEmModel) {
        let (signal, reference) = (model.copper_layer_z_mid_mm(port.signal_layer), model.copper_layer_z_mid_mm(port.reference_layer));
        let (mut z0, mut z1) = (signal.min(reference), signal.max(reference));
        if z1 - z0 < 0.05 {
            (z0, z1) = (model.z_min_mm, model.z_max_mm);
        }
        let (x0, x1) = (port.x_mm - 0.5 * port.width_mm, port.x_mm + 0.5 * port.width_mm);
        let (y0, y1) = (port.y_mm - 0.5 * port.length_mm, port.y_mm + 0.5 * port.length_mm);
        let (middle, id) = (0.5 * (z0 + z1), port.id);
        let whole = |xml: &mut Xml| xml.solid_box(200, (x0, y0, z0), (x1, y1, z1));
        self.property("LumpedElement", &format!("Name=\"port_{id}_R\" R=\"{:.4}\" Caps=\"1\" Direction=\"2\"", port.impedance_ohm), "", whole);
        if port.active {
            self.property("Excitation", &format!("Name=\"port_{id}_excite\" Type=\"0\" Excite=\"0,0,-1\""), "", whole);
        }
        self.property("ProbeBox", &format!("Name=\"port_{id}_ut\" Type=\"0\""), "", |xml| {
            xml.solid_box(200, (port.x_mm, port.y_mm, z0), (port.x_mm, port.y_mm, z1));
        });
        self.property("ProbeBox", &format!("Name=\"port_{id}_it\" Type=\"1\""), "", |xml| {
            xml.solid_box(200, (x0, y0, middle), (x1, y1, middle));
        });
    }

    fn copper(&mut self, layer: &StackupLayer, model: &BoardEmModel) {
        let segments: Vec<&CopperSegment> = model.segments.iter().filter(|segment| segment.layer == layer.layer).collect();
        let pads: Vec<&CopperPad> = model.pads.iter().filter(|pad| pad.layer == layer.layer).collect();
        let polygons: Vec<&CopperPoly> = model.polygons.iter().filter(|poly| poly.layer == layer.layer).collect();
        if segments.is_empty() && pads.is_empty() && polygons.is_empty() {
            return;
        }
        let name = format!("Name=\"copper_{}\"", layer.layer.name());
        self.property("Metal", &name, "<FillColor R=\"212\" G=\"145\" B=\"60\" a=\"220\"/>", |xml| {
            segments.into_iter().for_each(|segment| xml.segment(segment, layer.z_mid_mm()));
            pads.into_iter().for_each(|pad| xml.pad(pad, layer));
            polygons.into_iter().for_each(|poly| xml.polygon(80, layer.z_mid_mm(), &poly.vertices_mm));
        });
    }
}

pub fn generate_csxcad_xml(model: &BoardEmModel, solver: &GlobalSettings) -> String {
    let center_hz = 0.5 * (solver.f_start_ghz + solver.f_stop_ghz) * 1e9;
    let half_band_hz = (0.5 * (solver.f_stop_ghz - solver.f_start_ghz) * 1e9).max(0.05e9);
    let excitation = match solver.excitation() {
        ExcitationType::GaussianPulse => 0,
        ExcitationType::Sinusoidal => 1,
        ExcitationType::Dirac => 2,
    };
    let boundary = boundary_name(solver.boundary());
    let mut xml = Xml("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\" ?>\n".to_owned());
    xml.line(0, format_args!("<!-- Generated by KiCad EM Simulator (openEMS) from {} -->", escape_xml(&model.board_name)));
    xml.line(0, format_args!("<openEMS>"));
    let end_criteria = scientific(10f64.powf(solver.end_criteria_db / 10.0));
    let f_max = scientific(solver.f_stop_ghz * 1e9);
    xml.line(1, format_args!("<FDTD NumberOfTimesteps=\"{}\" endCriteria=\"{end_criteria}\" f_max=\"{f_max}\">", solver.max_timesteps));
    xml.line(2, format_args!("<Excitation Type=\"{excitation}\" f0=\"{}\" fc=\"{}\"/>", scientific(center_hz), scientific(half_band_hz)));
    let sides = ["xmin", "xmax", "ymin", "ymax", "zmin", "zmax"].map(|side| format!("{side}=\"{boundary}\"")).join(" ");
    xml.line(2, format_args!("<BoundaryCond {sides}/>"));
    xml.line(1, format_args!("</FDTD>"));
    xml.line(1, format_args!("<ContinuousStructure CoordSystem=\"0\">"));
    xml.line(2, format_args!("<Properties>"));
    for (index, layer) in model.dielectrics().enumerate() {
        let kappa = scientific(2.0 * PI * center_hz * EPS0 * layer.epsilon_r * layer.loss_tangent);
        let name = format!("Name=\"{}\"", escape_xml(&format!("substrate_{}_{}", index + 1, layer.material)));
        let head = format!("<Property Epsilon=\"{:.4}\" Kappa=\"{kappa}\"/>\n        <FillColor R=\"46\" G=\"139\" B=\"87\" a=\"120\"/>", layer.epsilon_r);
        xml.property("Material", &name, &head, |xml| {
            xml.solid_box(10, (model.min_mm.0, model.min_mm.1, layer.z_bottom_mm), (model.max_mm.0, model.max_mm.1, layer.z_top_mm));
        });
    }
    model.copper().for_each(|layer| xml.copper(layer, model));
    if !model.vias.is_empty() {
        xml.property("Metal", "Name=\"vias\"", "<FillColor R=\"230\" G=\"180\" B=\"50\" a=\"255\"/>", |xml| {
            for via in &model.vias {
                let (bottom, top) = (model.copper_layer_z_mid_mm(via.bottom_layer), model.copper_layer_z_mid_mm(via.top_layer));
                xml.cylinder(120, 0.5 * via.diameter_mm, via.pos, (bottom.min(top), bottom.max(top)));
            }
        });
    }
    model.ports.iter().for_each(|port| xml.port(port, model));
    if solver.output_field_dump {
        let z = model.copper_layer_z_mid_mm(F_CU);
        xml.property("DumpBox", "Name=\"Et_slice\" DumpType=\"0\" DumpMode=\"2\"", "", |xml| {
            xml.solid_box(0, (model.min_mm.0, model.min_mm.1, z), (model.max_mm.0, model.max_mm.1, z));
        });
    }
    xml.line(2, format_args!("</Properties>"));
    xml.line(2, format_args!("<RectilinearGrid DeltaUnit=\"0.001\" CoordSystem=\"0\">"));
    for (tag, lines) in [("XLines", &model.mesh.x_lines_mm), ("YLines", &model.mesh.y_lines_mm), ("ZLines", &model.mesh.z_lines_mm)] {
        xml.line(3, format_args!("<{tag}>{}</{tag}>", coord_list(lines)));
    }
    xml.line(2, format_args!("</RectilinearGrid>"));
    xml.line(1, format_args!("</ContinuousStructure>"));
    xml.line(0, format_args!("</openEMS>"));
    xml.0
}

pub fn touchstone(freqs_ghz: &[f64], s_matrix: &[Vec<Complex>], ports: usize, z0_ohm: f64) -> String {
    let mut out = format!("! Exported by KiCad EM Simulator (openEMS)\n! Ports: {ports}\n# GHz S DB R {z0_ohm:.2}\n");
    let pair = |value: Complex| {
        let db = 20.0 * value.abs().max(1e-12).log10();
        format!("  {db:>11.6} {:>11.6}", value.arg() * (180.0 / PI))
    };
    for (freq, matrix) in freqs_ghz.iter().zip(s_matrix) {
        write!(out, "{freq:>10.6}").expect("text grows");
        if let [s11, s12, s21, s22] = matrix[..] {
            out.extend([s11, s21, s12, s22].map(pair));
        } else {
            let rows: Vec<String> = matrix.chunks(ports).map(|row| row.iter().copied().map(pair).collect()).collect();
            out.push_str(&rows.join("\n          "));
        }
        out.push('\n');
    }
    out
}
