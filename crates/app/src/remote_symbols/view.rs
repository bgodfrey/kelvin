// Port of KiCad 10.0.8 eeschema/dialogs/dialog_remote_symbol_config.cpp (the controls of the constructor), arranged for the task: add a provider by its address, act on the row of a provider, say where the libraries go.

use rune::{Cursor, El, col, el, row, spacer, text};
use rune_kit::{SegmentedControl, TextInput};

use super::{RemoteSymbols, TITLE, signed_in, status_of, title_of};
use crate::shell::State;
use crate::shell::chrome::{self, RowState, Weight, group_label};
use crate::shell::parts;
use crate::shell::dialog_shell::{self, Action, Body, Footer, Primary, Spec, Width};
use crate::theme::{Colors, motion, radius, size, space, step, text as ty};

const WIDTH: f32 = 580.0;
const LIST_H: f32 = 300.0;

fn dialog(s: &mut State) -> &mut RemoteSymbols {
    s.remote_symbols.as_mut().expect("open")
}

fn line(c: &Colors, label: &str, control: El) -> El {
    let label = text(label.to_owned()).font(ty::LABEL).color(c.ink_muted).w(size::COLUMN_M);
    parts::field_row(label, control.grow(1.0).min_w(0.0), false).gap(space::ROW_PAD).min_h(space::ROW_H).px(space::DIALOG_PAD)
}

fn unsaid(shown_at_the_field: &Option<String>, reason: &str) -> String {
    if shown_at_the_field.is_some() { String::new() } else { reason.to_owned() }
}

fn message(c: &Colors, error: Option<&str>, hint: &str) -> El {
    let (value, color) = error.map_or((hint, c.ink_muted), |error| (error, c.error));
    row().pl(space::DIALOG_PAD + size::COLUMN_M + space::ROW_PAD).pr(space::DIALOG_PAD).pb(step::S1).child(text(value.to_owned()).font(ty::LABEL).color(color).min_w(0.0).grow(1.0).wrap_anywhere())
}

fn small(p: &RemoteSymbols, label: &'static str, key: &'static str, enabled: bool, on: fn(&mut State)) -> El {
    chrome::button_if(&p.kit, key, label, Weight::Secondary, enabled).on_press(on)
}

fn provider_row(p: &RemoteSymbols, c: &Colors, at: usize) -> El {
    let entry = &p.settings.providers[at];
    let selected = p.selected == Some(at);
    let status = status_of(entry);
    let title = title_of(entry);
    let chip = row()
        .self_start()
        .radius(radius::ROW)
        .px(step::S1H)
        .py(step::HALF)
        .fill(c.well)
        .child(text(status.clone()).font(ty::MICRO).color(if signed_in(entry) { c.ink } else { c.ink_muted }).min_w(0.0).shrink().truncate().help_when_truncated(status.clone()));
    let head = row()
        .key(format!("remote-provider-{at}"))
        .padding(space::ROW_PAD)
        .gap(space::ROW_PAD)
        .radius(radius::ROW)
        .children((p.hovered == Some(at)).then(|| {
            el().key("glide").matched("provider-hover").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(radius::ROW).fill(c.hover).motion(motion::FAST)
        }))
        .on_hover_change(move |s: &mut State, inside, _| {
            if let Some(p) = &mut s.remote_symbols
                && (inside || p.hovered == Some(at))
            {
                p.hovered = inside.then_some(at);
            }
        })
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .role("button")
        .focusable(true)
        .disabled(p.busy() && !selected)
        .expanded(selected)
        .label(format!("{title}, {status}"))
        .on_press(move |s: &mut State| s.remote_symbols_select(at))
        .child(chrome::disclosure(c, selected).mt(step::HALF))
        .child(
            col().grow(1.0).min_w(0.0).gap(step::HALF)
                .child(text(title.clone()).font(if selected { ty::BODY_MEDIUM } else { ty::BODY }).color(c.ink).truncate().help_when_truncated(title))
                .child(chip)
                .child(text(entry.metadata_url.clone()).font(ty::LABEL).color(c.ink_muted).truncate().help_when_truncated(entry.metadata_url.clone())),
        );
    let provider = col().key(format!("remote-row-{at}")).radius(radius::ROW).child(head);
    if !selected {
        return provider;
    }
    let name = TextInput::new(&p.name)
        .width(None)
        .label("Name")
        .placeholder("Name shown in the list")
        .text_style(ty::LABEL)
        .height(space::FIELD_H)
        .on_edit(|s: &mut State| &mut dialog(s).name)
        .on_change(|s: &mut State, _| s.remote_symbols_name_edited())
        .build(&p.kit)
        .key("remote-name");
    let notice = p.row_notice.clone().map(|(value, error)| row().px(space::ROW_PAD).pb(step::S1H).child(text(value).font(ty::LABEL).color(if error { c.error } else { c.ink_muted }).grow(1.0).min_w(0.0).wrap_anywhere()));
    let actions = row()
        .px(space::ROW_PAD)
        .pb(space::ROW_PAD)
        .gap(space::BUTTON_GAP)
        .items_center()
        .child(small(p, if p.refreshing { "Refreshing…" } else { "Refresh details" }, "remote-refresh", !p.busy(), |s| s.remote_symbols_refresh()))
        .child(if signed_in(entry) {
            small(p, "Sign out", "remote-sign-out", !p.busy(), |s| s.remote_symbols_sign_out())
        } else {
            small(p, if p.signing_in { "Signing in…" } else { "Sign in" }, "remote-sign-in", !p.busy(), |s| s.remote_symbols_sign_in())
        })
        .child(spacer())
        .child(small(p, "Remove provider", "remote-remove", !p.busy(), |s| s.remote_symbols_remove()));
    let named = parts::field_row(text("Name").font(ty::LABEL).color(c.ink_muted), name.grow(1.0).min_w(0.0), false).px(space::ROW_PAD).pb(step::S2);
    chrome::row_state(provider, c, RowState::Selected).child(named).children(notice).child(actions)
}

