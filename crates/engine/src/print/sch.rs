// Port of KiCad 10.0.8 eeschema/printing/sch_printout.cpp (page list, fit scale, drawing sheet flags, colour mode).

use super::{fit_scale, PaperSize};
use crate::geom::V2;
use crate::drawing_sheet::PageInfo;
use crate::sch::format::{mils_to_iu, IU_PER_MILS};
use crate::sch::hierarchy::{sort_by_page_numbers, Schematic};
use crate::settings::app_settings_params::AppSettingsParams;

#[derive(Debug, Clone, PartialEq)]
pub struct SchPrintSettings {
    pub monochrome: bool,
    pub title_block: bool,
    pub background: bool,
    pub use_theme: bool,
    pub color_theme: String,
}

impl SchPrintSettings {
    pub fn load(config: &AppSettingsParams) -> SchPrintSettings {
        SchPrintSettings {
            monochrome: config.printing_monochrome,
            title_block: config.printing_title_block,
            background: config.printing_background,
            use_theme: config.printing_use_theme,
            color_theme: config.printing_color_theme.clone(),
        }
    }
}

impl Default for SchPrintSettings {
    fn default() -> SchPrintSettings {
        SchPrintSettings { monochrome: true, title_block: true, background: false, use_theme: false, color_theme: String::new() }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SchPage {
    pub number: usize,
    pub screen: usize,
    pub page_number: String,
    pub is_first_page: bool,
    pub paper_iu: (i32, i32),
    pub sheet_iu: (i32, i32),
    pub scale: f64,
    pub center: V2,
    pub monochrome: bool,
    pub background_white: bool,
    pub print_drawing_sheet: bool,
    pub pins_electrical_type: bool,
    pub theme: Option<String>,
}

pub fn sch_print_plan(schematic: &Schematic, settings: &SchPrintSettings, paper: PaperSize) -> Vec<SchPage> {
    let mut sheets = schematic.hierarchy.clone();
    sort_by_page_numbers(&mut sheets);
    let paper_iu = (mils_to_iu(f64::from((paper.width_inches * 1000.0) as i32)), mils_to_iu(f64::from((paper.height_inches * 1000.0) as i32)));
    sheets
        .iter()
        .enumerate()
        .map(|(index, sheet)| {
            let screen_page = &schematic.screens[sheet.screen].screen.page;
            let page = PageInfo::new(screen_page.page_type, screen_page.portrait, (screen_page.width_mils, screen_page.height_mils));
            let sheet_iu = ((page.width_mils * IU_PER_MILS) as i32, (page.height_mils * IU_PER_MILS) as i32);
            let scale = fit_scale((f64::from(paper_iu.0), f64::from(paper_iu.1)), (i64::from(sheet_iu.0), i64::from(sheet_iu.1))).unwrap_or(1.0);
            SchPage {
                number: index + 1,
                screen: sheet.screen,
                page_number: sheet.page_number.clone(),
                is_first_page: sheet.virtual_page_number == 1,
                paper_iu,
                sheet_iu,
                scale,
                center: V2::new(sheet_iu.0 / 2, sheet_iu.1 / 2),
                monochrome: settings.monochrome,
                background_white: settings.monochrome || !settings.background,
                print_drawing_sheet: settings.title_block,
                pins_electrical_type: false,
                theme: settings.use_theme.then(|| settings.color_theme.clone()),
            }
        })
        .collect()
}
