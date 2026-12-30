// Port of KiCad 10.0.8 pcbnew/footprint_viewer_frame.cpp (ReCreateLibraryList, ReCreateFootprintList, ClickOnLibList,
// ClickOnFootprintList, SelectAndViewFootprint, AddFootprintToPCB, OnCharHook) in Kelvin's look.

use crate::library_list::{self, LibraryEntry};
use crate::shell::feedback::Kind;
use crate::shell::model::{length, length_text};

pub mod scenes;
pub mod view;

use kelvin_engine::font::attributes::{HAlign, Metrics, TextAttributes, VAlign};
use kelvin_engine::font::geometry::Angle;
use kelvin_engine::font::get_font;
use kelvin_engine::geom::V2;
use kelvin_engine::library::LibraryKind;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::item_bbox::footprint_bbox;
use kelvin_engine::pcb::layer::F_FAB;
use kelvin_render::library::{Preview, footprint_preview};
use kelvin_render::{LayerId, LayerStyle, Scene, Shape, fit_margin_px};
use rune::TextEdit;
use rune_kit::Kit;

pub use view::view;

use crate::shell::tools;
use crate::shell::{PREVIEW, State, View};
use crate::theme::kit;

pub const TITLE: &str = "Footprint Viewer";
pub const PREVIEW_SIZE: (u32, u32) = (620, 330);

pub struct FootprintEntry {
    pub name: String,
    pub pads: usize,
    pub description: String,
    pub keywords: String,
}

pub struct Viewer {
    pub library_filter: TextEdit,
    pub footprint_filter: TextEdit,
    pub libraries: Vec<LibraryEntry>,
    pub footprints: Vec<FootprintEntry>,
    pub library: String,
    pub footprint: String,
    pub tab3d: bool,
    pub drawn: bool,
    pub reveal: bool,
    pub fit_ppn: f64,
    pub kit: Kit,
}

impl Viewer {
    pub fn library_index(&self) -> Option<usize> {
        self.libraries.iter().position(|entry| entry.name == self.library)
    }

    pub fn footprint_index(&self) -> Option<usize> {
        self.footprints.iter().position(|entry| entry.name == self.footprint)
    }

    pub fn lib_id(&self) -> Option<String> {
        (!self.library.is_empty() && !self.footprint.is_empty()).then(|| format!("{}:{}", self.library, self.footprint))
    }

    pub fn current(&self) -> Option<&FootprintEntry> {
        self.footprint_index().map(|index| &self.footprints[index])
    }
}

fn tool(s: &mut State) -> &mut Viewer {
    s.footprint_viewer.as_mut().expect("the footprint viewer is open")
}

fn dim_text(scene: &mut Scene, layer: LayerId, text: &str, centre: V2, height: i32) {
    let attrs = TextAttributes {
        font_name: String::new(),
        halign: HAlign::Center,
        valign: VAlign::Center,
        angle: Angle::from_degrees(0.0),
        line_spacing: 1.0,
        stroke_width: height / 12,
        italic: false,
        bold: false,
        underlined: false,
        mirrored: false,
        multiline: false,
        size: V2::new(height, height),
        keep_upright: false,
    };
    let glyphs = get_font("", false, false, &[]).draw(text, centre, V2::ZERO, &attrs, &Metrics::DEFAULT);
    for glyph in glyphs {
        if let kelvin_engine::font::Glyph::Stroke(stroke) = glyph {
            for part in &stroke.strokes {
                let points: Vec<V2> = part.iter().map(|p| V2::new(p.x.round() as i32, p.y.round() as i32)).collect();
                if points.len() >= 2 {
                    scene.insert(layer, &Shape::Polyline { points, width: height / 12 });
                }
            }
        }
    }
}

impl State {
    pub fn open_footprint_viewer(&mut self) {
        if self.engine.is_none() {
            return;
        }
        let kit = kit(&self.theme.c);
        self.footprint_viewer = Some(Box::new(Viewer {
            library_filter: TextEdit::new(""),
            footprint_filter: TextEdit::new(""),
            libraries: Vec::new(),
            footprints: Vec::new(),
            library: String::new(),
            footprint: String::new(),
            tab3d: false,
            drawn: false,
            reveal: true,
            fit_ppn: 0.0,
            kit,
        }));
        self.fpv_recreate_libraries();
    }

    pub fn reveal_footprint_viewer(&mut self, tx: &mut rune::Tx) {
        let Some(viewer) = self.footprint_viewer.as_mut() else { return };
        if !std::mem::take(&mut viewer.reveal) {
            return;
        }
        tx.scroll_into_view(view::library_row_key(&viewer.library));
        if let Some(at) = viewer.footprint_index() {
            tx.scroll_into_view(view::footprint_row_key(at, &viewer.footprint));
        }
    }

    pub fn fpv_close(&mut self) {
        self.footprint_viewer = None;
    }

