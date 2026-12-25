use rune::{El, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Select, SelectAppearance};

use super::{Phase, REGION, RemotePanel, TITLE};
use crate::remote_symbols::{host_of, title_of};
use crate::shell::chrome::{face, icon_button, panel};
use crate::shell::{State, View, icons};
use crate::theme::{Colors, space, text as ty};


fn header(p: &RemotePanel, c: &Colors) -> El {
    let reload = icon_button(c, "remote-reload".into(), &icons::REFRESH, space::ROW_H, false)
        .opacity(if p.selected.is_some() && p.phase != Phase::Preparing { 1.0 } else { 0.4 })
        .help("Reload current provider page")
        .on_press(|s: &mut State| s.remote_panel_show());
    let configure = Button::new("Configure…").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(|s: &mut State| s.remote_panel_configure()).build(&p.kit).key("remote-configure");
    row().h(space::CONTROL).pl(12.0).pr(8.0).gap(4.0).items_center().child(text(TITLE).font(ty::LABEL_STRONG).color(c.ink)).child(spacer()).child(reload).child(configure)
}

fn chooser(p: &RemotePanel, width: f32, layer: &mut Vec<El>) -> El {
    let names: Vec<String> = p.settings.providers.iter().map(title_of).collect();
    let labels: Vec<&str> = names.iter().map(String::as_str).collect();
    let current = p.selected.and_then(|at| labels.get(at).copied());
    Select::new("remote-provider", &labels)
        .appearance(SelectAppearance::Field)
        .width(width - 24.0)
        .current(current)
        .placeholder("No remote providers")
        .label("Provider")
        .open(p.menu && !labels.is_empty())
        .on_toggle(|s: &mut State| {
            let open = s.remote_panel.as_ref().is_some_and(|panel| panel.menu);
            s.remote_panel_menu(!open);
        })
        .on_close(|s: &mut State| s.remote_panel_menu(false))
        .on_choose(|s: &mut State, chosen, _| {
            let at = s.remote_panel.as_ref().and_then(|panel| panel.settings.providers.iter().position(|entry| title_of(entry) == chosen));
            if let Some(at) = at {
                s.remote_panel_choose(at);
            }
        })
        .build(&p.kit, layer)
}

fn message(c: &Colors, title: &str, hint: &str) -> El {
    col().grow(1.0).px(16.0).pt(16.0).gap(8.0).items_start().child(text(title).font(ty::LABEL_STRONG).color(c.ink)).child(text(hint).font(ty::LABEL).color(c.ink_muted).wrap())
}

fn body(p: &RemotePanel, c: &Colors) -> El {
    let Some(entry) = p.selected_entry() else {
        return message(c, "No remote providers", "Choose Configure to add the address of a provider.");
    };
    match p.phase {
        Phase::Idle => message(c, &format!("Browse {}", title_of(entry)), "The page of the provider loads in this panel when you choose Show page. Nothing is sent before.").child(
            Button::new("Show page").variant(ButtonVariant::Submit).control_size(ControlSize::Regular).on_press(|s: &mut State| s.remote_panel_show()).build(&p.kit).key("remote-show"),
        ),
        Phase::Preparing => {
            let cancel = Button::new("Cancel").variant(ButtonVariant::Ghost).control_size(ControlSize::Regular).on_press(|s: &mut State| s.remote_panel_cancel()).build(&p.kit).key("remote-preparing-cancel");
            col()
                .grow(1.0)
                .px(16.0)
                .pt(16.0)
                .gap(8.0)
                .items_start()
                .child(crate::shell::progress::progress_row(c, &format!("Contacting {}", host_of(&entry.metadata_url)), None, None, p.preparing_since.map(|started| started.elapsed()), Some(cancel)))
                .child(text("Loading the details of the provider.").font(ty::LABEL).color(c.ink_muted).wrap())
        }
        Phase::Showing => {
            let placeholder = (!p.web).then(|| col().grow(1.0).center().child(text(format!("Showing the {} page.", title_of(entry))).font(ty::LABEL).color(c.ink_muted)));
            el().key(REGION).grow(1.0).w_full().children(placeholder)
        }
    }
}

pub fn view(s: &State, p: &RemotePanel, width: f32) -> Option<El> {
    if s.ui.view != View::Schematic {
        return None;
    }
    let c = &s.theme.c;
    let mut layer = Vec::new();
    let select = row().px(12.0).pb(8.0).child(chooser(p, width, &mut layer));
    let notice = p.notice.as_ref().map(|(value, error)| row().px(12.0).pb(8.0).child(text(value).font(ty::LABEL).color(if *error { c.error } else { c.ink_muted }).wrap()));
    Some(
        panel(c)
            .key("remote-panel")
            .w_full()
            .h_full()
            .min_h(0.0)
            .child(face(col().w_full().h_full().min_h(0.0), "remote-panel-face").child(header(p, c)).child(select).children(notice).child(body(p, c).border_sides([0.5, 0.0, 0.0, 0.0], c.rule)))
            .children(layer),
    )
}
