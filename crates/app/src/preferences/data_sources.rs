// Port of KiCad 10.0.8 eeschema/dialogs/panel_sch_data_sources.cpp (the list of the installed data sources, its status line and Manage Data Sources...).

use rune::{El, col, icon, row, text};
use rune_kit::glyphs;

use super::Preferences;
use crate::pcm_dialog::{Category, Setup, installed_data_source_labels};
use crate::shell::{State, chrome};
use crate::theme::{Colors, space, step, text as ty};

impl State {
    pub fn preferences_manage_data_sources(&mut self) {
        self.open_pcm();
        if self.pcm.is_some() {
            self.pcm_category(Category::DataSources);
        }
    }
}

pub fn view(p: &Preferences, c: &Colors) -> El {
    let mut cached = p.data_sources.borrow_mut();
    let sources = cached.get_or_insert_with(|| Setup::from_environment().map(|setup| installed_data_source_labels(&setup)));
    let mut body = col().gap(space::ROW_PAD).px(space::ROW_PAD);
    let action = match sources {
        Err(reason) => {
            body = body.child(text(format!("Could not list installed data sources. {reason}")).font(ty::LABEL).color(c.error).wrap());
            "Open Plugin and Content Manager…"
        }
        Ok(labels) if labels.is_empty() => {
            body = body.child(text("No data sources installed. Install one in the Plugin and Content Manager.").font(ty::LABEL).color(c.ink_muted).wrap());
            "Install…"
        }
        Ok(labels) => {
            let list = col().key("preferences-data-sources").role("list").label("Installed data sources");
            body = body.child(list.children(labels.iter().map(|label| {
                let (package, repository) = label.split_once(" \u{2014} ").unwrap_or((label, ""));
                row().min_h(space::ROW_H).items_center().gap(space::ROW_PAD)
                    .child(icon(&glyphs::CHECK, step::S3).color(c.ink).label("Installed").help("Installed"))
                    .child(text(package).font(ty::LABEL_STRONG).color(c.ink).grow(1.0).min_w(0.0).wrap())
                    .child(text(repository).font(ty::LABEL).color(c.ink_muted).shrink().wrap())
            })));
            "Manage data sources…"
        }
    };
    let manage = chrome::button(&p.kit, "preferences-manage-data-sources", action, chrome::Weight::Secondary)
        .on_press(State::preferences_manage_data_sources);
    body.child(row().child(manage))
}
