// Port of KiCad 10.0.8 gerbview/tools/gerbview_control.cpp (ExportToPcbnew), gerbview/dialogs/dialog_map_gerber_layers_to_pcb.cpp and gerbview/dialogs/dialog_select_one_pcb_layer.cpp.

use super::GERBER_DRAWLAYERS_COUNT;
use kelvin_engine::atomic_file;
use kelvin_engine::gerber::{self, ExportLayer, UNDEFINED_LAYER, UNSELECTED_LAYER};
use kelvin_engine::pcb::layer::{B_CU, F_CU, F_FAB, F_MASK, PcbLayerId, copper_stack};
use kelvin_engine::settings::gerbview_settings::{GerbviewSettings, new_gerbview_settings};

use crate::shell::palette::form_export;
use rune::{Color, Cursor, El, col, row, spacer, text};
use rune_kit::glyphs;

use super::super::chrome::{Cut, face, icon_button};
use super::super::{State, icons};
use crate::dialogs::{app_settings, save_app_settings};
use crate::theme::{radius, space, text as ty};
use crate::shell::feedback::Kind;

const NAMELESS_PROJECT: &str = "noname";
const MAX_COPPER: i32 = 32;

pub struct Export {
    pub mapping: Vec<i32>,
    pub picking: Option<usize>,
    pub known: Option<(Vec<i32>, usize)>,
}

fn label(layer: i32) -> String {
    match layer {
        UNSELECTED_LAYER => "Do not export".into(),
        UNDEFINED_LAYER => "Hole data".into(),
        _ => PcbLayerId(layer).name(),
    }
}

fn choices(copper: i32) -> Vec<i32> {
    let mut list: Vec<i32> = copper_stack(copper).into_iter().map(|l| l.0).collect();
    list.extend((F_MASK.0..=F_FAB.0).step_by(2));
    list.push(UNDEFINED_LAYER);
    list.push(UNSELECTED_LAYER);
    list
}

fn normalized(copper: i32) -> i32 {
    (copper + (copper & 1)).clamp(2, MAX_COPPER)
}

fn copper_ordinal(layer: i32) -> i32 {
    match PcbLayerId(layer) {
        F_CU => 0,
        B_CU => MAX_COPPER - 1,
        _ => (layer - B_CU.0) / 2,
    }
}

impl super::Gerbview {
    pub(super) fn store_layer_map(&mut self) -> bool {
        let Some(export) = self.export.as_ref() else { return false };
        let mut layers = vec![UNSELECTED_LAYER; GERBER_DRAWLAYERS_COUNT];
        layers[..export.mapping.len()].copy_from_slice(&export.mapping);
        self.stored_map = Some((self.export_copper, layers));
        true
    }

    pub(super) fn get_layer_map(&mut self) -> bool {
        let (Some(export), Some((copper, layers))) = (self.export.as_mut(), self.stored_map.as_ref()) else { return false };
        self.export_copper = normalized(*copper);
        for (slot, layer) in export.mapping.iter_mut().zip(layers) {
            *slot = *layer;
        }
        export.picking = None;
        true
    }
}

impl State {
    fn active_count(&self) -> usize {
        self.gerbview.slots.iter().take_while(|f| f.is_some()).count()
    }

    pub fn open_export(&mut self) {
        if self.gerbview.loaded() == 0 {
            self.say(Kind::Refusal { near: None }, "Export to PCB Editor", "None of the Gerber layers contain any data");
            return;
        }
        let count = self.active_count();
        let g = &self.gerbview;
        let named: Vec<(&str, &gerber::GerberImage)> = g.slots[..count].iter().flatten().map(|&f| (g.files[f].name.as_str(), &*g.files[f].image)).collect();
        let (mapping, known) = gerber::find_known_gerbers_loaded(&named);
        self.gerbview.export_copper = normalized(self.gerbview.export_copper);
        if self.gerbview.stored_map.is_none() {
            let settings = app_settings(new_gerbview_settings);
            if !settings.gerber_to_pcb_layers.is_empty() {
                self.gerbview.stored_map = Some((settings.gerber_to_pcb_copperlayers_count, settings.gerber_to_pcb_layers));
            }
        }
        self.gerbview.export = Some(Export { mapping: vec![UNSELECTED_LAYER; count], picking: None, known: (known > 0).then_some((mapping, known)) });
    }

