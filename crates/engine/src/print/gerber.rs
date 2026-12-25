// Port of KiCad 10.0.8 gerbview/gerbview_printout.cpp, gerbview/dialogs/dialog_print_gerbview.cpp and BOARD_PRINTOUT::DrawPage of common/board_printout.cpp (page selection, scale, view box; the page is written through the PDF plotter).

use super::{fit_scale, PaperSize, PrintoutSettings};
use crate::geom::eda_angle::EdaAngle;
use crate::geom::{V2, V2D};
use crate::gerber::{Bounds, GerberImage, Geo};
use crate::pcb::layer::{Lset, PcbLayerId};
use crate::plot::pdf::PdfPlotter;
use crate::plot::{FillT, PageSettings, Plotter, RenderSettings};
use crate::settings::color4d::Color4d;

pub const LAYER_PER_LIST: usize = 16;
pub const LAYER_LIST_COUNT: usize = 2;
pub const IU_PER_MILS: f64 = 2540.0;
pub const IUS_PER_DECIMIL: f64 = 254.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GerbviewPrintoutSettings {
    pub base: PrintoutSettings,
    pub layer_set: Lset,
    pub mirror: bool,
}

impl Default for GerbviewPrintoutSettings {
    fn default() -> GerbviewPrintoutSettings {
        GerbviewPrintoutSettings { base: PrintoutSettings::default(), layer_set: Lset(u128::MAX), mirror: false }
    }
}

impl GerbviewPrintoutSettings {
    pub fn set_layer_set_from_list(&mut self, checked: &[bool]) -> usize {
        self.layer_set = Lset::EMPTY;
        let mut page_count = 0;
        for (layer, &on) in checked.iter().take(LAYER_PER_LIST * LAYER_LIST_COUNT).enumerate() {
            if on {
                self.layer_set.set(PcbLayerId(layer as i32));
                page_count += 1;
            }
        }
        self.base.page_count = page_count;
        page_count
    }
}

pub struct PrintLayer<'a> {
    pub slot: usize,
    pub file_name: &'a str,
    pub image: &'a GerberImage,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GerbviewPage {
    pub number: usize,
    pub slot: usize,
    pub file_name: String,
    pub paper_iu: (i32, i32),
    pub scale: f64,
    pub center: V2,
    pub mirror: bool,
    pub black_white: bool,
}

pub fn paper_iu(paper: PaperSize) -> (i32, i32) {
    ((IU_PER_MILS * paper.width_inches * 1000.0).round() as i32, (IU_PER_MILS * paper.height_inches * 1000.0).round() as i32)
}

pub fn layout_bounding_box(layers: &[PrintLayer]) -> Option<Bounds> {
    let mut bounds = Bounds::empty();
    for layer in layers {
        bounds.include(&layer.image.scene().bounds());
    }
    (!bounds.is_empty()).then_some(bounds)
}

fn box_size_and_center(bounds: Option<Bounds>) -> (i64, i64, V2) {
    let Some(bounds) = bounds else { return (0, 0, V2::new(0, 0)) };
    let (x, y) = (bounds.min_x.floor() as i64, bounds.min_y.floor() as i64);
    let (width, height) = (bounds.max_x.ceil() as i64 - x, bounds.max_y.ceil() as i64 - y);
    (width, height, V2::new((x + width / 2) as i32, (y + height / 2) as i32))
}

pub fn gerbview_print_plan(layers: &[PrintLayer], settings: &GerbviewPrintoutSettings, paper: PaperSize) -> Vec<GerbviewPage> {
    let mut working = *settings;
    let sequence = settings.layer_set.ui_order();
    let paper_iu = paper_iu(paper);
    let (width, height, center) = box_size_and_center(layout_bounding_box(layers));
    let mut pages = Vec::new();
    for number in 1..=settings.base.page_count {
        let Some(&layer) = sequence.get(number - 1) else { continue };
        let slot = layer.0 as usize;
        let file_name = layers.iter().find(|candidate| candidate.slot == slot).map(|candidate| candidate.file_name.to_owned()).unwrap_or_default();
        if working.base.scale <= 0.0 {
            working.base.scale = fit_scale((f64::from(paper_iu.0), f64::from(paper_iu.1)), (width, height)).unwrap_or(1.0);
        }
        pages.push(GerbviewPage { number, slot, file_name, paper_iu, scale: working.base.scale, center, mirror: settings.mirror, black_white: settings.base.black_white });
    }
    pages
}