fn providers(p: &RemoteSymbols, c: &Colors) -> El {
    let mut list = chrome::scrolled(col().key("remote-provider-rows").px(space::ROW_PAD).max_h(LIST_H)).border_sides([0.5, 0.0, 0.5, 0.0], c.rule);
    for at in 0..p.settings.providers.len() {
        list = list.child(provider_row(p, c, at));
    }
    if p.settings.providers.is_empty() {
        list = list.child(col().px(space::ROW_PAD).py(step::S4).gap(step::S1).child(text("No providers yet").font(ty::LABEL_STRONG).color(c.ink)).child(text("Enter the address published by your provider.").font(ty::LABEL).color(c.ink_muted).wrap()));
    }
    list
}

fn adding(p: &RemoteSymbols, c: &Colors) -> El {
    let address = TextInput::new(&p.address)
        .width(None)
        .label("Provider address")
        .placeholder("Provider address, for example https://parts.example.com")
        .text_style(ty::LABEL)
        .height(space::FIELD_H)
        .on_edit(|s: &mut State| &mut dialog(s).address)
        .on_submit(|s: &mut State, _| s.remote_symbols_add())
        .build(&p.kit)
        .key("remote-address");
    let add = small(p, "Add provider", "remote-add", !p.busy() && !p.address.text.trim().is_empty(), State::remote_symbols_add);
    let error = p.address_error.clone().map(|value| row().px(space::DIALOG_PAD).pb(step::S1).child(text(value).font(ty::LABEL).color(c.error).wrap()));
    col().child(row().px(space::DIALOG_PAD).py(step::S2).gap(space::BUTTON_GAP).items_center().child(address.grow(1.0).min_w(0.0)).child(add)).children(error)
}

fn libraries(p: &RemoteSymbols, c: &Colors) -> El {
    let browse = chrome::button(&p.kit, "remote-browse", "Browse…", Weight::Secondary).on_press_tx(State::remote_symbols_browse);
    let folder = TextInput::new(&p.destination).width(None).label("Folder").text_style(ty::LABEL).height(space::FIELD_H).invalid(p.destination_error.is_some()).on_edit(|s: &mut State| &mut dialog(s).destination).on_change(|s: &mut State, _| dialog(s).destination_error = None).build(&p.kit).key("remote-destination");
    let prefix = TextInput::new(&p.prefix).width(None).label("Library prefix").text_style(ty::LABEL).height(space::FIELD_H).invalid(p.prefix_error.is_some()).on_edit(|s: &mut State| &mut dialog(s).prefix).on_change(|s: &mut State, _| dialog(s).prefix_error = None).build(&p.kit).key("remote-prefix");
    let table = SegmentedControl::new(&["This project", "All projects"], Some(usize::from(p.global))).label("Add libraries to").fit().on_pick(|s: &mut State, at, _| s.remote_symbols_global(at == 1)).build(&p.kit).key("remote-table");
    col().child(line(c, "Folder", row().gap(space::BUTTON_GAP).items_center().child(folder.grow(1.0).min_w(0.0)).child(browse)))
        .children(p.destination_error.as_deref().map(|error| message(c, Some(error), "")))
        .child(line(c, "Library prefix", prefix))
        .child(message(c, p.prefix_error.as_deref(), &p.prefix_hint()))
        .child(line(c, "Add libraries to", row().child(table)))
}

pub fn view(s: &State, p: &RemoteSymbols, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let busy = p.busy().then(|| {
        let cancel = small(p, "Cancel", "remote-busy-cancel", true, |s: &mut State| s.remote_symbols_cancel());
        row()
            .px(20.0)
            .pb(4.0)
            .child(crate::shell::progress::progress_row(c, if p.refreshing { "Refreshing details" } else { "Signing in" }, None, None, p.busy_since.map(|started| started.elapsed()), Some(cancel)).grow(1.0))
    });
    let content = col()
        .w_full()
        .children(busy)
        .child(group_label(c, "Providers").px(12.0))
        .child(providers(p, c))
        .child(adding(p, c))
        .child(group_label(c, "Downloaded libraries").px(12.0))
        .child(libraries(p, c));
    let spec = Spec {
        key: "remote-symbols",
        scrim: "remote-symbols-scrim",
        content: "remote-symbols-content",
        width: Width::Fixed(WIDTH),
        ..crate::dialogs::sheet_spec(TITLE, State::close_remote_symbols)
    };
    let primary = if p.destination.text.trim().is_empty() {
        Primary::Blocked { key: "remote-save".to_owned(), label: "Save".to_owned(), reason: unsaid(&p.destination_error, "Choose a folder for the downloaded libraries.") }
    } else if p.prefix.text.trim().is_empty() {
        Primary::Blocked { key: "remote-save".to_owned(), label: "Save".to_owned(), reason: unsaid(&p.prefix_error, "Enter a library prefix.") }
    } else {
        Primary::Ready { key: "remote-save".to_owned(), label: "Save".to_owned(), press: State::remote_symbols_ok }
    };
    let footer = Footer::Actions {
        summary: None,
        error: false,
        extra: vec![Action::new("remote-reset", "Reset folder and prefix", |s: &mut State, _| s.remote_symbols_reset())],
        cancel: Some(("Cancel", State::close_remote_symbols)),
        primary,
    };
    dialog_shell::dialog(s, window, spec, Body::Scroll(content), footer)
}
