use kelvin_engine::kiid::Kiid;

use super::form::{Field, Form, Input, check};
use super::super::{State, View};
use super::super::model::Units;
use crate::shell::dialog_shell::DOCK_WIDTH;

pub(crate) fn docked_form(s: &State) -> bool {
    matches!(s.ui.view, View::Board | View::Schematic)
        && s.palette.form.as_ref().is_some_and(|form| form.creating.is_none() && form.dialog.is_some_and(|dialog| dialog.modeless || dialog.beside))
}

pub(crate) fn panel_width(s: &State) -> Option<f32> {
    super::super::chooser::panel_width(s).or_else(|| docked_form(s).then_some(DOCK_WIDTH))
}

pub(crate) fn change_form(s: &mut State, change: impl FnOnce(&mut State)) {
    super::super::dock::keeping_still(s, change);
    super::super::workspace::split::settle(s);
}

pub(crate) fn dirty(form: &Form) -> bool {
    inputs(form) != form.loaded
}

pub(crate) fn inputs(form: &Form) -> crate::dialogs::Values {
    form.fields.iter().map(|field| {
        let value = match &field.input {
            Input::Text(edit) => serde_json::Value::String(edit.text.clone()),
            _ => field.value(form.units).unwrap_or_default(),
        };
        (field.def.name.to_owned(), value)
    }).collect()
}

fn missing(s: &State, form: &Form) -> bool {
    let Some(engine) = s.engine.as_ref() else { return false };
    form.dialog.is_some_and(|dialog| dialog.selection) && form.ids.iter().any(|id| Kiid::parse(id).is_none_or(|id| engine.design().find_one(id).is_err()))
}

fn displayed(field: &Field, units: Units) -> String {
    let value = match &field.input {
        Input::Text(edit) => edit.text.clone(),
        Input::Toggle(Some(on)) => if *on { "On" } else { "Off" }.to_owned(),
        Input::Toggle(None) => "Default".to_owned(),
        Input::Choice(Some(at)) => field.choice_labels.get(*at).cloned().or_else(|| field.choices().get(*at).and_then(serde_json::Value::as_str).map(str::to_owned)).unwrap_or_default(),
        Input::Choice(None) => String::new(),
        Input::Many(ticked) => ticked.iter().zip(&field.picks).filter_map(|(on, pick)| on.then(|| pick.label.clone())).collect::<Vec<_>>().join(", "),
    };
    let unit = field.unit(units).filter(|unit| !value.ends_with(unit)).map_or(String::new(), |unit| format!(" {unit}"));
    format!("{}{}", value.trim(), unit)
}

fn fresh(s: &State, dialog: &'static crate::dialogs::Dialog, form: &Form) -> Option<Form> {
    let mut next = Form::of_dialog_ids(s, dialog, Some(form.ids.clone()))?;
    next.units = form.units;
    next.document.clone_from(&form.document);
    next.page.clone_from(&form.page);
    (dialog.changed)(&mut next, "");
    if let Some(saved) = s.palette.dialogs.as_ref().and_then(|memory| memory.get(&(dialog.key)(&next))) {
        next.restore(saved);
    }
    (dialog.load)(s, &mut next);
    next.loaded = inputs(&next);
    next.stamp = s.engine.as_ref().map(kelvin_engine::core::Engine::stamp);
    Some(next)
}

pub(crate) fn refresh(s: &mut State) -> bool {
    let refreshable = docked_form(s) && s.palette.form.as_ref().is_some_and(|form| form.dialog.is_some_and(|dialog| dialog.beside));
    let Some((dialog, stamp)) = s.palette.form.as_ref().filter(|_| refreshable).and_then(|form| Some((form.dialog?, form.stamp.clone()))) else { return false };
    if s.palette.form.as_ref().is_some_and(|form| form.applying) || s.engine.as_ref().is_none_or(|engine| Some(engine.stamp()) == stamp) {
        return false;
    }
    if missing(s, s.palette.form.as_ref().expect("the form is open")) {
        let form = s.palette.form.as_mut().expect("the form is open");
        if form.gone {
            return false;
        }
        form.gone = true;
        check(s);
        return true;
    }
    let Some(mut next) = fresh(s, dialog, s.palette.form.as_ref().expect("the form is open")) else { return false };
    let form = s.palette.form.as_mut().expect("the form is open");
    let current = inputs(form);
    let surface = if s.ui.view == View::Board { "board" } else { "sheet" };
    for field in &mut next.fields {
        let name = field.def.name;
        if current.get(name) == form.loaded.get(name) { continue; }
        let Some(draft) = form.fields.iter_mut().find(|old| old.def.name == name) else { continue };
        if next.loaded.get(name) == current.get(name) {
            draft.now = None;
        } else if next.loaded.get(name) != form.loaded.get(name) {
            draft.now = Some(format!("Now {} on the {surface}", displayed(field, next.units)));
        }
        std::mem::swap(field, draft);
    }
    next.picker = form.picker;
    next.help = form.help.take();
    next.own_steps = std::mem::take(&mut form.own_steps);
    next.effect = form.effect;
    next.focus_requested = form.focus_requested;
    *form = next;
    check(s);
    true
}

pub(crate) fn poll(s: &mut State, tx: &mut rune::Tx) -> bool {
    if let Some(form) = &mut s.palette.form
        && std::mem::take(&mut form.focus_requested)
        && let Some(key) = form.first_focus()
    {
        tx.focus_when_shown(key, false);
    }
    if s.engine_running() || super::super::tools::gesture_active(s) {
        return false;
    }
    refresh(s)
}