    pub fn fpv_recreate_libraries(&mut self) {
        let session_pinned = self.ui.common.session_pinned_fp_libs.clone();
        let Some(engine) = self.engine.as_ref() else { return };
        let mut pinned = engine.project.as_ref().map(|project| project.file.pinned_footprint_libs()).unwrap_or_default();
        pinned.extend(session_pinned);
        let nicknames = library_list::nicknames(engine, LibraryKind::Footprint);
        let libraries = library_list::matching(&nicknames, &pinned, &tool(self).library_filter.text);
        let viewer = tool(self);
        viewer.libraries = libraries;
        if viewer.library_index().is_some() {
            return;
        }
        match viewer.libraries.first().map(|entry| entry.name.clone()) {
            Some(first) => self.fpv_click_library(&first),
            None => {
                viewer.library.clear();
                viewer.footprint.clear();
                viewer.footprints.clear();
                self.fpv_preview();
            }
        }
    }

    pub fn fpv_click_library(&mut self, name: &str) {
        let viewer = tool(self);
        if viewer.library == name {
            return;
        }
        viewer.library = name.to_owned();
        viewer.footprint.clear();
        viewer.reveal = true;
        self.fpv_recreate_footprints();
    }

    pub fn fpv_recreate_footprints(&mut self) {
        let Some(engine) = self.engine.as_ref() else { return };
        let viewer = self.footprint_viewer.as_ref().expect("the footprint viewer is open");
        let library = viewer.library.clone();
        let filter = viewer.footprint_filter.text.clone();
        let loaded = (!library.is_empty()).then(|| engine.libraries().footprint_library(&library).ok()).flatten();
        let mut listed = Vec::new();
        if let Some(loaded) = loaded {
            let matchers = library_list::matchers(&filter);
            for (info, search_terms) in loaded.infos.iter().zip(&loaded.terms) {
                if library_list::found(&matchers, search_terms, info.pad_count) {
                    listed.push(FootprintEntry { name: info.name.clone(), pads: info.pad_count, description: info.description.clone(), keywords: info.keywords.clone() });
                }
            }
        }
        let viewer = tool(self);
        viewer.footprints = listed;
        if viewer.library.is_empty() {
            viewer.footprint.clear();
        }
        if viewer.footprint_index().is_some() {
            return;
        }
        match viewer.footprints.first().map(|entry| entry.name.clone()) {
            Some(first) => self.fpv_click_footprint(&first),
            None => {
                viewer.footprint.clear();
                self.fpv_preview();
            }
        }
    }

    pub fn fpv_click_footprint(&mut self, name: &str) {
        let viewer = tool(self);
        if viewer.footprints.is_empty() || viewer.footprint.eq_ignore_ascii_case(name) && !viewer.footprint.is_empty() {
            return;
        }
        viewer.footprint = name.to_owned();
        viewer.reveal = true;
        self.fpv_preview();
    }

    pub fn fpv_step_library(&mut self, down: bool) {
        let viewer = tool(self);
        let Some(at) = viewer.library_index() else { return };
        let next = if down { at + 1 } else { at.wrapping_sub(1) };
        if let Some(name) = viewer.libraries.get(next).map(|entry| entry.name.clone()) {
            self.fpv_click_library(&name);
        }
    }

    pub fn fpv_step_footprint(&mut self, down: bool) {
        let viewer = tool(self);
        let Some(at) = viewer.footprint_index() else { return };
        let next = if down { at + 1 } else { at.wrapping_sub(1) };
        if let Some(name) = viewer.footprints.get(next).map(|entry| entry.name.clone()) {
            self.fpv_click_footprint(&name);
        }
    }

    pub fn fpv_show_3d(&mut self, on: bool) {
        tool(self).tab3d = on;
        self.fpv_preview();
    }

    fn fpv_preview(&mut self) {
        let viewer = self.footprint_viewer.as_ref().expect("the footprint viewer is open");
        let (lib_id, tab3d) = (viewer.lib_id(), viewer.tab3d);
        let palette = self.ui.layer_colors.board(self.theme.c.appearance);
        if let Some(lib_id) = lib_id.as_ref().filter(|_| tab3d) {
            self.start_footprint_3d(lib_id);
        }
        let footprint = lib_id.as_ref().zip(self.engine.as_ref()).and_then(|(lib_id, engine)| engine.libraries().footprint(lib_id).ok());
        let mut shown = footprint.as_ref().and_then(|footprint| footprint_preview(footprint, palette, PREVIEW_SIZE));
        if let (Some(shown), Some(footprint)) = (shown.as_mut(), footprint.as_ref()) {
            self.fpv_overlay_dimensions(shown, footprint);
        }
        let drawn = shown.is_some();
        let fit_ppn = shown.as_ref().map_or(0.0, |shown| shown.camera.pixels_per_nm);
        if let Some(shown) = shown {
            let canvas = &mut self.canvases[PREVIEW];
            canvas.scene = shown.scene;
            canvas.jump_to((shown.camera.center, shown.camera.pixels_per_nm));
        }
        let viewer = tool(self);
        viewer.drawn = drawn;
        viewer.fit_ppn = fit_ppn;
    }

