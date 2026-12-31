use super::view::button;
use super::*;
use crate::shell::{feedback::Kind, palette::form_export};
use crate::theme::{space, text as ty};
use rune::{El, col, row, spacer, text};

fn export(s: &mut State, tx: &mut Tx, package: bool) {
    let Some(p) = s.product.as_mut() else { return };
    if p.dirty()
        || p.recovery
        || s.workspace.parked().any(|tab| {
            tab.doc.dirty
                && tab.engine.as_ref().and_then(|e| e.design().board.as_ref()).is_some_and(|(path, _)| p.loaded.boards.values().any(|b| b.file == *path))
        })
    {
        p.error = "Save the assembly and its boards before exporting.".into();
        return;
    }
    let units = p.units;
    let file = p.path.clone();
    let title = if package { "Box-build package" } else { "Assembly guide" };
    let options = FileDialogOptions {
        title: if package { "Save box-build package" } else { "Name a new guide folder" }.into(),
        directory: Some(p.loaded.dir.clone()),
        file_name: Some(format!("{} {}", p.loaded.assembly.name.replace(['/', '\\', ':'], "-"), if package { "box-build.zip" } else { "guide" })),
        ..Default::default()
    };
    let options = if package { options.filter("ZIP archive", &["zip"]) } else { options };
    tx.save_file(options, move |s: &mut State, result, _| {
        let Ok(Some(path)) = result else { return };
        let output = path.clone();
        let input = file.clone();
        let work = move || kelvin_ax::assembly_guide::export(&input, &[], &output, units, package, false, false);
        let location = path.display().to_string();
        if let Err(error) = form_export::off_the_frame(s, title, path, work, move |s, result| match result {
            Ok(_) => s.say(Kind::Saved, title, location),
            Err(message) => s.say(Kind::SaveFailed, title, message),
        }) {
            s.say(Kind::SaveFailed, title, error);
        }
    });
}

pub(super) fn view(s: &State, p: &Product) -> El {
    let c = &s.theme.c;
    let mut list = col().w_full().px(space::DIALOG_PAD).gap(space::ROW_PAD);
    list = list.child(
        row()
            .items_center()
            .child(text("Parts list").font(ty::BODY_STRONG).color(c.ink))
            .child(spacer())
            .child(text("Units").font(ty::LABEL).color(c.ink_muted))
            .child(button(s, "−", |s, _| {
                if let Some(p) = s.product.as_mut() {
                    p.units = p.units.saturating_sub(1).max(1);
                }
            }))
            .child(text(p.units.to_string()).font(ty::FIGURE).color(c.ink))
            .child(button(s, "+", |s, _| {
                if let Some(p) = s.product.as_mut() {
                    p.units = p.units.saturating_add(1).min(9999);
                }
            })),
    );
    let cells = |values: [String; 4], header: bool| {
        let mut line = row().w_full().items_center().gap(space::ROW_PAD).py(crate::theme::step::S1).border_sides([0., 0., 0.5, 0.], c.rule);
        for (i, value) in values.into_iter().enumerate() {
            let missing = value == "Missing";
            let cell = text(value)
                .wrap()
                .font(if header {
                    ty::LABEL_STRONG
                } else if i == 3 {
                    ty::FIGURE
                } else {
                    ty::LABEL
                })
                .color(if missing {
                    c.warning
                } else if header {
                    c.ink_muted
                } else {
                    c.ink
                });
            line = line.child(if i == 3 { cell.w(space::HEADER_H) } else { cell.w(0.).grow(1.).min_w(0.) });
        }
        line
    };
    let rows = bom::rows(&p.loaded, p.units);
    let boards = p.loaded.assembly.boards.len();
    let missing = rows.iter().skip(boards).filter(|r| r.number.is_empty()).count();
    let quiet = missing * 2 > rows.len() - boards;
    if quiet {
        let message = if missing == 1 { "1 part has no maker number".into() } else { format!("{missing} parts have no maker number") };
        list = list.child(text(message).font(ty::LABEL).color(c.ink_muted));
    }
    list = list.child(cells(["Part", "Maker number", "Used on", "Qty"].map(str::to_owned), true));
    for (i, item) in rows.into_iter().enumerate() {
        let number = if i < boards || quiet && item.number.is_empty() {
            String::new()
        } else if item.number.is_empty() {
            "Missing".into()
        } else {
            format!("{} {}", item.maker, item.number)
        };
        list = list.child(cells([item.name, number, item.used.join(", "), item.total.to_string()], false));
    }
    let blocked = if p.dirty() || p.recovery {
        Some("Save the assembly and its boards before export.")
    } else if !p.report.findings.is_empty() {
        Some("Review wiring and fit findings before building.")
    } else {
        None
    };
    if let Some(reason) = blocked {
        list = list.child(text(reason).font(ty::LABEL).color(c.ink_muted).wrap());
    }
    for (label, detail, package) in
        [("Assembly guide", "Illustrated PDF and HTML in a new folder", false), ("Box-build package", "ZIP with board files, parts and instructions", true)]
    {
        let action = button(s, label, move |s, tx| export(s, tx, package)).fill(c.raised).border(0.5, c.edge);
        list = list.child(
            row()
                .gap(space::ROW_PAD)
                .items_center()
                .child(if p.dirty() || p.recovery { crate::shell::chrome::disabled_with(action, blocked) } else { action })
                .child(text(detail).font(ty::LABEL).color(c.ink_muted).wrap().min_w(0.).shrink()),
        );
    }
    crate::shell::chrome::scrolled(col().w_full().min_h(0.).shrink()).child(list)
}
