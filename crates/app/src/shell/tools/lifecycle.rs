use super::*;

pub(crate) fn end_active(s: &mut State) {
    route::give_back_now(s);
    for _ in 0..4 {
        if s.tools.active.is_none() {
            break;
        }
        cancel_variant(s);
    }
    s.tools.active = None;
    close_cards(s);
}

pub(crate) fn take_over(s: &mut State) {
    super::super::chooser::dismiss_dock(s);
    end_active(s);
    s.tools.select.cancel();
}

pub(super) fn cancel_variant(s: &mut State) {
    match &mut s.tools.active {
        Some(Active::SymbolDraw(_)) => symbol_draw::cancel(s),
        Some(Active::SheetDraw(_)) => sheet_draw::cancel(s),
        Some(Active::Measure(m)) if m.measuring() => m.cancel(),
        Some(Active::MicrowaveLine(_)) => microwave_line::cancel(s),
        Some(Active::Move(_)) => edit::cancel(s),
        Some(Active::Route(_)) => route::cancel(s),
        Some(Active::Meander(_)) => meander::cancel(s),
        Some(Active::Pad(_)) => pad_tool::cancel(s),
        Some(Active::Draw(_)) => draw::cancel(s),
        Some(Active::Pick(_)) => pick::cancel(s),
        Some(Active::Reference(_)) => reference::cancel(s),
        Some(Active::LocalRatsnest) => local_ratsnest::cancel(s),
        Some(Active::InspectPick(_)) => inspect_pick::cancel(s),
        Some(Active::ZoomArea) => zoom_area::cancel(s),
        Some(Active::PointEdit(_)) => point_edit::cancel(s),
        Some(Active::Probe) => probe::cancel(s),
        Some(Active::Plan(_)) => super::super::plan::cancel(s),
        Some(Active::Delete) => {
            s.tools.active = None;
            if s.tools.select.clarify.take().is_some() {
                s.emphasize();
            }
        }
        Some(_) => s.tools.active = None,
        None => {}
    }
}

pub(crate) fn close_cards(s: &mut State) {
    rotate_card::cancel(s);
    super::view_angle::close(s);
    super::snap_grid::cancel(s);
    via_card::close(s);
    inplace::close(s);
    via_net_card::close(s);
    break_card::close(s);
}

pub(super) fn same_tool(active: &Active, wanted: &str) -> bool {
    matches!((active, wanted), (Active::Move(_), "move") | (Active::Route(_), "route") | (Active::InspectPick(_), "inspect"))
}

pub(crate) fn edits(s: &State) -> bool {
    matches!(
        s.tools.active,
        Some(
            Active::Move(_) | Active::Route(_) | Active::Meander(_) | Active::Pad(_) | Active::PlaceFootprint(_) | Active::Draw(_) | Active::SheetDraw(_) | Active::SymbolDraw(_) | Active::MicrowaveLine(_) | Active::Reference(_) | Active::Block(_) | Active::Delete | Active::Tune | Active::Origin(_) | Active::Pick(_) | Active::PointEdit(_)
        )
    )
}

pub(crate) fn hold_view_only(s: &mut State) {
    if edits(s) && s.refused_view_only("Not done") {
        end_active(s);
    }
}