    fn fpv_overlay_dimensions(&self, shown: &mut Preview, footprint: &Footprint) {
        let board = Board::default();
        let Some(outer) = footprint_bbox(&board, footprint, true) else { return };
        let body = footprint
            .drawings
            .iter()
            .filter_map(|drawing| match drawing {
                Drawing::Shape(shape) if shape.layer == F_FAB => Some(shape.base.bounding_box(board.design.max_error)),
                _ => None,
            })
            .reduce(|mut all, one| {
                all.merge(&one);
                all
            })
            .filter(|body| body.width() > 0 && body.height() > 0);
        let mut numbered: Vec<(u32, V2)> = footprint.pads.iter().filter_map(|pad| pad.number.parse::<u32>().ok().map(|n| (n, pad.pos))).collect();
        numbered.sort_by_key(|&(n, _)| n);
        let pitch = numbered
            .windows(2)
            .filter(|pair| pair[1].0 == pair[0].0 + 1 && pair[1].1 != pair[0].1)
            .map(|pair| (pair[0].1, pair[1].1, f64::from(pair[1].1.x - pair[0].1.x).hypot(f64::from(pair[1].1.y - pair[0].1.y))))
            .min_by(|a, b| a.2.total_cmp(&b.2));
        let upright = pitch.is_some_and(|(a, b, _)| a.x == b.x);
        let margin = fit_margin_px([f64::from(PREVIEW_SIZE.0), f64::from(PREVIEW_SIZE.1)]);
        let room = |size: u32, band: f64| (f64::from(size) - 2.0 * (margin + band)).max(1.0);
        let across = room(PREVIEW_SIZE.0, if upright { 72.0 } else { 0.0 }) / outer.width().max(1) as f64;
        let down = room(PREVIEW_SIZE.1, 32.0) / outer.height().max(1) as f64;
        shown.camera.pixels_per_nm = shown.camera.pixels_per_nm.min(across).min(down);

        let px = |points: f64| (points / shown.camera.pixels_per_nm).round() as i32;
        let (pen, gap, tick, text_h) = (px(1.0), px(8.0), px(4.0), px(11.0));
        let ink = self.theme.c.ink;
        let layer = shown.scene.add_layer(LayerStyle { color: [ink.r, ink.g, ink.b], opacity: 1.0, visible: true });
        let seg = |scene: &mut Scene, a: V2, b: V2| {
            scene.insert(layer, &Shape::Segment { a, b, width: pen });
        };
        let units = self.doc.cursor.units;
        let mut below = Vec::new();
        if let Some(body) = body {
            let y = outer.bottom() + gap;
            seg(&mut shown.scene, V2::new(body.left(), y), V2::new(body.right(), y));
            seg(&mut shown.scene, V2::new(body.left(), y - tick), V2::new(body.left(), y + tick));
            seg(&mut shown.scene, V2::new(body.right(), y - tick), V2::new(body.right(), y + tick));
            below.push(format!("{} × {}", length(i64::from(body.width()), units).0, length_text(i64::from(body.height()), units)));
        }
        match pitch {
            Some((a, b, dist)) if a.y == b.y => {
                let y = outer.top() - gap;
                seg(&mut shown.scene, V2::new(a.x, y), V2::new(b.x, y));
                seg(&mut shown.scene, V2::new(a.x, y - tick), V2::new(a.x, y + tick));
                seg(&mut shown.scene, V2::new(b.x, y - tick), V2::new(b.x, y + tick));
                dim_text(&mut shown.scene, layer, &length_text(dist.round() as i64, units), V2::new((a.x + b.x) / 2, y - text_h), text_h);
            }
            Some((a, b, dist)) if a.x == b.x => {
                let x = outer.left() - gap;
                seg(&mut shown.scene, V2::new(x, a.y), V2::new(x, b.y));
                seg(&mut shown.scene, V2::new(x - tick, a.y), V2::new(x + tick, a.y));
                seg(&mut shown.scene, V2::new(x - tick, b.y), V2::new(x + tick, b.y));
                dim_text(&mut shown.scene, layer, &length_text(dist.round() as i64, units), V2::new(x - px(32.0), (a.y + b.y) / 2), text_h);
            }
            Some((_, _, dist)) => below.push(format!("pitch {}", length_text(dist.round() as i64, units))),
            None => {}
        }
        if !below.is_empty() {
            dim_text(&mut shown.scene, layer, &below.join("  "), V2::new(outer.centre().x, outer.bottom() + gap + text_h), text_h);
        }
    }

    pub fn fpv_set_preview_zoom(&mut self, hundred: bool) {
        let fit = tool(self).fit_ppn;
        if fit <= 0.0 {
            return;
        }
        let target = if hundred { (72.0 / 25.4) * 1e-6 } else { fit };
        let canvas = &mut self.canvases[PREVIEW];
        let center = canvas.center;
        canvas.jump_to((center, target));
    }

    pub fn fpv_add_to_board(&mut self) {
        let Some(lib_id) = self.footprint_viewer.as_ref().and_then(|viewer| viewer.lib_id()) else { return };
        if self.engine.as_ref().is_none_or(|engine| engine.design().board.is_none()) {
            self.say(Kind::Refusal { near: None }, TITLE, "No board currently open.");
            return;
        }
        self.footprint_viewer = None;
        self.set_view(View::Board);
        tools::footprint_chosen(self, lib_id, None, false);
    }
}

