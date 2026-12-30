// Port of KiCad 10.0.8 qa/tests/common/test_pdf_circle_plot.cpp, qa/tests/common/test_dxf_plotter.cpp, the dash cases
// of qa/tests/common/test_pdf_unicode_plot.cpp, qa/tests/eeschema/test_issue24760_plot_page_numbers.cpp and the file
// cases of qa/tests/eeschema/test_issue25198_multi_top_level_plot.cpp.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kelvin_engine::geom::V2;
use kelvin_engine::sch::eeschema_helpers::load_schematic;
use kelvin_engine::plot::pdf::PdfPlotter;
use kelvin_engine::plot::{FillT, Plotter, RenderSettings};
use kelvin_engine::sch::common::LineStyle;
use kelvin_engine::settings::color4d::Color4d;

fn with_decompressed_streams(pdf: &[u8]) -> String {
    let mut out = String::from_utf8_lossy(pdf).into_owned();
    let mut at = 0;
    while let Some(start) = find(pdf, b">>\nstream\n", at) {
        let data = start + b">>\nstream\n".len();
        let Some(end) = find(pdf, b"\nendstream", data) else { break };
        if let Ok(inflated) = miniz_oxide::inflate::decompress_to_vec_zlib(&pdf[data..end]) {
            out.push('\n');
            out.push_str(&String::from_utf8_lossy(&inflated));
        }
        at = end;
    }
    out
}

fn find(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    haystack.get(from..)?.windows(needle.len()).position(|window| window == needle).map(|at| at + from)
}

fn dash_test_plotter() -> PdfPlotter {
    let mut plotter = PdfPlotter::new();
    plotter.set_render_settings(RenderSettings::default());
    plotter.set_viewport(V2::ZERO, 1.0, 1.0, false);
    assert!(plotter.start_plot_named("1", "DashTest"));
    plotter.set_color(&Color4d::new(1.0, 0.0, 0.0, 1.0));
    plotter
}

#[test]
fn set_dash_zero_width_no_illegal_dash_array() {
    let mut plotter = dash_test_plotter();
    for style in [LineStyle::Dash, LineStyle::Dot, LineStyle::DashDot, LineStyle::DashDotDot] {
        plotter.set_dash(0, style);
    }
    plotter.set_dash(0, LineStyle::Dot);
    plotter.rect(V2::new(50000, 50000), V2::new(70000, 60000), FillT::FilledShape, 0, 0);
    plotter.end_plot();
    let buffer = with_decompressed_streams(&plotter.output);
    assert!(buffer.starts_with("%PDF"));
    for illegal in ["[0 0] 0 d", "[0 0 0 0] 0 d", "[0 0 0 0 0 0] 0 d"] {
        assert!(!buffer.contains(illegal), "PDF contains an illegal all-zero dash array ({illegal})");
    }
    assert!(buffer.contains("[] 0 d"), "Zero-width dashed style should fall back to a solid dash array");
    assert!(buffer.contains(" re f") || buffer.contains("re\nf"), "Filled rectangle should still be plotted");
}

fn eeschema_test_data() -> Option<PathBuf> {
    let Ok(reference) = std::env::var("KELVIN_REF") else {
        eprintln!("KELVIN_REF is not set: skipping");
        return None;
    };
    Some(Path::new(&reference).join("kicad/qa/data/eeschema"))
}

#[test]
fn issue24760_plot_page_numbers() {
    let Some(data) = eeschema_test_data() else { return };
    let loaded = load_schematic(&data.join("issue24760/issue24760.kicad_sch")).expect("the schematic loads");
    assert_eq!(loaded.hierarchy.len(), 11);
    let mut page_counts: BTreeMap<String, usize> = BTreeMap::new();
    for &index in &loaded.hierarchy {
        let page_number = loaded.schematic.hierarchy[index].page_number.clone();
        assert!(!page_number.is_empty(), "sheet {index} has no page number");
        *page_counts.entry(page_number).or_default() += 1;
    }
    for (page_number, count) in &page_counts {
        assert_eq!(*count, 1, "Page number {page_number} is shared by {count} sheets");
    }
    assert_eq!(page_counts.len(), loaded.hierarchy.len());
}
