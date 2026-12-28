// Port of KiCad 10.0.8 gerbview/dialogs/dialog_print_gerbview.cpp (GERBVIEW_CONTROL::Print) and the options of common/dialogs/dialog_print_generic.cpp that the viewer shows.

use std::path::PathBuf;

use kelvin_engine::print::gerber::{GerbviewPrintoutSettings, PrintLayer, gerbview_print_plan, plot_pdf};
use kelvin_engine::print::{MAX_SCALE, MIN_SCALE, PaperSize, ScaleChoice};
use kelvin_engine::settings::color4d::Color4d;
use rune::{Cursor, El, FileDialogOptions, Key, TextEdit, Tx, col, row, spacer, text, text_input};
use rune_kit::{Checkbox, RadioItem, glyphs};

use super::super::chrome::{Cut, cut, face, icon_button};
use super::super::home::shown;
use super::super::path_field::{PathKind, path_field};
use super::super::State;
use super::export::button;
use crate::theme::{Colors, radius, space, text as ty};
use crate::shell::feedback::Kind;

const A4_PORTRAIT: PaperSize = PaperSize { width_inches: 8.268, height_inches: 11.693 };
const OUTPUT_FILE: &str = "gerber-print.pdf";
const MODES: [&str; 2] = ["Color", "Black and white"];
const SCALES: [&str; 3] = ["1:1", "Fit to page", "Custom"];
const LIST_ROWS: f32 = 8.0;

pub struct Print {
    pub(super) checked: Vec<bool>,
    pub(super) mirror: bool,
    pub(super) black_white: bool,
    pub(super) scale: usize,
    pub(super) custom: TextEdit,
    pub(super) output: TextEdit,
}

impl Print {
    pub fn set_for_scene(&mut self, scale: usize, custom: &str, mirror: bool, black_white: bool) {
        self.scale = scale;
        self.custom = TextEdit::new(custom);
        self.mirror = mirror;
        self.black_white = black_white;
    }
}

impl State {
    pub fn open_gerber_print(&mut self) {
        self.gerbview.selected = None;
        self.show_gerbers();
        let checked = self.gerbview.slots.iter().map(|file| file.is_some()).collect();
        let defaults = GerbviewPrintoutSettings::default();
        let output = self.gerbview.mru.join(OUTPUT_FILE);
        self.gerbview.print = Some(Print { checked, mirror: defaults.mirror, black_white: defaults.base.black_white, scale: 0, custom: TextEdit::new("1.000000"), output: TextEdit::new(output.display().to_string()) });
    }

    fn scale_value(&mut self) -> f64 {
        let Some(print) = self.gerbview.print.as_mut() else { return 1.0 };
        match print.scale {
            0 => ScaleChoice::One.value(),
            1 => ScaleChoice::Fit.value(),
            _ => {
                let typed = print.custom.text.trim().replace(',', ".").parse::<f64>().ok();
                let value = typed.unwrap_or(1.0).clamp(MIN_SCALE, MAX_SCALE);
                let message = match typed {
                    None => Some("Warning: custom scale is not a number.".to_owned()),
                    Some(typed) if typed > MAX_SCALE => Some(format!("Warning: custom scale is too large.\nIt will be clamped to {MAX_SCALE:.6}.")),
                    Some(typed) if typed < MIN_SCALE => Some(format!("Warning: custom scale is too small.\nIt will be clamped to {MIN_SCALE:.6}.")),
                    Some(_) => None,
                };
                if let Some(message) = message {
                    print.custom = TextEdit::new(format!("{value:.6}"));
                    self.say(Kind::Info, "Print", message);
                }
                value
            }
        }
    }

    pub fn run_gerber_print(&mut self) {
        let value = self.scale_value();
        let Some(print) = self.gerbview.print.as_ref() else { return };
        let mut settings = GerbviewPrintoutSettings::default();
        settings.base.scale = value;
        settings.base.black_white = print.black_white;
        settings.mirror = print.mirror;
        let pages = settings.set_layer_set_from_list(&print.checked);
        if pages == 0 {
            self.say(Kind::Refusal { near: None }, "Print", "Nothing to print");
            return;
        }
        let g = &self.gerbview;
        let names: Vec<(usize, String)> = (0..g.slots.len()).filter_map(|slot| g.file_at(slot).map(|file| (slot, file.name.clone()))).collect();
        let layers: Vec<PrintLayer> = names.iter().filter_map(|(slot, name)| g.file_at(*slot).map(|file| PrintLayer { slot: *slot, file_name: name, image: &file.image })).collect();
        let plan = gerbview_print_plan(&layers, &settings, A4_PORTRAIT);
        let colors: Vec<Color4d> = (0..g.slots.len()).map(|slot| g.layer_color(slot).with_alpha(1.0)).collect();
        let pdf = plot_pdf(&layers, &plan, &colors, "Print");
        let typed = print.output.text.trim();
        let path = if typed.is_empty() { g.mru.join(OUTPUT_FILE) } else { PathBuf::from(typed) };
        match std::fs::write(&path, pdf) {
            Ok(()) => self.say(Kind::Info, "Printed", format!("{} pages in {}.", plan.len(), shown(&path))),
            Err(_) => self.say(Kind::Refusal { near: None }, "Print", "There was a problem printing."),
        }
    }
}

