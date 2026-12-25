// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_render_job.cpp (TransferDataToWindow, TransferDataFromWindow and the choice lists) over the job of a jobset.
// Forced by Rune: Rune gives the app no query for the display size, so the fields of an unset job take the size of the primary display from the operating system (1920 by 1080 where the app cannot ask); KiCad takes the display of the dialog's window. The job keeps the size unset until the person changes it.

mod view;

pub mod scenes;

use kelvin_engine::jobs::Job;
use kelvin_engine::jobs::other::{RenderBackground, RenderFormat, RenderQuality, RenderSide};
use kelvin_engine::pcb::model3d::viewer::board_adapter::{FOLLOW_PCB, FOLLOW_PLOT_SETTINGS};
use kelvin_engine::settings::eda_3d_viewer_settings::new_eda_3d_viewer_settings;
use rune::TextEdit;
use rune_kit::Kit;

use crate::dialogs::app_settings;
use crate::project_manager::jobset;
use crate::shell::State;
use crate::theme::kit;

pub use view::view;

const PNG_PATH: &str = "${KIPRJMOD}/out/render.png";
const JPEG_PATH: &str = "${KIPRJMOD}/out/render.jpg";
const QUALITY: [(&str, RenderQuality); 4] = [("Basic", RenderQuality::Basic), ("High", RenderQuality::High), ("User", RenderQuality::User), ("Custom", RenderQuality::JobSettings)];

pub const TITLE: &str = "Render PCB Job Settings";
pub const FORMATS: [(&str, RenderFormat); 2] = [("PNG", RenderFormat::Png), ("JPEG", RenderFormat::Jpeg)];
pub const BACKGROUNDS: [(&str, RenderBackground); 3] = [("Default", RenderBackground::Default), ("Transparent", RenderBackground::Transparent), ("Opaque", RenderBackground::Opaque)];
pub const SIDES: [(&str, RenderSide); 6] = [("Top", RenderSide::Top), ("Bottom", RenderSide::Bottom), ("Left", RenderSide::Left), ("Right", RenderSide::Right), ("Front", RenderSide::Front), ("Back", RenderSide::Back)];
pub const PRESETS: [&str; 3] = ["Default", "Follow PCB Editor", "Follow PCB Plot Settings"];
const FALLBACK_SIZE: (i32, i32) = (1920, 1080);

#[cfg(windows)]
fn display_size() -> (i32, i32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    let (width, height) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    if width > 0 && height > 0 { (width, height) } else { FALLBACK_SIZE }
}

#[cfg(not(windows))]
fn display_size() -> (i32, i32) {
    FALLBACK_SIZE
}

pub struct Field {
    pub label: &'static str,
    pub whole: bool,
    pub low: f64,
    pub high: f64,
}

pub const WIDTH: usize = 0;
pub const HEIGHT: usize = 1;
pub const ZOOM: usize = 2;
pub const PIVOT: usize = 3;
pub const PAN: usize = 6;
pub const ROTATION: usize = 9;
pub const LIGHTS: usize = 12;
pub const ELEVATION: usize = 16;

pub const FIELDS: [Field; 17] = [
    Field { label: "Width", whole: true, low: 128.0, high: 32767.0 },
    Field { label: "Height", whole: true, low: 128.0, high: 32767.0 },
    Field { label: "Zoom", whole: false, low: 0.0, high: 100.0 },
    Field { label: "Pivot X", whole: false, low: -10000.0, high: 10000.0 },
    Field { label: "Pivot Y", whole: false, low: -10000.0, high: 10000.0 },
    Field { label: "Pivot Z", whole: false, low: -10000.0, high: 10000.0 },
    Field { label: "Pan X", whole: false, low: -10000.0, high: 10000.0 },
    Field { label: "Pan Y", whole: false, low: -10000.0, high: 10000.0 },
    Field { label: "Pan Z", whole: false, low: -10000.0, high: 10000.0 },
    Field { label: "Rotation X", whole: false, low: -10000.0, high: 10000.0 },
    Field { label: "Rotation Y", whole: false, low: -10000.0, high: 10000.0 },
    Field { label: "Rotation Z", whole: false, low: -10000.0, high: 10000.0 },
    Field { label: "Top light", whole: false, low: 0.0, high: 1.0 },
    Field { label: "Bottom light", whole: false, low: 0.0, high: 1.0 },
    Field { label: "Side light", whole: false, low: 0.0, high: 1.0 },
    Field { label: "Camera light", whole: false, low: 0.0, high: 1.0 },
    Field { label: "Side lights elevation", whole: true, low: 0.0, high: 90.0 },
];

