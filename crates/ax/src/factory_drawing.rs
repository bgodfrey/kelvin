use std::collections::BTreeMap;
use std::path::Path;

use kelvin_engine::core::Engine;
use kelvin_engine::font::{HAlign, Metrics, TextAttributes, VAlign};
use kelvin_engine::geom::{V2, V2D, box2::Box2I};
use kelvin_engine::pcb::board_stackup::board_stackup;
use kelvin_engine::pcb::connectivity::build_connectivity;
use kelvin_engine::pcb::export::{
    BoardFile,
    gendrill_writer_base::{DrillSpan, GendrillWriterBase},
};
use kelvin_engine::pcb::footprint_bbox::BoardVisibility;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::item_polygons::geom_angle;
use kelvin_engine::pcb::layer::{B_CU, EDGE_CUTS, F_CU};
use kelvin_engine::pcb::plot::brditems::{AnyPlotter, BoardPlotter};
use kelvin_engine::pcb::plot::layers::{PlotBoard, PlotConnectivity, plot_board_layers};
use kelvin_engine::pcb::plot::params::{FULL_DRILL_SHAPE, NO_DRILL_SHAPE, PlotParams};
use kelvin_engine::pcb::setup::{StackupItemType, is_prm_specified};
use kelvin_engine::pcb::units::{IU_PER_MILS, IU_PER_MM, format_internal_units as mm, mm_to_iu};
use kelvin_engine::plot::{PageSettings, PlotFormat, Plotter, pdf::PdfPlotter, render_settings::RenderSettings};
use kelvin_engine::project::drawing_sheet::DrawingSheet;
use kelvin_engine::settings::color4d::Color4d;

use crate::cli::Outcome;

pub(crate) fn run(args: &[String]) -> Outcome {
    let usage = "kelvin pcb export factory-drawing BOARD -o DRAWING.pdf";
    if args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        return Outcome::said(format!("{usage}\n"));
    }
    let (board, output) = match args {
        [flag, output, board] if matches!(flag.as_str(), "-o" | "--output") => (board, output),
        [board, flag, output] if matches!(flag.as_str(), "-o" | "--output") => (board, output),
        _ => return Outcome::failed(1, usage),
    };
    let engine = match Engine::open(Path::new(board)) {
        Ok(engine) => engine,
        Err(e) => return Outcome::failed(3, e),
    };
    match write(&engine, Path::new(output)) {
        Ok(()) => Outcome::said(format!("{output}\n")),
        Err(e) => Outcome::failed(1, e),
    }
}

fn point(x: f64, y: f64) -> V2 {
    V2::new(mm_to_iu(x), mm_to_iu(y))
}

fn label(p: &mut dyn Plotter, x: f64, y: f64, size: f64, text: &str) {
    let attrs = TextAttributes {
        stroke_width: mm_to_iu(size * 0.15),
        size: point(size, size),
        halign: HAlign::Left,
        valign: VAlign::Center,
        multiline: false,
        ..TextAttributes::default()
    };
    p.plot_text(point(x, y), &Color4d::UNSPECIFIED, text, &attrs, None, &Metrics::DEFAULT, None);
}

fn fitted(p: &mut dyn Plotter, x: f64, y: f64, width: f64, size: f64, text: &str) {
    let font = kelvin_engine::font::get_font("", false, false, &[]);
    let bounds = font.string_boundary_limits(text, point(size, size), mm_to_iu(size * 0.15), false, false, &Metrics::DEFAULT);
    label(p, x, y, size.min(size * width * IU_PER_MM / f64::from(bounds.x.max(1))), text);
}

fn line(p: &mut dyn Plotter, x: f64, y: f64, x2: f64, y2: f64) {
    p.set_current_line_width(mm_to_iu(0.2), None);
    p.move_to(point(x, y));
    p.finish_to(point(x2, y2));
}