    pub(super) fn store_choice(&mut self) {
        if !self.gerbview.store_layer_map() {
            return;
        }
        if let Some((copper, layers)) = self.gerbview.stored_map.clone() {
            let mut settings: GerbviewSettings = app_settings(new_gerbview_settings);
            settings.gerber_to_pcb_layers = layers;
            settings.gerber_to_pcb_copperlayers_count = copper;
            save_app_settings(new_gerbview_settings, &settings);
        }
    }

    pub(super) fn assign_known(&mut self) {
        let Some(export) = self.gerbview.export.as_mut() else { return };
        let Some((mapping, _)) = export.known.take() else { return };
        self.gerbview.export_copper = gerber::export_copper_layer_count(&mapping).min(MAX_COPPER);
        export.mapping = mapping;
    }

    fn output_path(&self) -> std::path::PathBuf {
        self.gerbview.mru.join(format!("{NAMELESS_PROJECT}.kicad_pcb"))
    }

    pub(super) fn run_export(&mut self) {
        let Some(export) = self.gerbview.export.as_ref() else { return };
        let copper = normalized(self.gerbview.export_copper);
        let inner_max = export.mapping.iter().copied().filter(|&l| PcbLayerId(l).is_copper() && l != F_CU.0 && l != B_CU.0).max().unwrap_or(0);
        if copper_ordinal(inner_max) > copper - 2 {
            self.say(Kind::Refusal { near: None }, "Export to PCB Editor", "Exported board does not have enough copper layers to handle selected inner layers");
            return;
        }
        let g = &self.gerbview;
        let images: Vec<_> = g.slots[..export.mapping.len()]
            .iter()
            .zip(&export.mapping)
            .filter_map(|(file, &pcb_layer)| file.map(|f| (g.files[f].image.clone(), g.files[f].excellon, pcb_layer)))
            .collect();
        let path = self.output_path();
        let target = path.clone();
        let convert = move || {
            let layers: Vec<ExportLayer> = images.iter().map(|(image, excellon, pcb_layer)| ExportLayer { image, excellon: *excellon, pcb_layer: *pcb_layer }).collect();
            atomic_file::write(&target, gerber::export_pcb(&layers, copper).as_bytes())
        };
        let refused = form_export::off_the_frame(self, "Export to PCB Editor", path.clone(), convert, move |s, written| match written {
            Ok(()) => {
                s.gerbview.export = None;
                s.say(Kind::Info, "Exported to PCB Editor", path.display().to_string());
            }
            Err(error) => s.say(Kind::Refusal { near: None }, "Export to PCB Editor", format!("'{}' could not be written: {error}. Choose another folder.", path.display())),
        });
        if let Err(refusal) = refused {
            self.say(Kind::Refusal { near: None }, "Export to PCB Editor", refusal);
        }
    }
}

pub(super) fn button(k: &rune_kit::Kit, key: &str, label: &str, primary: bool, on_press: impl Fn(&mut State) + 'static) -> El {
    crate::shell::chrome::button(k, key, label, crate::shell::chrome::Weight::of(primary)).on_press(on_press)
}

fn layer_row(s: &State, index: usize, layer: i32) -> El {
    let c = &s.theme.c;
    let name = s.gerbview.name(index);
    let exported = layer != UNSELECTED_LAYER;
    row().key(format!("gerber-export-row{index}"))
        .h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .help(format!("Select Layer: \"{name}\""))
        .on_press(move |s: &mut State| {
            if let Some(export) = s.gerbview.export.as_mut() {
                export.picking = Some(index);
            }
        })
        .child(Cut::Middle.text(name.clone()).font(ty::LABEL).color(c.ink_muted).min_w(0.0).shrink())
        .child(spacer())
        .child(text(label(layer)).font(ty::LABEL_STRONG).color(if exported { c.accent } else { c.ink_muted }))
}

