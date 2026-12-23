// Port of KiCad 10.0.8 3d-viewer/dialogs/dialog_export_3d_image.cpp: the size and the resolution of the exported 3D view.

use std::path::{Path, PathBuf};

use kelvin_engine::settings::eda_3d_viewer_settings::Eda3dViewerSettings;
use rune::{El, FileDialogOptions, Key, TextEdit, Tx, col, el, row, text};
use rune_kit::{Checkbox, Kit, TextInput};

use super::export::{Format, Request};
use crate::shell::chrome::{Weight, button};
use crate::shell::dialog_shell::{self, Body, Footer, Primary, Spec, Width};
use crate::shell::feedback::Kind;
use crate::shell::palette::form::chip;
use crate::shell::{State, checks, model::Severity, parts};
use crate::theme::{Colors, kit, space, step, text as ty};

const TITLE: &str = "Export 3D View";
const WIDTH: f32 = 520.0;
const LABEL_W: f32 = 76.0;
const FIELD_W: f32 = 104.0;
const SIZE_UNITS: [&str; 4] = ["pixels", "%", "mm", "in"];
const RESOLUTION_UNITS: [&str; 2] = ["pixels/in", "pixels/mm"];
const PIXELS: i32 = 0;
const PERCENT: i32 = 1;
const MM: i32 = 2;
const INCHES: i32 = 3;
const PIXELS_PER_MM: i32 = 1;

pub struct ExportDialog {
    pub(crate) kit: Kit,
    destination: TextEdit,
    width: TextEdit,
    height: TextEdit,
    x_resolution: TextEdit,
    y_resolution: TextEdit,
    size_units: i32,
    resolution_units: i32,
    lock_aspect_ratio: bool,
    aspect_ratio: f64,
    original: [u32; 2],
}

fn number(edit: &TextEdit) -> Option<f64> {
    edit.text.trim().parse::<f64>().ok().filter(|value| value.is_finite())
}

fn rounded(value: f64, digits: usize) -> String {
    format!("{value:.digits$}")
}

fn resolution(value: f64, units: i32) -> TextEdit {
    TextEdit::new(rounded(value, if units == PIXELS_PER_MM { 3 } else { 0 }))
}

fn rounded_value(value: f64, digits: usize) -> f64 {
    let scale = 10f64.powi(digits as i32);
    (value * scale).round() / scale
}

fn pixels_per_inch(resolution: f64, units: i32) -> f64 {
    if units == PIXELS_PER_MM { resolution * 25.4 } else { resolution }
}

fn get_pixel_size(original: [u32; 2], width: f64, height: f64, x_resolution: f64, y_resolution: f64, units: i32) -> [i64; 2] {
    match units {
        PIXELS => [width as i64, height as i64],
        PERCENT => [(width * f64::from(original[0]) / 100.0) as i64, (height * f64::from(original[1]) / 100.0) as i64],
        MM => [(width * x_resolution / 25.4) as i64, (height * y_resolution / 25.4) as i64],
        INCHES => [(width * x_resolution) as i64, (height * y_resolution) as i64],
        _ => [10, 10],
    }
}

impl ExportDialog {
    fn new(canvas: [u32; 2], destination: &Path, cfg: &Eda3dViewerSettings, kit: Kit) -> ExportDialog {
        let width = if cfg.export_image_width > 0 { cfg.export_image_width } else { canvas[0] as i32 };
        let height = if cfg.export_image_height > 0 { cfg.export_image_height } else { canvas[1] as i32 };
        let resolution_units = cfg.export_image_resolution_units.clamp(0, 1);
        ExportDialog {
            kit,
            destination: TextEdit::new(destination.display().to_string()),
            width: TextEdit::new(rounded(f64::from(width), 0)),
            height: TextEdit::new(rounded(f64::from(height), 0)),
            x_resolution: resolution(cfg.export_image_x_resolution, resolution_units),
            y_resolution: resolution(cfg.export_image_y_resolution, resolution_units),
            size_units: cfg.export_image_size_units.clamp(0, 3),
            resolution_units,
            lock_aspect_ratio: cfg.export_image_lock_aspect_ratio,
            aspect_ratio: f64::from(width) / f64::from(height),
            original: canvas,
        }
    }

    fn path(&self) -> &Path {
        Path::new(self.destination.text.trim())
    }

    fn has_filename(&self) -> bool {
        self.path().file_name().is_some() && !self.destination.text.trim().ends_with(std::path::is_separator)
    }

