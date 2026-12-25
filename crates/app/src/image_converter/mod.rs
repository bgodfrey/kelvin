// Port of KiCad 10.0.8 bitmap2component/bitmap2cmp_panel.cpp (OpenProjectFiles, OnSizeChangeX, OnSizeChangeY, OnSizeUnitChange, ToggleAspectRatioLock, OnNegativeClicked, OnThresholdChange, OnExportToFile, OnExportToClipboard, ExportToBuffer) and bitmap2component/bitmap2cmp_frame.cpp (OnLoadFile, the four Export functions): Tools > Image Converter.

use crate::shell::feedback::Kind;

pub mod scenes;
mod view;

use std::path::{Path, PathBuf};

use kelvin_engine::bitmap2component::image::{FOOTPRINT_LAYERS, ImageSize, SizeUnit, SourceImage, export_to_buffer, format_output_size, stated_density};
use kelvin_engine::bitmap2component::potrace::Bitmap;
use kelvin_engine::bitmap2component::OutputFormat;
use kelvin_engine::project::history::add_file_to_history;
use kelvin_engine::settings::common_settings::new_common_settings;
use kelvin_engine::settings::bitmap2cmp_settings::{Bitmap2cmpSettings, new_bitmap2cmp_settings};
use rune::{FileDialogOptions, Pixels, TextEdit, Tx};
use rune_kit::Kit;

pub use view::view;

use crate::shell::State;
use crate::theme::kit;

pub const TITLE: &str = "Image Converter";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Symbol,
    Footprint,
    PostScript,
    DrawingSheet,
}

impl Format {
    pub const ALL: [Format; 4] = [Format::Symbol, Format::Footprint, Format::PostScript, Format::DrawingSheet];

    pub fn label(self) -> &'static str {
        match self {
            Format::Symbol => "Symbol (.kicad_sym file)",
            Format::Footprint => "Footprint (.kicad_mod file)",
            Format::PostScript => "Postscript (.ps file)",
            Format::DrawingSheet => "Drawing Sheet (.kicad_wks file)",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Symbol => "kicad_sym",
            Format::Footprint => "kicad_mod",
            Format::PostScript => "ps",
            Format::DrawingSheet => "kicad_wks",
        }
    }

    fn dialog_title(self) -> &'static str {
        match self {
            Format::Symbol => "Create Symbol Library",
            Format::Footprint => "Create Footprint Library",
            Format::PostScript => "Create PostScript File",
            Format::DrawingSheet => "Create Drawing Sheet File",
        }
    }

    fn output(self, clipboard: bool) -> OutputFormat {
        match self {
            Format::Symbol if clipboard => OutputFormat::SymbolPaste,
            Format::Symbol => OutputFormat::Symbol,
            Format::Footprint => OutputFormat::Footprint,
            Format::PostScript => OutputFormat::PostScript,
            Format::DrawingSheet => OutputFormat::DrawingSheet,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Original,
    Greyscale,
    BlackWhite,
}

impl Tab {
    pub const ALL: [Tab; 3] = [Tab::Original, Tab::Greyscale, Tab::BlackWhite];

    pub fn label(self) -> &'static str {
        match self {
            Tab::Original => "Original Picture",
            Tab::Greyscale => "Greyscale Picture",
            Tab::BlackWhite => "Black & White Picture",
        }
    }

    fn index(self) -> usize {
        Tab::ALL.iter().position(|tab| *tab == self).expect("a tab of the list")
    }
}

pub const UNITS: [(&str, SizeUnit); 3] = [("mm", SizeUnit::Mm), ("Inch", SizeUnit::Inch), ("DPI", SizeUnit::Unscaled)];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub threshold: i32,
    pub negative: bool,
    pub format: Format,
    pub layer: usize,
    pub unit: SizeUnit,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { threshold: 50, negative: false, format: Format::Symbol, layer: 0, unit: SizeUnit::Mm }
    }
}

impl Settings {
    pub fn from_config(config: &Bitmap2cmpSettings) -> Settings {
        let mut settings = Settings::default();
        if let Some((_, unit)) = usize::try_from(config.units).ok().and_then(|at| UNITS.get(at)) {
            settings.unit = *unit;
        }
        settings.threshold = config.threshold.clamp(0, 100);
        settings.negative = config.negative;
        settings.format = match config.last_format {
            0 | 1 => Format::Symbol,
            3 => Format::PostScript,
            4 => Format::DrawingSheet,
            _ => Format::Footprint,
        };
        if let Ok(layer) = usize::try_from(config.last_layer) {
            if layer < FOOTPRINT_LAYERS.len() {
                settings.layer = layer;
            }
        }
        settings
    }