fn group(c: &Colors, label: &str) -> El {
    row().h(space::ROW_H).px(space::ROW_PAD).items_center().child(text(label.to_owned()).font(ty::LABEL_STRONG).color(c.ink_muted))
}

fn print_output(s: &mut State) -> &mut TextEdit {
    &mut s.gerbview.print.as_mut().expect("the card is open").output
}

fn browse_output(s: &mut State, tx: &mut Tx) {
    let Some(print) = s.gerbview.print.as_ref() else { return };
    let current = PathBuf::from(print.output.text.trim());
    let options = FileDialogOptions {
        title: "Select output file".into(),
        directory: current.parent().filter(|parent| parent.is_dir()).map(PathBuf::from),
        file_name: Some(current.file_name().map_or_else(|| OUTPUT_FILE.to_owned(), |name| name.to_string_lossy().into_owned())),
        ..FileDialogOptions::default()
    }
    .filter("PDF files", &["pdf"]);
    tx.save_file(options, |s: &mut State, result, _| {
        if let Ok(Some(path)) = result {
            if let Some(print) = s.gerbview.print.as_mut() {
                print.output.replace_text(path.to_string_lossy().into_owned());
            }
        }
    });
}

pub fn panel(s: &State) -> Option<El> {
    let print = s.gerbview.print.as_ref()?;
    let c = &s.theme.c;
    let close = icon_button(c, "gerber-print-close".into(), &glyphs::CLOSE, space::ROW_H, false).help("Close").on_press(|s: &mut State| s.gerbview.print = None);
    let title = row().h(space::CONTROL).pl(12.0).pr(4.0).items_center().child(text("Print").font(ty::LABEL_STRONG).color(c.ink)).child(spacer()).child(close);
    let slots: Vec<usize> = (0..s.gerbview.slots.len()).filter(|&slot| s.gerbview.file_at(slot).is_some()).collect();
    let layers = slots.iter().map(|&slot| {
        let name = s.gerbview.file_at(slot).map(|file| std::path::Path::new(&file.name).file_name().map_or_else(|| file.name.clone(), |n| n.to_string_lossy().into_owned())).unwrap_or_default();
        let on = print.checked.get(slot).copied().unwrap_or(false);
        row().key(format!("gerber-print-layer{slot}")).h(space::ROW_H).px(space::ROW_PAD).gap(8.0).items_center().radius(radius::ROW).hover(c.hover).press(c.pressed).cursor(Cursor::Pointer).on_press(move |s: &mut State| {
            if let Some(print) = s.gerbview.print.as_mut() {
                print.checked[slot] = !print.checked[slot];
            }
        }).child(Checkbox::new(on).label(name).on_toggle(move |s: &mut State| {
            if let Some(print) = s.gerbview.print.as_mut() {
                print.checked[slot] = !print.checked[slot];
            }
        }).build(&s.theme.kit).key(format!("gerber-print-layer{slot}-box")))
    });
    let list = crate::shell::chrome::scrolled(col().px(4.0).children(layers).max_h(space::ROW_H * LIST_ROWS));
    let all = |on: bool| {
        move |s: &mut State| {
            let loaded: Vec<bool> = s.gerbview.slots.iter().map(|file| file.is_some()).collect();
            if let Some(print) = s.gerbview.print.as_mut() {
                print.checked = loaded.iter().map(|&has| has && on).collect();
            }
        }
    };
    let select = row().px(8.0).py(4.0).gap(8.0).items_center().child(button(&s.theme.kit, "gerber-print-all", "Select all", false, all(true))).child(button(&s.theme.kit, "gerber-print-none", "Deselect all", false, all(false)));
    let mirror = row().key("gerber-print-mirror").h(space::ROW_H).px(space::ROW_PAD).gap(8.0).items_center().radius(radius::ROW).hover(c.hover).press(c.pressed).cursor(Cursor::Pointer).on_press(|s: &mut State| {
        if let Some(print) = s.gerbview.print.as_mut() {
            print.mirror = !print.mirror;
        }
    }).child(Checkbox::new(print.mirror).label("Print mirrored").on_toggle(|s: &mut State| {
        if let Some(print) = s.gerbview.print.as_mut() {
            print.mirror = !print.mirror;
        }
    }).build(&s.theme.kit).key("gerber-print-mirror-box"));
    let modes = (0..MODES.len()).map(|index| {
        row().key(format!("gerber-print-mode{index}")).h(space::ROW_H).px(space::ROW_PAD).gap(8.0).items_center().radius(radius::ROW).hover(c.hover).press(c.pressed).cursor(Cursor::Pointer).on_press(move |s: &mut State| {
            if let Some(print) = s.gerbview.print.as_mut() {
                print.black_white = index == 1;
            }
        }).child(RadioItem::new(MODES[index], print.black_white == (index == 1)).on_select(move |s: &mut State| {
            if let Some(print) = s.gerbview.print.as_mut() {
                print.black_white = index == 1;
            }
        }).build(&s.theme.kit).key(format!("gerber-print-mode{index}-box")))
    });
    let scales = (0..SCALES.len()).map(|index| {
        row().key(format!("gerber-print-scale{index}")).h(space::ROW_H).px(space::ROW_PAD).gap(8.0).items_center().radius(radius::ROW).hover(c.hover).press(c.pressed).cursor(Cursor::Pointer).on_press(move |s: &mut State| {
            if let Some(print) = s.gerbview.print.as_mut() {
                print.scale = index;
            }
        }).child(RadioItem::new(SCALES[index], print.scale == index).on_select(move |s: &mut State| {
            if let Some(print) = s.gerbview.print.as_mut() {
                print.scale = index;
            }
        }).build(&s.theme.kit).key(format!("gerber-print-scale{index}-box")))
    });
    let custom = text_input(&print.custom, ty::LABEL).color(c.ink)
        .key("gerber-print-custom")
        .label("Custom scale")
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .px(8.0)
        .py(4.0)
        .radius(radius::KEYCAP)
        .fill(c.well)
        .border(0.5, c.edge)
        .caret(c.accent, c.text_selection)
        .on_edit(|s: &mut State| &mut s.gerbview.print.as_mut().expect("the card is open").custom)
        .on_input_key(|s: &mut State, ev, _| match ev.key {
            Key::Enter => {
                s.run_gerber_print();
                true
            }
            _ => false,
        });
    let custom_row = row().h(28.0).px(12.0).gap(8.0).items_center().child(text("Scale").font(ty::LABEL).color(c.ink_muted)).child(custom);
    let output_input = text_input(&print.output, ty::LABEL).color(c.ink)
        .key("gerber-print-output")
        .label("Output file")
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .caret(c.accent, c.text_selection)
        .on_edit(print_output);
    let output_row = col().px(12.0).gap(4.0)
        .child(text("Output file").font(ty::LABEL).color(c.ink_muted))
        .child(path_field(c, "gerber-print-output", output_input, &print.output, PathKind::Save, print_output, browse_output));
    let fallback = print.output.text.trim().is_empty().then(|| {
        let file = s.gerbview.mru.join(OUTPUT_FILE);
        cut(text(shown(&file)).font(ty::LABEL).color(c.ink), file.display().to_string(), Cut::Middle).min_w(0.0).shrink()
    });
    let footer = row()
        .px(8.0)
        .pt(4.0)
        .pb(8.0)
        .gap(8.0)
        .items_center()
        .children(fallback)
        .child(spacer())
        .child(button(&s.theme.kit, "gerber-print-run", "Print", true, |s: &mut State| s.run_gerber_print()).help("Write one PDF page for each checked layer"));
    Some(
        crate::shell::chrome::panel(c).key("gerber-print").w_full().child(
            face(col(), "gerber-print-face")
                .gap(4.0)
                .child(title)
                .child(group(c, "Include Layers"))
                .child(list)
                .child(select)
                .child(group(c, "Options"))
                .child(mirror)
                .children(modes)
                .child(group(c, "Scale"))
                .children(scales)
                .children((print.scale == 2).then_some(custom_row))
                .child(output_row)
                .child(footer),
        ),
    )
}