    fn set_format(&mut self, format: Format) {
        let extension = match format {
            Format::Png => "png",
            Format::Jpeg => "jpg",
        };
        let path = if self.has_filename() { self.path().with_extension(extension) } else { self.path().join("board").with_extension(extension) };
        self.destination = TextEdit::new(path.display().to_string());
    }

    fn values(&self) -> Option<[f64; 4]> {
        Some([number(&self.width)?, number(&self.height)?, number(&self.x_resolution)?, number(&self.y_resolution)?])
    }

    fn pixel_size(&self) -> Option<[i64; 2]> {
        let [width, height, x, y] = self.values()?;
        Some(get_pixel_size(self.original, width, height, pixels_per_inch(x, self.resolution_units), pixels_per_inch(y, self.resolution_units), self.size_units))
    }

    fn output(&self) -> Result<([u32; 2], PathBuf), &'static str> {
        let path = self.path();
        if !self.has_filename() {
            return Err("Enter a filename.");
        }
        Format::of(path).ok_or("Use .png, .jpg or .jpeg.")?;
        let [width, height] = self.pixel_size().ok_or("Enter numbers.")?;
        if !(1..=i64::from(i32::MAX)).contains(&width) || !(1..=i64::from(i32::MAX)).contains(&height) {
            return Err("Enter a valid size.");
        }
        let path = if path.extension().is_none() { path.with_extension("png") } else { path.to_owned() };
        Ok(([width as u32, height as u32], path))
    }

    fn changes_aspect(&self, [width, height]: [u32; 2]) -> bool {
        let [w, h] = self.original.map(u64::from);
        (u64::from(width) * h).abs_diff(u64::from(height) * w) > w.max(h) / 2
    }

    fn width_changed(&mut self) {
        let (Some(width), true) = (number(&self.width), self.lock_aspect_ratio) else { return };
        let height = if self.size_units == PERCENT { f64::from(self.original[0]) * width / 100.0 / self.aspect_ratio } else { width / self.aspect_ratio };
        self.height = TextEdit::new(rounded(rounded_value(height.max(1.0), 0), 0));
    }

    fn height_changed(&mut self) {
        let (Some(height), true) = (number(&self.height), self.lock_aspect_ratio) else { return };
        let width = if self.size_units == PERCENT { f64::from(self.original[1]) * height / 100.0 * self.aspect_ratio } else { height * self.aspect_ratio };
        self.width = TextEdit::new(rounded(rounded_value(width.max(1.0), 0), 0));
    }

    fn lock_toggled(&mut self) {
        self.lock_aspect_ratio = !self.lock_aspect_ratio;
        if self.lock_aspect_ratio {
            if let (Some(width), Some(height)) = (number(&self.width), number(&self.height)) {
                self.aspect_ratio = width / height;
            }
        }
    }

    fn convert_size_units(&mut self, from: i32, to: i32) {
        if from == to {
            return;
        }
        let Some([width, height, x, y]) = self.values() else { return };
        let (x, y) = (pixels_per_inch(x, self.resolution_units), pixels_per_inch(y, self.resolution_units));
        let [pixel_width, pixel_height] = get_pixel_size(self.original, width, height, x, y, from);
        let (pixel_width, pixel_height) = (pixel_width as f64, pixel_height as f64);
        let (width, height) = match to {
            PIXELS => (pixel_width, pixel_height),
            PERCENT => (pixel_width * 100.0 / f64::from(self.original[0]), pixel_height * 100.0 / f64::from(self.original[1])),
            MM => (pixel_width * 25.4 / x, pixel_height * 25.4 / y),
            _ => (pixel_width / x, pixel_height / y),
        };
        self.width = TextEdit::new(rounded(width, 0));
        self.height = TextEdit::new(rounded(height, 0));
    }

    fn convert_resolution_units(&mut self, from: i32, to: i32) {
        if from == to {
            return;
        }
        let Some([_, _, x, y]) = self.values() else { return };
        let factor = if to == PIXELS_PER_MM { 1.0 / 25.4 } else { 25.4 };
        self.x_resolution = resolution(x * factor, to);
        self.y_resolution = resolution(y * factor, to);
    }
}

fn dialog(s: &mut State) -> &mut ExportDialog {
    s.viewer3d.export_dialog.as_mut().expect("the export dialog is open")
}

