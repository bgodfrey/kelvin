use std::path::PathBuf;
use std::sync::Arc;

use rune::{El, FileDialogOptions, Tx, col, row, spacer, text};
use rune_kit::glyphs;

use super::load::{self, Batch, Kind};
use crate::shell::State;
use crate::shell::chrome::{Weight, button, icon_button, scrolled, surface};
use crate::shell::feedback;
use crate::theme::{space, step, text as ty};

pub(super) struct Reload {
    entries: Vec<(PathBuf, Kind)>,
    issues: Vec<(usize, String)>,
}

impl State {
    pub(super) fn reload_gerbers(&mut self) {
        if self.gerbers_loading() || self.gerbview.files.is_empty() {
            return;
        }
        let g = &mut self.gerbview;
        let reload = g.reload.get_or_insert_with(|| Reload {
            entries: g.files.iter().map(|file| {
                (PathBuf::from(&file.name), if file.excellon { Kind::Excellon } else { Kind::Gerber })
            }).collect(),
            issues: Vec::new(),
        });
        let entries = reload.entries.clone();
        if rune::is_headless() {
            self.finish_gerbers(load::reload(&entries));
        } else {
            self.read_gerbers(move || load::reload(&entries));
        }
    }

    pub(super) fn finish_gerbers(&mut self, batch: Batch) {
        let (mut files, issues, reports) = match batch {
            Batch::Open(steps) => return self.install_gerbers(steps, false),
            Batch::Reload { files, issues, reports } => (files, issues, reports),
        };
        let g = &mut self.gerbview;
        let Some(reload) = &mut g.reload else { return };
        if !issues.is_empty() {
            reload.issues = issues;
            return;
        }
        debug_assert_eq!(files.len(), g.files.len());
        for (new, old) in files.iter_mut().zip(&g.files) {
            new.visible = old.visible;
            let image = Arc::make_mut(&mut new.image);
            image.display_offset = old.image.display_offset;
            image.display_rotation = old.image.display_rotation;
        }
        g.files = files;
        g.selected = None;
        self.install_gerbers(reports.into_iter().map(load::Step::Report).collect(), true);
    }

    fn locate_gerber(&mut self, index: usize, tx: &mut Tx) {
        let Some((original, _)) = self.gerbview.reload.as_ref().and_then(|r| r.entries.get(index)) else { return };
        let original = original.clone();
        let name = original.file_name().map(|name| name.to_string_lossy().into_owned());
        let options = FileDialogOptions {
            title: format!("Locate {}", name.as_deref().unwrap_or("file")),
            file_name: name,
            directory: original.parent().filter(|p| p.is_dir()).map(PathBuf::from),
            ..FileDialogOptions::default()
        };
        tx.open_file(options, move |s: &mut State, result, _| match result {
            Ok(Some(path)) => {
                let Some(reload) = &mut s.gerbview.reload else { return };
                if let Some(entry) = reload.entries.get_mut(index).filter(|entry| entry.0 == original) {
                    entry.0 = path;
                    s.reload_gerbers();
                }
            }
            Ok(None) => {}
            Err(error) => {
                eprintln!("kelvin: {error}");
                s.say(feedback::Kind::Info, "Could not open the file picker", "Restore the file at its original path and try Reload again.");
            }
        });
    }
}

pub(super) fn notice(s: &State) -> Option<El> {
    let reload = s.gerbview.reload.as_ref()?;
    if reload.issues.is_empty() {
        return None;
    }
    let c = &s.theme.c;
    let [width, height] = s.canvases[super::GERBER].viewport().map(|v| v as f32);
    let heading = row().items_center().h(space::HEADER_H)
        .child(text("Reload failed").font(ty::BODY_STRONG).color(c.ink))
        .child(spacer())
        .child(icon_button(c, "gerber-reload-close".into(), &glyphs::CLOSE, space::ICON_BUTTON, false)
            .help("Cancel reload").on_press(|s: &mut State| s.gerbview.reload = None));
    let rows = reload.issues.iter().map(|&(index, ref cause)| {
        let path = &reload.entries[index].0;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        row().h(space::ROW_H).gap(step::S2).items_center()
            .child(crate::shell::chrome::Cut::Tail.text(name.to_string()).font(ty::MONO).color(c.ink).grow(1.0).min_w(0.0).help(cause.clone()))
            .child(button(&s.theme.kit, format!("gerber-locate-{index}"), "Locate…", Weight::Secondary)
                .label(format!("Locate {name}. {cause}")).disabled(s.gerbers_loading()).on_press_tx(move |s: &mut State, tx| s.locate_gerber(index, tx)))
    });
    let list = scrolled(col().children(rows).max_h((height / 3.0).max(space::ROW_H)));
    let top = crate::shell::frame::CANVAS_TOP - crate::shell::frame::BAR_H;
    Some(surface(c).key("gerber-reload-issues").pin(None, Some(top), Some(space::EDGE), None)
        .w((width - space::EDGE * 2.0).clamp(0.0, 360.0)).px(step::S3).pb(step::S2)
        .child(heading)
        .child(text("The previous layers are still visible.").font(ty::LABEL).color(c.ink_muted).pb(step::S2))
        .child(list))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_layer_keeps_the_whole_plot_until_its_replacement_loads() {
        let dir = crate::test_ref::scratch("reload");
        let (a, b, moved) = (dir.join("top.gbr"), dir.join("bottom.gbr"), dir.join("new.gbr"));
        let plot = "%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,1.0*%\nD10*\nX1000000Y0D03*\nM02*\n";
        std::fs::write(&a, plot).unwrap();
        std::fs::write(&b, plot).unwrap();
        let mut s = State::blank();
        s.install_gerbers(load::open_files(&[a.clone(), b.clone()], 2), true);
        s.gerbview.slots.swap(0, 1);
        s.gerbview.files[0].visible = false;
        let old = s.gerbview.files[0].image.clone();
        std::fs::write(&a, plot.replace("X1000000", "X2000000")).unwrap();
        std::fs::rename(&b, &moved).unwrap();
        s.reload_gerbers();
        if let Some(receiver) = s.gerbview.loading.take() {
            s.finish_gerbers(receiver.recv().unwrap());
        }
        assert_eq!(s.gerbview.loaded(), 2);
        assert!(Arc::ptr_eq(&old, &s.gerbview.files[0].image));
        let pending = s.gerbview.reload.as_mut().unwrap();
        assert_eq!(pending.issues.iter().map(|i| i.0).collect::<Vec<_>>(), [1]);
        pending.entries[1].0 = moved.clone();
        let batch = load::reload(&pending.entries);
        s.finish_gerbers(batch);
        assert_eq!(s.gerbview.file_at(0).unwrap().name, moved.to_string_lossy());
        let top = s.gerbview.file_at(1).unwrap();
        assert!(!top.visible);
        assert!(matches!(top.image.items[0].shape, kelvin_engine::gerber::Shape::Flash { position } if position.x == 200_000));
        kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
    }
}
