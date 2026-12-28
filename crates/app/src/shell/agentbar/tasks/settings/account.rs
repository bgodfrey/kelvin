use rune::{El, col, el, text};

use super::{Catalog, Menu, State, draft, form};
use crate::shell::agentbar::{list_models, menus, view::mark_icon};
use kelvin_ax::programs::{agents::Like, models::Choice};
use crate::shell::chrome::scrolled;
use crate::theme::{step, text as ty};

fn selected(s: &State) -> Option<usize> {
    let key = form(s).item.account.as_deref()?;
    s.agent_bar.agents.iter().position(|a| a.key() == key)
}

fn toggle(s: &mut State, menu: Menu) {
    if form(s).picker == Some(menu) {
        draft(s).picker = None;
        return;
    }
    if menu != Menu::Provider && let Some(index) = selected(s) {
        let catalog = Catalog::read(&s.agent_bar.agents[index]);
        draft(s).catalog = catalog;
        list_models(s, index);
    }
    draft(s).picker = Some(menu);
}

fn choose(s: &mut State, tx: &mut rune::Tx, field: Menu, value: &str) {
    tx.instant();
    let f = draft(s);
    match field {
        Menu::Provider => {
            let key = (!value.is_empty()).then(|| value.to_owned());
            if f.item.account != key {
                f.item.account = key;
                f.item.model.clear();
                f.item.effort.clear();
            }
        }
        Menu::Model if f.item.model != value => {
            f.item.model = value.into();
            f.item.effort.clear();
        }
        Menu::Effort => f.item.effort = value.into(),
        _ => {}
    }
    f.picker = None;
    tx.focus(match field {
        Menu::Provider => "bot-account",
        Menu::Model => "bot-model",
        Menu::Effort => "bot-effort",
        _ => return,
    }, false);
}

fn options(s: &State, field: Menu) -> El {
    let bar = &s.agent_bar;
    let c = &s.theme.c;
    let f = form(s);
    let list = scrolled(col().key("bot-options").max_h(210.0).gap(step::HALF));
    if field == Menu::Provider {
        return list.child(menus::item(c, "bot-session-account", el().w(16.0), "Choose in chat", None, f.item.account.is_none())
            .on_press_tx(move |s: &mut State, tx| choose(s, tx, field, "")))
            .children(bar.agents.iter().enumerate().map(|(index, a)| {
                let key = a.key();
                menus::item(c, format!("bot-account-{index}"), mark_icon(c, Some(a.like), 16.0), &a.name, None, f.item.account.as_ref() == Some(&key))
                    .on_press_tx(move |s: &mut State, tx| choose(s, tx, field, &key))
            }));
    }
    let Some(agent) = selected(s).and_then(|i| bar.agents.get(i)) else { return list };
    let catalog = bar.listed.get(&agent.key()).and_then(|item| item.as_ref().ok()).unwrap_or(&f.catalog);
    let (current, entries) = if field == Menu::Model {
        (&f.item.model, catalog.names(agent.like))
    } else {
        (&f.item.effort, catalog.efforts(agent.like, &f.item.model))
    };
    let message = match (agent.like, field) {
        (Like::OpenCode, _) => "OpenCode has no choices available for this setting.",
        (_, Menu::Model) => "Run the agent once to load its model list.",
        _ => "This model uses its default effort.",
    };
    list.children(std::iter::once(("", "Default")).chain(entries.iter().copied()).enumerate().map(|(i, (id, name))| {
        let value = id.to_owned();
        menus::item(c, format!("bot-choice-{i}"), el().w(2.0), name, None, current == id)
            .on_press_tx(move |s: &mut State, tx| choose(s, tx, field, &value))
    })).children(entries.is_empty().then(|| text(message).font(ty::LABEL).color(c.ink_muted).wrap()))
}

pub(super) fn view(s: &State) -> El {
    use crate::shell::icons;
    let c = &s.theme.c;
    let f = form(s);
    let agent = selected(s).and_then(|index| s.agent_bar.agents.get(index));
    let account = agent.map(|a| a.name.as_str()).unwrap_or(if f.item.account.is_none() { "Choose in chat" } else { "Unavailable" });
    let choice = Choice { model: f.item.model.clone(), effort: f.item.effort.clone() };
    let action = |field, key, name, label: &str, mark| {
        super::choice(s, key, name, label, mark, f.picker == Some(field))
            .on_press_tx(move |s: &mut State, tx| {
                tx.instant();
                draft(s).access = false;
                toggle(s, field);
                if form(s).picker.is_some() { tx.scroll_into_view("bot-options"); }
            })
    };
    let models = agent.is_some_and(|a| a.like != Like::Droid);
    col().min_w(0.0)
        .child(super::setting(s, &icons::PLUGIN, "Account")
            .child(action(Menu::Provider, "bot-account", "Account", account, agent.map(|a| mark_icon(c, Some(a.like), 16.0)))))
        .children((f.picker == Some(Menu::Provider)).then(|| options(s, Menu::Provider)))
        .children(models.then(|| super::setting(s, &rune_kit::glyphs::SPARKLE, "Model")
            .child(action(Menu::Model, "bot-model", "Model", &choice.model_title(), None))
            .child(el().w(1.0).h(14.0).fill(c.rule))
            .child(action(Menu::Effort, "bot-effort", "Effort", &format!("Effort · {}", choice.effort_title()), None))))
        .children(f.picker.filter(|field| *field != Menu::Provider).map(|field| options(s, field)))
}