impl State {
    pub fn open_export_dialog(&mut self) {
        let canvas = [self.viewer3d.camera.window_size[0].max(1) as u32, self.viewer3d.camera.window_size[1].max(1) as u32];
        let destination = self.engine.as_ref().and_then(|engine| {
            engine.project.as_ref().map(|project| &project.path).or_else(|| engine.design().board.as_ref().map(|(path, _)| path))
        }).map_or_else(|| PathBuf::from("board.png"), |path| path.with_extension("png"));
        let dialog = ExportDialog::new(canvas, &destination, &self.viewer3d.cfg, kit(&self.theme.c));
        self.viewer3d.export_dialog = Some(Box::new(dialog));
        self.ui.palette_open = false;
    }

    pub fn close_export_dialog(&mut self) {
        self.viewer3d.export_dialog = None;
    }

    pub fn export_dialog_ok(&mut self) {
        let Some(dialog) = self.viewer3d.export_dialog.take() else { return };
        let (Ok((size, path)), Some([_, _, x, y])) = (dialog.output(), dialog.values()) else {
            self.viewer3d.export_dialog = Some(dialog);
            return;
        };
        let cfg = &mut self.viewer3d.cfg;
        cfg.export_image_width = size[0] as i32;
        cfg.export_image_height = size[1] as i32;
        cfg.export_image_x_resolution = x;
        cfg.export_image_y_resolution = y;
        cfg.export_image_size_units = dialog.size_units;
        cfg.export_image_resolution_units = dialog.resolution_units;
        cfg.export_image_lock_aspect_ratio = dialog.lock_aspect_ratio;
        self.save_viewer3d_settings();
        let path = match &self.engine {
            Some(engine) if path.is_relative() => engine.design().dir.join(path),
            _ => path,
        };
        self.request_3d_export(Request::File(size, path));
    }
}

fn labelled(c: &Colors, label: &'static str, control: El) -> El {
    let label = text(label).w(LABEL_W).font(ty::LABEL).color(c.ink_muted);
    parts::field_row(label, control, false).min_h(space::ROW_H)
}

fn field(d: &ExportDialog, key: &'static str, label: &'static str, edit: fn(&mut State) -> &mut TextEdit, changed: fn(&mut State)) -> El {
    let source = match key {
        "export3d-width" => &d.width,
        "export3d-height" => &d.height,
        "export3d-x-resolution" => &d.x_resolution,
        _ => &d.y_resolution,
    };
    TextInput::new(source).width(Some(FIELD_W)).label(label).text_style(ty::FIGURE).height(space::FIELD_H).on_edit(edit).on_change(move |s: &mut State, _| changed(s)).build(&d.kit).key(key)
}

fn choices(c: &Colors, key: &'static str, label: &'static str, names: &'static [&'static str], now: i32, pick: fn(&mut State, i32)) -> El {
    row().role("radiogroup").label(label).flex_wrap().gap(6.0).grow(1.0).min_w(0.0).children(
        names.iter().enumerate().map(move |(index, name)| chip(format!("{key}-{index}"), (*name).to_owned(), index as i32 == now, c).on_press(move |s: &mut State| pick(s, index as i32))),
    )
}

fn choose_folder(s: &mut State, tx: &mut Tx) {
    let d = dialog(s);
    let path = d.path();
    let (directory, name) = match path.file_name().filter(|_| d.has_filename()) {
        Some(name) => (path.parent().map(Path::to_path_buf), name.to_owned()),
        None => (Some(path.to_owned()), "board.png".into()),
    };
    let options = FileDialogOptions { title: "Choose destination folder".into(), directory, ..Default::default() };
    tx.open_folder(options, move |s: &mut State, result, _| match result {
        Ok(Some(folder)) => {
            if let Some(d) = &mut s.viewer3d.export_dialog {
                d.destination = TextEdit::new(folder.join(name).display().to_string());
            }
        }
        Ok(None) => {}
        Err(error) => {
            eprintln!("kelvin: {error}");
            s.say(Kind::Refusal { near: None }, "Can’t open the folder picker", "Enter the destination path instead.");
        }
    });
}