fn point(at: [f64; 2]) -> V2 {
    V2D::new(at[0].round(), at[1].round()).to_v2()
}

fn draw_geo(plotter: &mut PdfPlotter, geo: &Geo, ink: &Color4d, paper: &Color4d) {
    match geo {
        Geo::Disc { c, r } => {
            plotter.set_color(ink);
            plotter.circle(point(*c), (r * 2.0).round() as i32, FillT::FilledShape, 0);
        }
        Geo::Capsule { a, b, r } => {
            plotter.set_color(ink);
            if a == b {
                plotter.circle(point(*a), (r * 2.0).round() as i32, FillT::FilledShape, 0);
            } else {
                plotter.thick_segment(point(*a), point(*b), (r * 2.0).round() as i32, None);
            }
        }
        Geo::Polygon(points) => {
            plotter.set_color(ink);
            let corners: Vec<V2> = points.iter().map(|corner| point(*corner)).collect();
            plotter.plot_poly(&corners, FillT::FilledShape, 0, None);
        }
        Geo::Arc { c, r, half_width, start, sweep } => {
            plotter.set_color(ink);
            plotter.thick_arc(V2D { x: c[0], y: c[1] }, EdaAngle::degrees(-start), EdaAngle::degrees(-sweep), *r, (half_width * 2.0).round() as i32, None);
        }
        Geo::Annulus { c, inner, outer } => {
            plotter.set_color(ink);
            plotter.thick_circle(point(*c), (inner + outer).round() as i32, (outer - inner).round() as i32, None);
        }
        Geo::Holed(shape, hole) => {
            draw_geo(plotter, shape, ink, paper);
            draw_geo(plotter, hole, paper, paper);
        }
        Geo::Compound(parts) => {
            for (exposure, part) in parts {
                draw_geo(plotter, part, if *exposure { ink } else { paper }, paper);
            }
        }
    }
}

pub fn plot_pdf(layers: &[PrintLayer], pages: &[GerbviewPage], colors: &[Color4d], title: &str) -> Vec<u8> {
    let mut plotter = PdfPlotter::new();
    plotter.set_render_settings(RenderSettings::default());
    plotter.base.creator = "Gerbview-PDF".to_owned();
    plotter.base.title = title.to_owned();
    let black = Color4d::new(0.0, 0.0, 0.0, 1.0);
    let paper = Color4d::new(1.0, 1.0, 1.0, 1.0);
    for (index, page) in pages.iter().enumerate() {
        let Some(layer) = layers.iter().find(|candidate| candidate.slot == page.slot) else { continue };
        plotter.set_color_mode(!page.black_white);
        plotter.set_page_settings(PageSettings { size_mils: V2D { x: f64::from(page.paper_iu.0) / IU_PER_MILS, y: f64::from(page.paper_iu.1) / IU_PER_MILS }, type_name: "A4".to_owned(), portrait: page.paper_iu.0 < page.paper_iu.1 });
        let offset = V2D::new((f64::from(page.center.x) - f64::from(page.paper_iu.0) / (2.0 * page.scale)).round(), (f64::from(page.center.y) - f64::from(page.paper_iu.1) / (2.0 * page.scale)).round()).to_v2();
        plotter.set_viewport(offset, IUS_PER_DECIMIL, page.scale, page.mirror);
        let name = std::path::Path::new(&page.file_name).file_name().map_or_else(|| page.file_name.clone(), |name| name.to_string_lossy().into_owned());
        if index == 0 {
            plotter.start_plot_named(&page.number.to_string(), &name);
        } else {
            plotter.close_page();
            plotter.start_page(&page.number.to_string(), &name, "", "");
        }
        let ink = if page.black_white { &black } else { colors.get(page.slot).unwrap_or(&black) };
        for item in &layer.image.items {
            if let Some(geo) = layer.image.prepare(item) {
                draw_geo(&mut plotter, &geo, if layer.image.is_clear(item) { &paper } else { ink }, &paper);
            }
        }
    }
    plotter.end_plot();
    std::mem::take(&mut plotter.output)
}
