use super::*;

fn key_beside_rebuild(s: &State, ev: &KeyEvent, tx: &Tx) -> bool {
    if s.tools.active.is_some() {
        return false;
    }
    let shown_board_current = || match (&s.pcb, s.engine.as_ref().and_then(|e| e.design().board.as_ref())) {
        (Some(pcb), Some((_, board))) if s.ui.view == View::Board => match s.shown_selection()[..] {
            [] => false,
            _ if pcb.indexes_board(board) => true,
            [id] => pcb::top_level(board, id) && s.selected.iter().all(|&other| other == id || s.doc.components.iter().any(|c| c.symbols.iter().any(|r| r.id == other))),
            _ => false,
        },
        _ => false,
    };
    let mut candidates = s.keymap.actions(ev, tx, s.area());
    if s.tools.active.is_none() {
        candidates.retain(|action| !matches!(action, Action::RouteUndoSegment | Action::DrawDeleteLastPoint));
    }
    if candidates.first() == Some(&Action::Delete) {
        candidates.truncate(1);
    }
    match candidates.as_slice() {
        [Action::Undo | Action::Redo] => true,
        [Action::HighContrastToggle | Action::HighContrastCycle | Action::LayerNext | Action::LayerPrev | Action::LayerTop | Action::LayerBottom] => s.ui.view == View::Board,
        [action] => edit_tail::defers(*action) && shown_board_current(),
        _ => false,
    }
}

pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !matches!(ev.key, rune::Key::Modifier { .. }) {
        s.canvases.iter_mut().for_each(|canvas| canvas.stop_momentum());
    }
    if s.end_intro() || leaving::close_key(s, ev, tx) {
        return true;
    }
    if s.product.is_some() && !s.manager.shown && !s.bots.shown && !agentbar::tasks::shown(s) && !modal_open(s) && !s.confirm.is_open() && s.palette.menu.is_none() { return assembly::key(s, ev, tx); }
    if !modal_open(s) && !s.confirm.is_open() && let Some(taken) = crate::vcs::compare::on_key(s, ev, tx) {
        return taken;
    }
    if palette::menu::part::type_to_find(s, ev, tx) || palette::menu::bar_key(s, ev, tx) || s.tour_escapes(ev, tx) { return true; }
    s.finish_edit();
    if !key_beside_rebuild(s, ev, tx) {
        s.finish_board_rebuild();
    }
    if confirm::on_key(s, ev, tx) || crate::footprint_assignment::view::on_key(s, ev, tx) || sequence::on_key(s, ev, tx) {
        return true;
    }
    if s.first_run.is_some() {
        return crate::first_run::on_key(s, ev, tx);
    }
    if tx.key_repeat() && s.doc.agent.proposal.is_some() && s.keymap.actions(ev, tx, s.area()).iter().any(|a| matches!(a, Action::AcceptProposal | Action::RejectProposal)) {
        return true;
    }
    if s.bots.shown && !s.ui.palette_open && !modal_open(s) && !s.confirm.is_open() { return bots::on_key(s, ev, tx); }
    if agentbar::tasks::shown(s) && !modal_open(s) && !s.confirm.is_open() { return agentbar::tasks::on_key(s, ev, tx); }
    if s.bom_shown() && !s.ui.palette_open && !modal_open(s) && !s.confirm.is_open() && s.chooser.is_none() { return crate::fields_table::keys::on_key(s, ev, tx); }
    if s.ui.feedback.history_open && ev.key == rune::Key::Escape {
        history::close(s);
        return true;
    }
    if crate::multiboard::key(s, ev, tx) || viewer3d::switcher::on_key(s, ev, tx) || crate::simulator::keys::full_view(s, ev, tx) || attach::show::on_key(s, ev, tx) {
        return true;
    }
    if let Some(calculator) = s.calculator.as_mut() {
        if ev.key != rune::Key::Escape {
            return false;
        }
        if calculator.menu.take().is_none() && !calculator.standalone {
            s.calculator = None;
        }
        return true;
    }
    let modal = modal_open(s);
    if ev.key == rune::Key::Escape && !modal && super::chooser::escape_dock(s) {
        return true;
    }
    if ev.key == rune::Key::Escape && agentbar::edits_open(s) && !modal && !s.ui.palette_open && s.palette.menu.is_none() && s.tools.active.is_none() {
        return agentbar::view::escape(s, tx);
    }
    if ev.key == rune::Key::Escape && !modal && !s.ui.palette_open && s.native.running() {
        s.cancel_plugin_run();
        return true;
    }
    if ev.key == rune::Key::Escape && !modal && !s.ui.palette_open && s.tour.is_none() && tx.focused().is_some_and(|key| !key.starts_with("canvas")) && let Some(canvas) = canvas_key(s) {
        tx.focus(canvas, tx.focus_visible());
        return true;
    }
    let canvas = tx.focused().is_none_or(|key| key.starts_with("canvas"));
    let unmodified = !ev.mods.ctrl && !ev.mods.cmd && !ev.mods.alt && !ev.mods.logo;
    let canvas_key = matches!(ev.key, rune::Key::Text(_) | rune::Key::Left | rune::Key::Right | rune::Key::Up | rune::Key::Down);
    if !canvas && unmodified && canvas_key && !modal && !s.ui.palette_open && s.palette.menu.is_none() && s.tools.active.is_none() && !s.tools.select.picking() {
        return false;
    }
    let plain_tab = ev.key == rune::Key::Tab && !ev.mods.ctrl && !ev.mods.alt && !ev.mods.cmd;
    let tab_is_a_tool_key = s.tools.active.is_some()
        || s.shown_appearance().switcher.is_some()
        || (s.ui.view == View::Schematic && s.net_navigator.is_some())
        || (ev.mods.shift && s.ui.view == View::Board && !layers_panel::viewports::mru(s).is_empty());
    if plain_tab && !ev.mods.shift && !tab_is_a_tool_key && !modal && !s.ui.palette_open
        && canvas
        && s.keymap.actions(ev, tx, s.area()).iter().all(|a| *a == Action::Skip)
        && tools::hover::cycle(s)
    {
        tx.instant();
        return true;
    }
    if plain_tab && (!tab_is_a_tool_key || tx.focused().is_some_and(|key| !key.starts_with("canvas"))) {
        return false;
    }
    s.auto_repeat.released();
    if !palette::blocks_canvas_keys(s, tx) && !modal {
        if ev.key != rune::Key::Escape && s.auto_repeat.stale(&ev.key, tools::now_ms() as i64) { return true; }
        if crate::embed::comment_key(s, ev) || plan::key(s, ev) || tools::on_key(s, ev, tx) { return true; }
    }
    let mut candidates = s.keymap.actions(ev, tx, s.area());
    candidates.retain(|action| crate::ai_switch::visible(s, *action));
    let Some(a) = candidates.iter().copied().find(|a| palette::disabled(s, &palette::Target::Command(*a)).is_none()).or_else(|| candidates.first().copied()) else { return sequence::start(s, ev, tx) };
    if candidates.contains(&Action::Undo) && crate::dialogs::pcb::footprint_checker::restore_deleted(s) { return true; }
    if (palette::blocks_canvas_keys(s, tx) && a != Action::Palette) || modal { return false; }
    tx.instant();
    let idle = s.tools.active.is_none();
    s.ui.action_by_key = true;
    let action = match a {
        Action::CursorStep(x, y, false)
            if canvas && idle && unmodified && !ev.mods.shift && s.keymap.preset == keymap::Preset::Kelvin
            && candidates.len() == 1 && s.tour.is_none() && s.palette.menu.is_none() && s.chooser.is_none()
            && tools::route::nudge::unavailable(s).is_none() => Action::Nudge(x, y, false),
        _ => a,
    };
    s.run_deferred(action);
    if action == Action::ShowContextMenu { palette::menu::part::focus_first(s, tx); }
    s.ui.action_by_key = false;
    if idle {
        tools::prime(s, tx);
    }
    tools::hint::watch(s);
    if s.edit_tail.is_some() || s.away.is_some() {
        tx.live_only();
    }
    true
}