fn destination_fields(d: &ExportDialog, c: &Colors) -> El {
    let path = TextInput::new(&d.destination)
        .label("Destination").width(None).height(space::FIELD_H).text_style(ty::LABEL)
        .on_edit(|s: &mut State| &mut dialog(s).destination)
        .build(&d.kit).key("export3d-destination").help(d.destination.text.clone());
    let browse = button(&d.kit, "export3d-folder", "Browse…", Weight::Secondary).h(space::BUTTON_H).on_press_tx(choose_folder);
    let destination = row().grow(1.0).min_w(0.0).items_center().gap(space::BUTTON_GAP)
        .child(el().grow(1.0).min_w(0.0).child(path))
        .child(browse);
    let formats = row().role("radiogroup").label("Format").gap(step::S1H).children([Format::Png, Format::Jpeg].map(|format| {
        chip(format!("export3d-format-{}", format.name()), format.name().to_owned(), Format::of(d.path()) == Some(format), c)
            .on_press(move |s: &mut State| dialog(s).set_format(format))
    }));
    col().gap(step::S1).child(labelled(c, "Destination", destination)).child(labelled(c, "Format", formats))
}

pub fn view(s: &State, window: [f32; 2]) -> Option<El> {
    let d = s.viewer3d.export_dialog.as_ref()?;
    let c = &s.theme.c;
    let output = d.output();
    let warning = output.as_ref().is_ok_and(|(size, _)| d.changes_aspect(*size)).then(|| {
        row().gap(space::ROW_PAD).items_center().role("status")
            .child(checks::severity_mark(Severity::Warning, c))
            .child(text("Width and height scale differently from the 3D view.").font(ty::LABEL).color(c.warning))
    });
    let lock = Checkbox::new(d.lock_aspect_ratio).label("Lock aspect ratio")
        .on_toggle(|s: &mut State| dialog(s).lock_toggled()).build(&d.kit).key("export3d-lock");
    let line = || row().gap(space::ROW_PAD).items_center().grow(1.0).min_w(0.0);
    let size_section = col()
        .gap(step::S1)
        .child(parts::section_heading(c, "Image size"))
        .child(labelled(c, "Width", line().child(field(d, "export3d-width", "Width", |s| &mut dialog(s).width, |s| dialog(s).width_changed())).child(choices(c, "export3d-size-unit", "Size units", &SIZE_UNITS, d.size_units, |s, index| {
            let dialog = dialog(s);
            let from = dialog.size_units;
            dialog.size_units = index;
            dialog.convert_size_units(from, index);
        }))))
        .child(labelled(c, "Height", line().child(field(d, "export3d-height", "Height", |s| &mut dialog(s).height, |s| dialog(s).height_changed())).child(lock)))
        .children(warning);
    let resolution_section = col()
        .gap(step::S1)
        .child(parts::section_heading(c, "Resolution"))
        .child(labelled(c, "Horizontal", line().child(field(d, "export3d-x-resolution", "X resolution", |s| &mut dialog(s).x_resolution, |_| {})).child(choices(c, "export3d-resolution-unit", "Resolution units", &RESOLUTION_UNITS, d.resolution_units, |s, index| {
            let dialog = dialog(s);
            let from = dialog.resolution_units;
            dialog.resolution_units = index;
            dialog.convert_resolution_units(from, index);
        }))))
        .child(labelled(c, "Vertical", field(d, "export3d-y-resolution", "Y resolution", |s| &mut dialog(s).y_resolution, |_| {})));
    let content = col().w_full().padding(space::DIALOG_PAD).gap(step::S3)
        .child(destination_fields(d, c)).child(size_section).child(resolution_section);
    let spec = Spec {
        key: "export3d",
        scrim: "export3d-scrim",
        content: "export3d-content",
        role: "dialog",
        title: TITLE.to_owned(),
        subject: None,
        width: Width::Fixed(WIDTH),
        height_hint: None,
        top: None,
        click_outside: false,
        close: Some(State::close_export_dialog),
    };
    let key = "export3d-ok".to_owned();
    let label = Format::of(d.path()).map_or_else(|| "Export".to_owned(), |format| format!("Export {}", format.name()));
    let (primary, summary) = match output {
        Ok(([width, height], _)) => (Primary::Ready { key, label, press: State::export_dialog_ok }, Some(format!("{width} × {height} pixels"))),
        Err(reason) => (Primary::Blocked { key, label, reason: reason.to_owned() }, None),
    };
    let footer = Footer::Actions {
        summary,
        error: false,
        extra: Vec::new(),
        cancel: Some(("Cancel", State::close_export_dialog)),
        primary,
    };
    Some(dialog_shell::dialog(s, window, spec, Body::Scroll(content), footer).on_key(|s: &mut State, ev, tx| {
        let ok = ev.key == Key::Enter && s.viewer3d.export_dialog.as_ref().is_some_and(|d| d.output().is_ok());
        if ok {
            tx.instant();
            s.export_dialog_ok();
        }
        ok
    }))
}
