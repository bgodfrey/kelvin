// Port of KiCad 10.0.8 eeschema/tools/simulator_control.cpp (ExportPlotAsPNG, ExportPlotAsCSV, ExportPlotToClipboard, ExportPlotToSchematic).

use std::path::PathBuf;

use rune::{ClipboardContent, ClipboardImage, FileDialogOptions, Tx};
use serde_json::json;

use super::{TITLE, image};
use crate::shell::State;
use crate::shell::feedback::Kind;

impl State {
    pub(crate) fn simulator_plot_png(&self) -> Option<Vec<u8>> {
        let simulator = self.simulator.as_ref()?;
        let run = simulator.run.as_ref().filter(|run| !run.traces.is_empty())?;
        Some(image::png(&self.theme.c, run, simulator.shown_look(), &simulator.cursors))
    }

    fn export_directory(&self) -> Option<PathBuf> {
        self.engine.as_ref().and_then(|engine| engine.project.as_ref()).and_then(|project| project.path.parent().map(PathBuf::from))
    }

    pub fn simulator_export_png(&mut self, tx: &mut Tx) {
        let Some(png) = self.simulator_plot_png() else { return };
        let options = FileDialogOptions { title: "Save Plot as Image".into(), directory: self.export_directory(), file_name: Some("plot.png".into()), ..Default::default() }.filter("PNG files", &["png"]);
        tx.save_file(options, move |s: &mut State, result, _| {
            if let Ok(Some(path)) = result {
                let path = if path.extension().is_none() { path.with_extension("png") } else { path };
                match std::fs::write(&path, &png) {
                    Ok(()) => s.say(Kind::Info, TITLE, format!("The plot is saved as {}.", path.display())),
                    Err(error) => s.say(Kind::Refusal { near: None }, TITLE, format!("Cannot write {}: {error}", path.display())),
                }
            }
        });
    }

    pub fn simulator_export_csv(&mut self, tx: &mut Tx) {
        let Some(csv) = self.simulator.as_ref().and_then(|simulator| simulator.run.as_ref()).and_then(|run| run.csv.clone()) else { return };
        let options = FileDialogOptions { title: "Save Plot Data".into(), directory: self.export_directory(), file_name: Some("plot.csv".into()), ..Default::default() }.filter("CSV files", &["csv"]);
        tx.save_file(options, move |s: &mut State, result, _| {
            if let Ok(Some(path)) = result {
                let path = if path.extension().is_none() { path.with_extension("csv") } else { path };
                match std::fs::write(&path, &csv) {
                    Ok(()) => s.say(Kind::Info, TITLE, format!("The plot data is saved as {}.", path.display())),
                    Err(error) => s.say(Kind::Refusal { near: None }, TITLE, format!("Cannot write {}: {error}", path.display())),
                }
            }
        });
    }

    pub fn simulator_export_clipboard(&mut self, tx: &mut Tx) {
        let Some(png) = self.simulator_plot_png() else { return };
        match ClipboardImage::from_png(png) {
            Some(picture) => {
                tx.copy_rich(ClipboardContent::default().with_image(picture));
                self.say(Kind::Info, TITLE, "The plot image is on the clipboard.");
            }
            None => self.say(Kind::Refusal { near: None }, TITLE, "The image could not be copied to the clipboard."),
        }
    }

    pub fn simulator_export_schematic(&mut self) {
        let Some(png) = self.simulator_plot_png() else { return };
        let (Some(document), Some(canvas)) = (crate::shell::palette::form::sheet_of(self).0, self.simulator.as_ref().map(|_| self.canvases.get(crate::shell::SHEET))) else { return };
        let at = canvas.map_or_else(|| json!([0, 0]), |canvas| json!([canvas.center[0].round() as i64, canvas.center[1].round() as i64]));
        self.engine_call(kelvin_engine::core::Call { command: "clipboard.paste".into(), args: json!({ "document": document, "text": image::image_item(&png), "at": at }) });
        let added: std::collections::HashSet<_> = std::mem::take(&mut self.last_added).into_iter().collect();
        if !added.is_empty() {
            self.set_selection(added);
        }
        self.say(Kind::HiddenEdit { undo: true }, TITLE, "The plot image is in the schematic.");
    }
}
