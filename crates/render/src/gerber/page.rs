// Port of KiCad 10.0.8 common/drawing_sheet/ds_proxy_view_item.cpp (ViewDraw) and common/drawing_sheet/ds_painter.cpp (DrawBorder), as gerbview/gerbview_frame.cpp (SetPageSettings) sets them up: the drawing sheet of the Gerber view and the page limits.

use std::collections::HashMap;

use kelvin_engine::drawing_sheet::{Clock, PageInfo, ProjectVars, SheetContext, TitleBlock, build_draw_items};
use kelvin_engine::geom::V2;
use kelvin_engine::project::drawing_sheet::DrawingSheet;
use kelvin_engine::settings::color4d::Color4d;

use crate::scene::{Handle, LayerId, LayerStyle, Scene, Shape};
use crate::sch::{DsLayers, DsLook, insert_drawing_sheet_items_mirrored};

const DRAWING_SHEET_LINE_WIDTH: i32 = 100_000;
const MM_PER_MIL: f64 = 0.0254;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SheetVars {
    pub title_block: TitleBlock,
    pub project: ProjectVars,
    pub properties: HashMap<String, String>,
    pub file_name: String,
    pub variant_name: String,
    pub variant_description: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageLook {
    pub sheet: Option<std::sync::Arc<DrawingSheet>>,
    pub info: PageInfo,
    pub vars: SheetVars,
    pub iu_per_mm: f64,
    pub limits: bool,
    pub mirrored: bool,
    pub line: [f64; 4],
    pub limits_color: [f64; 4],
}

#[derive(Clone, Default)]
pub struct Page {
    shown: Option<PageLook>,
    layers: DsLayers,
    limits_layer: Option<LayerId>,
    handles: Vec<Handle>,
}

fn color(rgba: [f64; 4]) -> Color4d {
    Color4d::new(rgba[0], rgba[1], rgba[2], rgba[3])
}

fn iu(mils: f64, iu_per_mm: f64) -> i32 {
    (mils * iu_per_mm * MM_PER_MIL).round() as i32
}

impl Page {
    pub fn layers(&self) -> Vec<LayerId> {
        let mut layers = self.layers.ids();
        layers.extend(self.limits_layer);
        layers
    }

    pub fn update(&mut self, scene: &mut Scene, look: Option<PageLook>) {
        if self.shown == look {
            return;
        }
        for handle in self.handles.drain(..) {
            scene.remove(handle);
        }
        if let Some(look) = &look {
            self.draw(scene, look);
        }
        self.shown = look;
    }

    fn draw(&mut self, scene: &mut Scene, look: &PageLook) {
        let width = iu(look.info.width_mils, look.iu_per_mm);
        let height = iu(look.info.height_mils, look.iu_per_mm);
        let mut context = SheetContext::new(look.iu_per_mm);
        context.default_pen_width = DRAWING_SHEET_LINE_WIDTH;
        context.kicad_version = Some("10.0.8".to_string());
        context.clock = Clock::now();
        let fallback;
        let sheet = match &look.sheet {
            Some(sheet) => sheet.as_ref(),
            None => {
                fallback = DrawingSheet::default_sheet();
                &fallback
            }
        };
        context.file_name = look.vars.file_name.clone();
        context.variant_name = look.vars.variant_name.clone();
        context.variant_description = look.vars.variant_description.clone();
        context.project = look.vars.project.clone();
        context.properties = look.vars.properties.clone();
        let items = build_draw_items(&sheet, &look.info, &look.vars.title_block, &context);
        let ds_look = DsLook { background: Color4d::BLACK, line: color(look.line), page_limits: color(look.limits_color), default_font: "KiCad Font".to_owned() };
        let handles = insert_drawing_sheet_items_mirrored(scene, &mut self.layers, &items, sheet, &ds_look, look.mirrored.then_some(width));
        self.handles.extend(handles.into_iter().map(|h| h.handle));
        if !look.limits {
            return;
        }
        let [r, g, b, a] = look.limits_color;
        let style = LayerStyle { color: [r as f32, g as f32, b as f32], opacity: a as f32, visible: true };
        let layer = match self.limits_layer {
            Some(layer) => {
                scene.set_layer_style(layer, style);
                layer
            }
            None => *self.limits_layer.insert(scene.add_layer(style)),
        };
        let corners = [V2::new(0, 0), V2::new(width, 0), V2::new(width, height), V2::new(0, height)];
        for (i, &a) in corners.iter().enumerate() {
            let b = corners[(i + 1) % corners.len()];
            self.handles.push(scene.insert(layer, &Shape::Hairline { a, b }));
        }
    }
}

#[cfg(test)]
mod tests {
    use kelvin_engine::drawing_sheet::PageSizeType;
    use kelvin_engine::gerber::IU_PER_MM;

    use super::*;

    fn look(limits: bool, mirrored: bool) -> PageLook {
        PageLook { sheet: None, info: PageInfo::standard(PageSizeType::A4, false), vars: SheetVars::default(), iu_per_mm: IU_PER_MM, limits, mirrored, line: [1.0; 4], limits_color: [0.5, 0.5, 0.5, 1.0] }
    }

    fn extent(page: &Page, scene: &Scene) -> (V2, V2) {
        page.handles.iter().filter_map(|&h| scene.bounds(h)).reduce(|(a, b), (lo, hi)| (V2::new(a.x.min(lo.x), a.y.min(lo.y)), V2::new(b.x.max(hi.x), b.y.max(hi.y)))).expect("the page draws shapes")
    }

    #[test]
    fn the_sheet_without_limits_stays_inside_the_page_and_an_update_to_nothing_removes_it() {
        let mut scene = Scene::new([0.0; 3]);
        let mut page = Page::default();
        page.update(&mut scene, Some(look(false, false)));
        let (lo, hi) = extent(&page, &scene);
        assert!(lo.x > 0 && lo.y > 0 && hi.x < iu(11693.0, IU_PER_MM) && hi.y < iu(8268.0, IU_PER_MM));
        page.update(&mut scene, None);
        assert!(page.handles.is_empty());
    }

    #[test]
    fn a_mirrored_sheet_fills_the_same_rectangle_with_the_title_block_on_the_left() {
        let mut scene = Scene::new([0.0; 3]);
        let mut page = Page::default();
        page.update(&mut scene, Some(look(false, false)));
        let plain = extent(&page, &scene);
        page.update(&mut scene, Some(look(false, true)));
        let flipped = extent(&page, &scene);
        assert_eq!(flipped.0.x, iu(11693.0, IU_PER_MM) - plain.1.x);
        assert_eq!(flipped.1.x, iu(11693.0, IU_PER_MM) - plain.0.x);
    }
}