    pub fn write_to(&self, config: &mut Bitmap2cmpSettings) {
        config.threshold = self.threshold;
        config.negative = self.negative;
        config.last_format = match self.format {
            Format::Symbol => 0,
            Format::Footprint => 2,
            Format::PostScript => 3,
            Format::DrawingSheet => 4,
        };
        config.last_layer = self.layer as i32;
        config.units = UNITS.iter().position(|(_, unit)| *unit == self.unit).unwrap_or(0) as i32;
    }
}

pub struct Loaded {
    pub file: PathBuf,
    pub image: SourceImage,
    pub bitmap: Bitmap,
}

pub struct ImageConverter {
    pub settings: Settings,
    pub image: Option<Loaded>,
    pub size_x: TextEdit,
    pub size_y: TextEdit,
    pub sx: ImageSize,
    pub sy: ImageSize,
    pub lock: bool,
    pub aspect_ratio: f64,
    pub tab: Tab,
    pub layer_menu: bool,
    pub pictures: [Pixels; 3],
    pub status: Option<(String, bool)>,
    pub kit: Kit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
}

fn panel(s: &mut State) -> &mut ImageConverter {
    s.image_converter.as_mut().expect("the image converter is open")
}

fn decode(path: &Path) -> Result<SourceImage, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("Cannot read '{}': {error}", path.display()))?;
    if let Ok(image) = SourceImage::from_png(&bytes) {
        return Ok(image);
    }
    let decoded = image::load_from_memory(&bytes).map_err(|_| format!("'{}' is not an image that the converter can read.", path.display()))?;
    let has_alpha = decoded.color().has_alpha();
    let rgba = decoded.to_rgba8();
    let (dpi_x, dpi_y) = stated_density(&bytes);
    Ok(SourceImage::from_rgba(rgba.width() as i32, rgba.height() as i32, dpi_x, dpi_y, rgba.into_raw(), has_alpha))
}

impl ImageConverter {
    fn refresh_pictures(&mut self) {
        let Some(loaded) = &self.image else { return };
        let (w, h) = (loaded.image.width, loaded.image.height);
        let mut original = Vec::with_capacity((w * h * 4) as usize);
        let mut grey = Vec::with_capacity((w * h * 4) as usize);
        let mut black_white = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                original.extend_from_slice(&loaded.image.pixel_rgba(x, y));
                let level = loaded.image.greyscale_at(x, y, self.settings.negative);
                grey.extend_from_slice(&[level, level, level, 255]);
                let level = if loaded.bitmap.get(x, y) { 0 } else { 255 };
                black_white.extend_from_slice(&[level, level, level, 255]);
            }
        }
        self.pictures[0].set(w as u32, h as u32, original);
        self.pictures[1].set(w as u32, h as u32, grey);
        self.pictures[2].set(w as u32, h as u32, black_white);
    }

    fn refresh_black_white(&mut self) {
        let Some(loaded) = &mut self.image else { return };
        loaded.bitmap = loaded.image.black_and_white(self.settings.threshold, self.settings.negative);
        let (w, h) = (loaded.image.width, loaded.image.height);
        let mut black_white = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let level = if loaded.bitmap.get(x, y) { 0 } else { 255 };
                black_white.extend_from_slice(&[level, level, level, 255]);
            }
        }
        self.pictures[2].set(w as u32, h as u32, black_white);
    }

    fn show_sizes(&mut self) {
        if self.image.is_none() {
            self.size_x.replace_text("");
            self.size_y.replace_text("");
            return;
        }
        let unit = self.settings.unit;
        self.size_x.replace_text(format_output_size(self.sx.output_size(), unit));
        self.size_y.replace_text(format_output_size(self.sy.output_size(), unit));
    }

    pub fn generate(&self, format: Format, clipboard: bool) -> Option<kelvin_engine::bitmap2component::Conversion> {
        let loaded = self.image.as_ref()?;
        let layer = if format == Format::Footprint { FOOTPRINT_LAYERS[self.settings.layer].1 } else { "F.SilkS" };
        Some(export_to_buffer(&loaded.bitmap, format.output(clipboard), &self.sx, &self.sy, layer))
    }

    pub fn size_problem(&self) -> Option<String> {
        self.image.as_ref()?;
        [("width", &self.size_x), ("height", &self.size_y)].into_iter().find_map(|(name, edit)| match edit.text.trim().parse::<f64>() {
            Ok(value) if value.is_finite() && value > 0.0 => None,
            _ => Some(format!("Enter an output {name} above 0.")),
        })
    }

    fn follow_edit(&mut self) {
        self.changed();
        if self.tab == Tab::Original {
            self.tab = Tab::BlackWhite;
        }
    }

    fn changed(&mut self) {
        if self.status.as_ref().is_some_and(|(_, error)| !error) {
            self.status = None;
        }
    }

    pub fn default_file_name(&self, format: Format) -> Option<String> {
        let loaded = self.image.as_ref()?;
        Some(format!("{}.{}", loaded.file.file_stem()?.to_string_lossy(), format.extension()))
    }
}