pub struct RenderJob {
    units: crate::shell::model::Units,
    pub index: usize,
    pub output: TextEdit,
    pub format: usize,
    pub variant: TextEdit,
    pub quality: RenderQuality,
    pub presets: Vec<String>,
    pub preset: usize,
    pub preset_menu: bool,
    pub side_menu: bool,
    pub stackup: bool,
    pub background: usize,
    pub side: usize,
    pub perspective: bool,
    pub procedural: bool,
    pub floor: bool,
    pub anti_alias: bool,
    pub post_process: bool,
    pub unset_size: [bool; 2],
    pub fields: Vec<TextEdit>,
    pub error: Option<(usize, String)>,
    pub kit: Kit,
}

fn shown(value: f64) -> String {
    let text = format!("{value:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn panel(s: &mut State) -> &mut RenderJob {
    s.render_job.as_mut().expect("the render job settings are open")
}

impl State {
    pub fn render_job_open(&mut self, index: usize) {
        let Some(Job::PcbRender(job)) = self.manager.editor.as_ref().and_then(|editor| editor.jobset.jobs.get(index)).map(|entry| &entry.job) else { return };
        let mut presets: Vec<String> = PRESETS.iter().map(|name| (*name).to_owned()).collect();
        presets.extend(app_settings(new_eda_3d_viewer_settings).layer_presets.0.iter().map(|preset| preset.name.clone()));
        let preset = if job.appearance_preset == FOLLOW_PCB {
            1
        } else if job.appearance_preset == FOLLOW_PLOT_SETTINGS {
            2
        } else {
            presets.iter().skip(PRESETS.len()).position(|name| *name == job.appearance_preset).map_or(0, |at| at + PRESETS.len())
        };
        let display = display_size();
        let (width, height) = (if job.width == 0 { display.0 } else { job.width }, if job.height == 0 { display.1 } else { job.height });
        let numbers = [
            f64::from(width), f64::from(height), job.zoom,
            job.pivot_x, job.pivot_y, job.pivot_z,
            job.pan_x, job.pan_y, job.pan_z,
            job.rotation_x, job.rotation_y, job.rotation_z,
            job.light_top_intensity[0], job.light_bottom_intensity[0], job.light_side_intensity[0], job.light_camera_intensity[0],
            f64::from(job.light_side_elevation),
        ];
        let units = self.doc.cursor.units;
        let form = RenderJob {
            units,
            index,
            output: TextEdit::new(if !job.base.output_path.is_empty() { &job.base.output_path } else if job.format == RenderFormat::Jpeg { JPEG_PATH } else { PNG_PATH }),
            variant: TextEdit::new(&job.variant),
            quality: job.quality,
            format: FORMATS.iter().position(|(_, format)| *format == job.format).unwrap_or(0),
            presets,
            preset,
            preset_menu: false,
            side_menu: false,
            stackup: job.use_board_stackup_colors,
            background: BACKGROUNDS.iter().position(|(_, style)| *style == job.bg_style).unwrap_or(0),
            side: SIDES.iter().position(|(_, side)| *side == job.side).unwrap_or(0),
            perspective: job.perspective,
            procedural: job.procedural_textures,
            floor: job.floor,
            anti_alias: job.anti_alias,
            post_process: job.post_process,
            unset_size: [job.width == 0, job.height == 0],
            fields: numbers.into_iter().enumerate().map(|(at, value)| {
                let text = if (PIVOT..ROTATION).contains(&at) {
                    crate::shell::model::field_length((value * 1e6).round() as i64, units)
                } else if (ROTATION..LIGHTS).contains(&at) || at == ELEVATION {
                    crate::shell::model::field_angle(value)
                } else {
                    shown(value)
                };
                TextEdit::new(text)
            }).collect(),
            error: None,
            kit: kit(&self.theme.c),
        };
        self.render_job = Some(Box::new(form));
        self.ui.palette_open = false;
    }

    pub fn render_job_close(&mut self) {
        self.render_job = None;
    }

    pub fn render_job_set(&mut self, change: impl FnOnce(&mut RenderJob)) {
        let form = panel(self);
        form.error = None;
        change(form);
    }

    pub fn render_job_ok(&mut self) {
        let form = panel(self);
        if form.output.text.trim().is_empty() {
            return;
        }
        let mut numbers = [0.0; FIELDS.len()];
        for (at, field) in FIELDS.iter().enumerate() {
            match form.fields[at].text.trim().parse::<f64>() {
                Ok(value) if value.is_finite() => {
                    let value = if (PIVOT..ROTATION).contains(&at) {
                        form.units.to_nm(value) as f64 / 1e6
                    } else if field.whole {
                        value.round()
                    } else {
                        value
                    };
                    numbers[at] = value.clamp(field.low, field.high);
                }
                _ => {
                    form.error = Some((at, "A number is needed.".to_owned()));
                    return;
                }
            }
        }
        let index = form.index;
        let preset = match form.preset {
            0 => String::new(),
            1 => FOLLOW_PCB.to_owned(),
            2 => FOLLOW_PLOT_SETTINGS.to_owned(),
            at => form.presets[at].clone(),
        };
        let Some(Job::PcbRender(job)) = self.manager.editor.as_mut().and_then(|editor| editor.jobset.jobs.get_mut(index)).map(|entry| &mut entry.job) else { return };
        let form = self.render_job.as_ref().expect("open");
        job.base.set_configured_output_path(&form.output.text);
        job.format = FORMATS[form.format].1;
        job.quality = form.quality;
        job.variant = form.variant.text.clone();
        job.appearance_preset = preset;
        job.use_board_stackup_colors = form.stackup;
        job.bg_style = BACKGROUNDS[form.background].1;
        job.side = SIDES[form.side].1;
        job.zoom = numbers[ZOOM];
        job.procedural_textures = form.procedural;
        job.floor = form.floor;
        job.anti_alias = form.anti_alias;
        job.post_process = form.post_process;
        let kept = |at: usize, default: i32| if form.unset_size[at] && numbers[at] as i32 == default { 0 } else { numbers[at] as i32 };
        let display = display_size();
        job.width = kept(WIDTH, display.0);
        job.height = kept(HEIGHT, display.1);
        (job.pivot_x, job.pivot_y, job.pivot_z) = (numbers[PIVOT], numbers[PIVOT + 1], numbers[PIVOT + 2]);
        (job.pan_x, job.pan_y, job.pan_z) = (numbers[PAN], numbers[PAN + 1], numbers[PAN + 2]);
        (job.rotation_x, job.rotation_y, job.rotation_z) = (numbers[ROTATION], numbers[ROTATION + 1], numbers[ROTATION + 2]);
        job.light_top_intensity = [numbers[LIGHTS]; 3];
        job.light_bottom_intensity = [numbers[LIGHTS + 1]; 3];
        job.light_side_intensity = [numbers[LIGHTS + 2]; 3];
        job.light_camera_intensity = [numbers[LIGHTS + 3]; 3];
        job.light_side_elevation = numbers[ELEVATION] as i32;
        job.perspective = form.perspective;
        self.render_job = None;
        jobset::refresh_options(self, index);
    }
}
