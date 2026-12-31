// Port of KiCad 10.0.8 eeschema/dialogs/dialog_database_lib_settings_base.cpp: the Connection, Libraries and Caching groups in Kelvin's look.

use rune::{El, TextEdit, col, row, text};
use rune_kit::{SegmentedControl, TextInput};

use super::{DatabaseSettingsDialog, TITLE, dialog as settings};
use crate::shell::State;
use crate::shell::chrome::{self, Weight};
use crate::shell::dialog_shell::{Body, Footer, Primary, Spec, Width, dialog};
use crate::shell::{explain, parts};
use crate::theme::{Colors, size, space, step, text as ty};

const WIDTH: f32 = 560.0;

fn line(c: &Colors, label: &'static str, control: El) -> El {
    let label = text(label).font(ty::LABEL).color(c.ink_muted).w(size::COLUMN_L);
    parts::field_row(label, control.grow(1.0).min_w(0.0), false).gap(space::ROW_PAD).min_h(space::ROW_H)
}

fn connection(d: &DatabaseSettingsDialog, c: &Colors) -> El {
    let mode = SegmentedControl::new(&["DSN", "Connection string"], Some(usize::from(d.by_string)))
        .label("Connection method")
        .fit()
        .on_pick(|s: &mut State, at, _| settings(s).select_mode(at == 1))
        .build(&d.kit)
        .key("database-method");
    let input = |key: &'static str, label: &'static str, edit: &TextEdit, access: fn(&mut DatabaseSettingsDialog) -> &mut TextEdit| {
        TextInput::new(edit)
            .width(None)
            .label(label)
            .text_style(ty::LABEL)
            .height(space::FIELD_H)
            .on_edit(move |s: &mut State| access(settings(s)))
            .on_change(|s: &mut State, _| settings(s).edited())
            .on_submit(|s: &mut State, _| s.database_settings_allow_and_test())
            .build(&d.kit)
            .key(key)
    };
    let fields = col().gap(step::HALF).child(parts::section_heading(c, "Connection")).child(line(c, "Use", row().child(mode)));
    let fields = if d.by_string {
        let string = input("database-string", "Connection string", &d.connection_string, |d| &mut d.connection_string);
        let reveal = chrome::button(&d.kit, "database-reveal", if d.connection_string.is_revealed() { "Hide" } else { "Show" }, Weight::Secondary).on_press(|s: &mut State| {
            let d = settings(s);
            d.connection_string.set_revealed(!d.connection_string.is_revealed());
        });
        fields.child(line(c, "Connection string", row().gap(space::ROW_PAD).items_center().child(string.grow(1.0).min_w(0.0)).child(reveal)))
    } else {
        fields
            .child(line(c, "DSN", input("database-dsn", "DSN", &d.dsn, |d| &mut d.dsn)))
            .child(line(c, "Username", input("database-user", "Username", &d.username, |d| &mut d.username)))
            .child(line(c, "Password", input("database-password", "Password", &d.password, |d| &mut d.password)))
    };
    let test = chrome::button_if(&d.kit, "database-test", "Test connection", Weight::Secondary, d.has_potentially_valid_config()).on_press(State::database_settings_allow_and_test);
    let status = d.load_error.as_ref().unwrap_or(&d.connection_status);
    let failed = d.details.is_some();
    let result = row().gap(space::BUTTON_GAP).items_center().pt(step::S1)
        .child(test)
        .child(text(status).font(ty::LABEL).color(if failed { c.ink } else { c.ink_muted }).wrap_anywhere().min_w(0.0).grow(1.0).key("database-connection-status"))
        .children(d.details.as_deref().map(|raw| explain::details(raw, c)));
    let recovery = (failed && d.load_error.is_none() && !d.by_string).then(|| {
        row().child(chrome::button(&d.kit, "database-switch", "Switch to connection string", Weight::Secondary).on_press_tx(|s: &mut State, tx| {
            settings(s).select_mode(true);
            tx.focus_when_shown("database-string", true);
        }))
    });
    fields.child(result).children(recovery)
}

pub fn view(s: &State, d: &DatabaseSettingsDialog, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let libraries = col().gap(step::S1).child(parts::section_heading(c, "Libraries")).child(
        row().gap(space::BUTTON_GAP)
            .items_center()
            .child(chrome::button(&d.kit, "database-reload", "Reload configuration", Weight::Secondary).on_press(State::database_settings_reload))
            .child(text(&d.libraries_status).font(ty::LABEL).color(c.ink_muted).grow(1.0).min_w(0.0).wrap().key("database-libraries-status")),
    );
    let caching = col()
        .child(parts::section_heading(c, "Caching"))
        .child(line(c, "Cache size", text(format!("{} entries", d.cache.max_size)).font(ty::FIGURE).color(c.ink)))
        .child(line(c, "Cache timeout", text(format!("{} seconds", d.cache.max_age)).font(ty::FIGURE).color(c.ink)));
    let content = col().w_full().gap(step::S3).px(space::DIALOG_PAD).py(step::S2).child(connection(d, c)).child(libraries).child(caching);
    let spec = Spec {
        key: "database-settings",
        scrim: "database-settings-scrim",
        content: "database-settings-content",
        subject: d.path.file_name().map(|name| name.to_string_lossy().into_owned()),
        width: Width::Fixed(WIDTH),
        ..crate::dialogs::sheet_spec(TITLE, State::close_database_settings)
    };
    let footer = Footer::Actions {
        summary: Some("Testing leaves the library file unchanged.".to_owned()),
        error: false,
        extra: Vec::new(),
        cancel: None,
        primary: Primary::Ready { key: "database-close".to_owned(), label: "Close".to_owned(), press: State::close_database_settings },
    };
    dialog(s, window, spec, Body::Scroll(content), footer)
}