impl State {
    pub fn open_image_converter(&mut self) {
        if !crate::dialogs::session_only() {
            let config = crate::dialogs::app_settings(new_bitmap2cmp_settings);
            self.image_converter_settings = Settings::from_config(&config);
            self.image_converter_history = config.base.params.system_file_history.clone();
        }
        let mut sx = ImageSize::new();
        sx.set_unit(self.image_converter_settings.unit);
        let mut sy = ImageSize::new();
        sy.set_unit(self.image_converter_settings.unit);
        let mut converter = ImageConverter {
            settings: self.image_converter_settings,
            image: None,
            size_x: TextEdit::new(""),
            size_y: TextEdit::new(""),
            sx,
            sy,
            lock: true,
            aspect_ratio: 1.0,
            tab: Tab::BlackWhite,
            layer_menu: false,
            pictures: [Pixels::new(), Pixels::new(), Pixels::new()],
            status: None,
            kit: kit(&self.theme.c),
        };
        converter.sx.set_output_size(0.0, converter.settings.unit);
        converter.sy.set_output_size(0.0, converter.settings.unit);
        converter.show_sizes();
        self.image_converter = Some(Box::new(converter));
        self.ui.palette_open = false;
    }

    pub fn close_image_converter(&mut self) {
        if let Some(converter) = self.image_converter.take() {
            self.image_converter_settings = converter.settings;
            let mut config = crate::dialogs::app_settings(new_bitmap2cmp_settings);
            converter.settings.write_to(&mut config);
            config.base.params.system_file_history = self.image_converter_history.clone();
            crate::dialogs::save_app_settings(new_bitmap2cmp_settings, &config);
        }
    }

    pub fn image_converter_choose_image(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions { title: "Choose Image".into(), ..FileDialogOptions::default() }.filter("Image files", &["png", "jpg", "jpeg", "bmp", "gif"]);
        tx.open_file(options, |s: &mut State, result, _| match result {
            Ok(Some(path)) => s.image_converter_load(&path),
            Ok(None) => {}
            Err(error) => s.say(Kind::Refusal { near: None }, "No file dialog", error.to_string()),
        });
    }

    pub fn image_converter_load(&mut self, path: &Path) {
        match decode(path) {
            Ok(image) => {
                self.image_converter_load_image(path, image);
                let size = crate::dialogs::app_settings(new_common_settings).system_file_history_size.max(1) as usize;
                add_file_to_history(&mut self.image_converter_history, &path.to_string_lossy(), size);
            }
            Err(message) => panel(self).status = Some((message, true)),
        }
    }

    pub fn image_converter_drop(&mut self, files: &[PathBuf]) {
        if let Some(path) = files.first() {
            self.image_converter_load(path);
        }
    }

    pub fn image_converter_recent(&mut self, index: usize) {
        if let Some(path) = self.image_converter_history.get(index).cloned() {
            self.image_converter_load(Path::new(&path));
        }
    }

    pub fn image_converter_clear_history(&mut self) {
        self.image_converter_history.clear();
    }

    pub fn image_converter_load_image(&mut self, path: &Path, image: SourceImage) {
        let converter = panel(self);
        converter.aspect_ratio = image.width as f64 / image.height as f64;
        converter.sx.set_original_dpi(image.dpi_x);
        converter.sx.set_original_size_pixels(image.width);
        converter.sy.set_original_dpi(image.dpi_y);
        converter.sy.set_original_size_pixels(image.height);
        converter.sx.set_output_size_from_initial_image_size();
        converter.sy.set_output_size_from_initial_image_size();
        let bitmap = image.black_and_white(converter.settings.threshold, converter.settings.negative);
        converter.image = Some(Loaded { file: path.to_path_buf(), image, bitmap });
        converter.refresh_pictures();
        converter.show_sizes();
        converter.status = None;
    }