fn choice_row(s: &State, index: usize, layer: i32, current: bool) -> El {
    let c = &s.theme.c;
    row().key(format!("gerber-export-choice{layer}"))
        .h(space::ROW_H)
        .px(space::ROW_PAD)
        .items_center()
        .radius(radius::ROW)
        .fill(if current { c.accent_wash } else { Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State| {
            if let Some(export) = s.gerbview.export.as_mut() {
                export.mapping[index] = layer;
                export.picking = None;
            }
        })
        .child(text(label(layer)).font(if current { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink))
}

fn copper_row(s: &State) -> El {
    let c = &s.theme.c;
    let copper = s.gerbview.export_copper;
    let step = |key: &str, glyph, delta: i32| {
        icon_button(c, key.into(), glyph, 24.0, false).on_press(move |s: &mut State| s.gerbview.export_copper = normalized(s.gerbview.export_copper + delta))
    };
    row().h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(4.0)
        .items_center()
        .child(text("Copper layers").font(ty::LABEL).color(c.ink_muted))
        .child(spacer())
        .child(step("gerber-export-fewer", &icons::PANEL_HIDE, -2))
        .child(text(copper.to_string()).font(ty::FIGURE).color(c.ink).w(28.0).center())
        .child(step("gerber-export-more", &icons::PLUS, 2))
}

pub fn panel(s: &State, room: f32) -> Option<El> {
    let export = s.gerbview.export.as_ref()?;
    let c = &s.theme.c;
    let close = icon_button(c, "gerber-export-close".into(), &glyphs::CLOSE, space::ROW_H, false).help("Cancel").on_press(|s: &mut State| s.gerbview.export = None);
    let title = row().h(space::CONTROL).pl(12.0).pr(4.0).items_center().child(text("Export to PCB Editor").font(ty::LABEL_STRONG).color(c.ink)).child(spacer()).child(close);
    let rows: Vec<El> = match export.picking {
        Some(index) => choices(s.gerbview.export_copper).into_iter().map(|layer| choice_row(s, index, layer, export.mapping[index] == layer)).collect(),
        None => export.mapping.iter().enumerate().map(|(i, &layer)| layer_row(s, i, layer)).collect(),
    };
    let fixed = space::CONTROL * 2.0 + space::ROW_H * 5.0;
    let list = crate::shell::chrome::scrolled(col().px(4.0).children(rows).max_h((room - fixed).max(space::ROW_H * 3.0)));
    let question = export.known.as_ref().map(|(_, known)| {
        col().mx(8.0).px(8.0).py(8.0).gap(8.0).radius(radius::ROW).fill(c.accent_wash).child(text(format!("Gerbers with known layers: {known}")).font(ty::LABEL_STRONG).color(c.ink)).child(
            row().gap(8.0).items_center().child(text("Assign to matching PCB layers?").font(ty::LABEL).color(c.ink_muted)).child(spacer()).child(button(&s.theme.kit, "gerber-export-assign", "Assign", true, |s: &mut State| s.assign_known())),
        )
    });
    let stored_row = row().px(8.0).pt(4.0).gap(8.0).items_center()
        .child(button(&s.theme.kit, "gerber-export-store", "Store choice", false, |s: &mut State| s.store_choice()).help("Keep this layer choice for the next export"))
        .children(s.gerbview.stored_map.is_some().then(|| {
            button(&s.theme.kit, "gerber-export-get", "Get stored choice", false, |s: &mut State| {
                s.gerbview.get_layer_map();
            })
            .help("Use the layer choice that was stored")
        }));
    let file = s.output_path();
    let replace = file.exists();
    let file_name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let footer = row().px(8.0).pt(4.0).pb(8.0).gap(8.0).items_center()
        .child(text(file.display().to_string()).font(ty::LABEL).color(c.ink).truncate().help_when_truncated(file.display().to_string()).min_w(0.0).shrink())
        .child(spacer())
        .child(button(&s.theme.kit, "gerber-export-reset", "Reset", false, |s: &mut State| {
            if let Some(export) = s.gerbview.export.as_mut() {
                export.mapping.iter_mut().for_each(|l| *l = UNSELECTED_LAYER);
                export.picking = None;
            }
        }))
        .child(button(&s.theme.kit, "gerber-export-run", if replace { "Replace" } else { "Export" }, true, |s: &mut State| s.run_export()).help(if replace { format!("{file_name} exists. Export replaces it.") } else { format!("Write {file_name}") }));
    Some(
        crate::shell::chrome::panel(c)
            .key("gerber-export")
            .w_full()
            .child(face(col(), "gerber-export-face").gap(4.0).child(title).children(question).child(copper_row(s)).child(list).child(stored_row).child(footer)),
    )
}

pub fn stored_choice_scene(s: &mut State) {
    s.open_export();
    s.assign_known();
    s.store_choice();
    if let Some(export) = s.gerbview.export.as_mut() {
        export.mapping.iter_mut().for_each(|layer| *layer = UNSELECTED_LAYER);
    }
    s.gerbview.get_layer_map();
}