pub fn write(engine: &Engine, path: &Path) -> Result<(), String> {
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
        return Err("Choose a .pdf output file".into());
    }
    let (source, shared) = engine.design().board.as_ref().ok_or("Open a PCB to export a factory drawing")?;
    let mut board = (**shared).clone();

    let mut bounds = Box2I::default();
    for item in board.drawings.iter().chain(board.footprints.iter().flat_map(|fp| &fp.drawings)) {
        if let Drawing::Shape(shape) = item
            && shape.layer == EDGE_CUTS
        {
            let mut edge = shape.base.clone();
            edge.stroke.width = 0;
            bounds.merge(&edge.bounding_box(board.design.max_error));
        }
    }
    let w = bounds.width() as f64 / IU_PER_MM;
    let h = bounds.height() as f64 / IU_PER_MM;
    if w <= 0.0 || h <= 0.0 {
        return Err("The board needs a measurable Edge.Cuts outline".into());
    }
    let scale = (162.0 / w).min(119.0 / h);
    if 310. / scale + w / 2. > f64::from(i32::MAX) / IU_PER_MM {
        return Err("Board exceeds the PDF viewport range".into());
    }
    let connectivity = build_connectivity(&mut board);
    let ctx = PlotBoard {
        board: &board,
        board_path: source,
        project: None,
        drawing_sheet: &DrawingSheet::empty_sheet(),
        visibility: &BoardVisibility::default(),
        connectivity: PlotConnectivity::Built(&connectivity),
        variant: "",
        fab_line_width: mm_to_iu(0.1),
        hidden_items: &[],
        kicad_version: None,
    };
    let file = BoardFile::new(source);
    let name = file.name();
    let mut drill = GendrillWriterBase::new(&board, file);
    drill.merge_pth_npth = false;
    let mut rows = BTreeMap::new();
    let mut holes = Vec::new();
    let mut spans = drill.get_unique_layer_pairs();
    spans.push(DrillSpan::new(F_CU, B_CU, false, true));
    for span in spans {
        drill.build_holes_list(&span, span.is_non_plated_file);
        let pair = drill.layer_pair_name(span.pair());
        for mut hole in drill.hole_list_buffer.drain(..) {
            if hole.hole_shape == 0 {
                hole.hole_size = V2::new(hole.hole_diameter, hole.hole_diameter);
            }
            let kind = if hole.is_backdrill {
                "Backdrill"
            } else if hole.hole_not_plated {
                "NPTH"
            } else {
                "PTH"
            };
            let size = hole.hole_size;
            let slot = hole.hole_shape != 0;
            *rows.entry((kind, pair.clone(), slot, size.x.min(size.y), size.x.max(size.y))).or_insert(0usize) += 1;
            holes.push(hole);
        }
    }
    let stack = board_stackup(&board);
    let layers: Vec<_> = stack
        .items
        .iter()
        .filter(|l| l.is_thickness_editable())
        .collect();
    let count = rows.len().max(layers.len());
    let extra = count.saturating_sub(16) as f64 * 4.1;
    if 297. + extra > f64::from(i32::MAX) / IU_PER_MM {
        return Err("Drill schedule exceeds the PDF page height limit".into());
    }
    let mut out = BoardPlotter::new(AnyPlotter::Pdf(PdfPlotter::new()));
    let p = out.p();
    p.set_page_settings(PageSettings {
        size_mils: V2D::new(420.0 / 0.0254, (297.0 + extra) / 0.0254),
        type_name: if extra == 0. { "A3" } else { "User" }.into(),
        portrait: false,
    });
    p.set_viewport(V2::ZERO, IU_PER_MILS / 10.0, 1.0, false);
    p.set_creator("Kelvin");
    p.set_render_settings(RenderSettings {
        default_pen_width: mm_to_iu(0.15),
        ..Default::default()
    });
    p.set_color_mode(false);
    if !p.open_file(&path.to_string_lossy()) || !p.start_plot("1") {
        return Err("Could not start PDF".into());
    }
    let mut opts = PlotParams::default();
    opts.set_format(PlotFormat::Pdf);
    for (x, layers) in [(111.0, &[EDGE_CUTS][..]), (310.0, &[F_CU, EDGE_CUTS][..])] {
        let centre = bounds.centre();
        let offset = V2::new(
            centre.x.checked_sub(mm_to_iu(x / scale)).ok_or("Board is outside the PDF coordinate range")?,
            centre
                .y
                .checked_sub(mm_to_iu(105.0 / scale))
                .ok_or("Board is outside the PDF coordinate range")?,
        );
        out.p().set_viewport(offset, IU_PER_MILS / 10.0, scale, false);
        opts.drill_marks = if layers.len() == 1 { NO_DRILL_SHAPE } else { FULL_DRILL_SHAPE };
        plot_board_layers(&mut out, &ctx, layers, &opts);
        if layers.len() == 1 {
            for hole in &holes {
                out.p().thick_oval(
                    hole.hole_pos,
                    hole.hole_size,
                    geom_angle(hole.hole_orient),
                    mm_to_iu(0.13 / scale).min(hole.hole_diameter / 3),
                    None,
                );
            }
        }
    }
    let p = out.p();
    p.set_viewport(V2::ZERO, IU_PER_MILS / 10.0, 1.0, false);
    p.set_color(&Color4d::BLACK);
    label(p, 14., 15., 4.6, "Factory drawing");
    fitted(p, 100., 15., 235., 3.4, &name);
    label(p, 350., 15., 2.6, "mm    /    Sheet 1 of 1");
    line(p, 14., 24., 406., 24.);
    label(p, 14., 33., 2.8, "01    Profile and drills");
    label(p, 220., 33., 2.8, "02    Front copper");
    let (left, right, top, bottom) = (111. - w * scale / 2., 111. + w * scale / 2., 105. - h * scale / 2., 105. + h * scale / 2.);
    line(p, left, 172., right, 172.);
    for x in [left, right] {
        line(p, x, bottom + 2., x, 174.);
    }
    line(p, 24., top, 24., bottom);
    for y in [top, bottom] {
        line(p, 22., y, left - 2., y);
    }
    label(p, 103., 178., 2.6, &format!("{w:.3}"));
    fitted(p, 6., 105., 16., 2.4, &format!("{h:.3}"));
    line(p, 14., 186., 406., 186.);
    label(
        p,
        14.,
        195.,
        2.8,
        &format!("03    Drill schedule    /    {} hits", rows.values().sum::<usize>()),
    );
    label(
        p,
        220.,
        195.,
        2.8,
        if board.design.has_stackup {
            "04    Layer stack"
        } else {
            "04    Layer stack    /    Kelvin defaults"
        },
    );
    let step = ((65.0 + extra) / count.max(1) as f64).min(7.);
    for (x, title) in [
        (14., "Plating"),
        (51., "Span"),
        (95., "Shape"),
        (126., "Size"),
        (186., "Qty"),
        (220., "Layer"),
        (264., "Type"),
        (305., "Material"),
        (380., "Thickness"),
    ] {
        label(p, x, 204., 2.1, title);
    }
    line(p, 14., 208., 200., 208.);
    line(p, 220., 208., 406., 208.);
    for (i, ((kind, pair, slot, a, b), qty)) in rows.into_iter().enumerate() {
        let y = 212. + i as f64 * step;
        label(p, 14., y, 2.1, kind);
        label(p, 51., y, 2.1, &pair);
        label(p, 95., y, 2.1, if slot { "Slot" } else { "Round" });
        label(p, 126., y, 2.1, &if slot { format!("{} x {}", mm(a), mm(b)) } else { mm(a) });
        label(p, 186., y, 2.1, &qty.to_string());
    }
    for (i, l) in layers.iter().enumerate() {
        let y = 212. + i as f64 * step;
        let name = if l.item_type == StackupItemType::Dielectric {
            format!("Dielectric {}", l.dielectric_layer_id)
        } else {
            l.layer.name()
        };
        let material = l
            .sublayers
            .iter()
            .map(|s| s.material.as_str())
            .filter(|m| is_prm_specified(m))
            .collect::<Vec<_>>()
            .join(" + ");
        label(p, 220., y, 2.1, &name);
        fitted(p, 264., y, 38., 2.1, &l.type_name);
        fitted(p, 305., y, 72., 2.1, &material);
        label(p, 380., y, 2.1, &mm(l.sublayers.iter().map(|s| s.thickness).sum()));
    }
    line(p, 14., 277. + extra, 406., 277. + extra);
    label(
        p,
        14.,
        285. + extra,
        2.3,
        "Both views from front. Dimensions follow Edge.Cuts centrelines. Do not scale.",
    );
    label(
        p,
        220.,
        285. + extra,
        2.3,
        &format!(
            "Board thickness   {} mm      /      Use drill files for tool paths.",
            mm(board.design.board_thickness)
        ),
    );
    if !p.end_plot() {
        return Err("Could not finish PDF".into());
    }
    out.write_output(path).map_err(|e| e.to_string())
}