    pub fn image_converter_size_edited(&mut self, axis: Axis) {
        let converter = panel(self);
        let unit = converter.settings.unit;
        let text = match axis {
            Axis::X => converter.size_x.text.clone(),
            Axis::Y => converter.size_y.text.clone(),
        };
        converter.changed();
        let Ok(new_size) = text.trim().parse::<f64>() else { return };
        if converter.lock {
            let other = match axis {
                Axis::X => {
                    let mut calculated = new_size / converter.aspect_ratio;
                    if unit == SizeUnit::Unscaled {
                        calculated = converter.sy.output_size() * (new_size / converter.sx.output_size());
                    }
                    calculated
                }
                Axis::Y => {
                    let mut calculated = new_size * converter.aspect_ratio;
                    if unit == SizeUnit::Unscaled {
                        calculated = converter.sx.output_size() * (new_size / converter.sx.output_size());
                    }
                    calculated
                }
            };
            match axis {
                Axis::X => {
                    converter.sy.set_output_size(other, unit);
                    converter.size_y.replace_text(format_output_size(converter.sy.output_size(), unit));
                }
                Axis::Y => {
                    converter.sx.set_output_size(other, unit);
                    converter.size_x.replace_text(format_output_size(converter.sx.output_size(), unit));
                }
            }
        }
        match axis {
            Axis::X => converter.sx.set_output_size(new_size, unit),
            Axis::Y => converter.sy.set_output_size(new_size, unit),
        }
    }

    pub fn image_converter_unit(&mut self, index: usize) {
        let converter = panel(self);
        let unit = UNITS[index].1;
        converter.changed();
        converter.settings.unit = unit;
        converter.sx.set_unit(unit);
        converter.sy.set_unit(unit);
        converter.show_sizes();
    }

    pub fn image_converter_lock(&mut self) {
        let converter = panel(self);
        converter.lock = !converter.lock;
        if converter.lock {
            self.image_converter_size_edited(Axis::X);
        }
    }

    pub fn image_converter_threshold(&mut self, value: i32) {
        let converter = panel(self);
        converter.settings.threshold = value.clamp(0, 100);
        converter.refresh_black_white();
        converter.follow_edit();
    }

    pub fn image_converter_negative(&mut self) {
        let converter = panel(self);
        converter.settings.negative = !converter.settings.negative;
        converter.refresh_pictures();
        converter.refresh_black_white();
        converter.follow_edit();
    }

    pub fn image_converter_reset(&mut self) {
        let converter = panel(self);
        if converter.image.is_none() {
            return;
        }
        let defaults = Settings::default();
        converter.settings.threshold = defaults.threshold;
        converter.settings.negative = defaults.negative;
        converter.sx.set_output_size_from_initial_image_size();
        converter.sy.set_output_size_from_initial_image_size();
        converter.refresh_pictures();
        converter.refresh_black_white();
        converter.show_sizes();
        converter.changed();
    }

    pub fn image_converter_format(&mut self, format: Format) {
        let converter = panel(self);
        converter.settings.format = format;
        converter.layer_menu = false;
        converter.changed();
    }

    pub fn image_converter_layer(&mut self, layer: usize) {
        let converter = panel(self);
        converter.settings.layer = layer.min(FOOTPRINT_LAYERS.len() - 1);
        converter.changed();
    }

    pub fn image_converter_tab(&mut self, tab: Tab) {
        panel(self).tab = tab;
    }

    pub fn image_converter_export_file(&mut self, tx: &mut Tx) {
        let converter = panel(self);
        let format = converter.settings.format;
        let Some(file_name) = converter.default_file_name(format) else { return };
        if converter.size_problem().is_some() {
            return;
        }
        let directory = converter.image.as_ref().and_then(|loaded| loaded.file.parent().map(Path::to_path_buf));
        let options = FileDialogOptions { title: format.dialog_title().into(), directory, file_name: Some(file_name), ..FileDialogOptions::default() }.filter(format.label(), &[format.extension()]);
        tx.save_file(options, move |s: &mut State, result, _| match result {
            Ok(Some(path)) => s.image_converter_write(&path),
            Ok(None) => {}
            Err(error) => s.say(Kind::Refusal { near: None }, "No file dialog", error.to_string()),
        });
    }

    pub fn image_converter_write(&mut self, path: &Path) {
        let converter = panel(self);
        let format = converter.settings.format;
        let path = if path.extension().is_none_or(|extension| extension != format.extension()) { path.with_extension(format.extension()) } else { path.to_path_buf() };
        let Some(conversion) = converter.generate(format, false) else { return };
        converter.status = Some(match std::fs::write(&path, &conversion.data) {
            Ok(()) if conversion.errors.is_empty() => (format!("Wrote '{}'", path.display()), false),
            Ok(()) => (conversion.errors.join(" "), true),
            Err(_) => (format!("File '{}' could not be created.", path.display()), true),
        });
    }

    pub fn image_converter_export_clipboard(&mut self, tx: &mut Tx) {
        let converter = panel(self);
        let format = converter.settings.format;
        if converter.size_problem().is_some() {
            return;
        }
        let Some(conversion) = converter.generate(format, true) else { return };
        converter.status = Some(if conversion.errors.is_empty() { ("Copied to the clipboard.".to_owned(), false) } else { (conversion.errors.join(" "), true) });
        tx.copy(conversion.data);
    }
}
