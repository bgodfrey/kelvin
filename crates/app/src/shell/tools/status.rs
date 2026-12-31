use super::*;

pub fn undo_ends_gesture(s: &State) -> bool {
    if s.ds.is_some() {
        return crate::shell::drawing_sheet_editor::tools::undo_ends_gesture(s);
    }
    s.tools.rotate.is_some()
        || match &s.tools.active {
            Some(Active::Move(_) | Active::PointEdit(_)) => true,
            Some(Active::Route(r)) => r.gesturing(),
            Some(Active::Draw(d)) => d.started(),
            Some(Active::SheetDraw(d)) => d.undo_steps_back(),
            _ => false,
        }
}

pub fn status(s: &State) -> Option<String> {
    if let Some(Active::Draw(d)) = &s.tools.active {
        return Some(draw::status(s, d));
    }
    if let Some(Active::Meander(m)) = &s.tools.active {
        return Some(meander::status(s, m));
    }
    if let Some(Active::Pad(p)) = &s.tools.active {
        return Some(pad_tool::status(s, p));
    }
    if s.tools.active.is_none() && let Some(line) = pad_tool::edit_status(s) {
        return Some(line);
    }
    let action = match &s.tools.active {
        Some(Active::SymbolDraw(d)) => d.kind().action(),
        Some(Active::SheetDraw(d)) => d.action(),
        Some(Active::Measure(m)) if m.is_offset() => {
            let name = s.action_name(Action::InteractiveOffset);
            let hint = if m.awaiting_second_point() { "Select the point to define the new offset from" } else { "Select the reference point on the item to move" };
            return Some(format!("{name} · {hint} · Esc ends"));
        }
        Some(Active::Measure(_)) => Action::Measure,
        Some(Active::MicrowaveLine(line)) => return Some(microwave_line::status(line).to_owned()),
        Some(Active::Move(m)) if m.pattern_preview.is_some() => return Some("Move tuning pattern · click to place · Esc cancels".into()),
        Some(Active::Move(m)) if m.pasting() => return Some("Paste · click to place · Esc cancels the paste".to_owned()),
        Some(Active::Move(m)) if m.duplicating() => return Some(edit::duplicating_status(s, m)),
        Some(Active::Move(m)) if m.placed_command().and_then(kelvin_engine::core::find_command).is_some() => {
            let title = m.placed_command().and_then(kelvin_engine::core::find_command).map_or("", |command| command.title);
            return Some(format!("{title} · click to place · Esc puts it back"));
        }
        Some(Active::Move(m)) if m.pin_wiring() => return Some("Wire Pins · click to place the wire ends · Esc removes the wires".to_owned()),
        Some(Active::Move(m)) if m.placing() => return Some(footprint_place::placing_status(s)),
        Some(Active::Move(m)) if m.individually() => return Some(edit::individual_status(s, m)),
        Some(Active::Move(m)) if m.moves_with_wires() => {
            let again = s.keymap.caps(Action::Move).join("+");
            return Some(format!("{} \u{b7} wires follow; {again} again leaves them behind", s.action_name(Action::Move)));
        }
        Some(Active::Move(m)) if m.keeps_connections() => Action::DragKeep,
        Some(Active::Move(m)) if m.leaves_tracks() => return Some(format!("{} \u{b7} {}", s.action_name(Action::Move), edit::stay_words(s))),
        Some(Active::Move(_)) => Action::Move,
        Some(Active::Route(r)) if r.dragging() && r.free_angle() => Action::DragTrackFree,
        Some(Active::Route(r)) if r.dragging() => Action::DragTrack45,
        Some(Active::Route(r)) if r.looping() && r.from_end() => Action::RouteSelectedFromEnd,
        Some(Active::Route(r)) if r.looping() => Action::RouteSelected,
        Some(Active::Route(r)) if r.diff_pair() => Action::RouteDiffPair,
        Some(Active::Route(_)) => Action::RouteSingleTrack,
        Some(Active::Draw(_) | Active::Meander(_) | Active::Pad(_)) => return None,
        Some(Active::PlaceFootprint(_)) => return Some(footprint_place::status(s)),
        Some(Active::Pick(p)) => return Some(pick::hint(p).to_owned()),
        Some(Active::Reference(r)) => return Some(reference::hint(r).to_owned()),
        Some(Active::Block(b)) => return Some(format!("{} · {} · Esc ends", s.keymap.binding(Action::PlaceDesignBlock).name.trim_end_matches("..."), b.label())),
        Some(Active::Delete) => return Some(format!("{} · click an item to delete it · Esc ends", s.keymap.binding(Action::DeleteTool).name.trim_end_matches("..."))),
        Some(Active::Tune) => return Some(format!("{} · click a resistor, capacitor, inductor or source to tune its value · Esc ends", s.keymap.binding(Action::SimTune).name.trim_end_matches("..."))),
        Some(Active::Probe) => return Some(format!("{} · click a wire to plot its voltage, a pin to plot its current · Esc ends", s.keymap.binding(Action::SimProbe).name.trim_end_matches("..."))),
        Some(Active::HighlightNets) => return Some(format!("{} · click a wire, pin or label to highlight its net · click it again to toggle its bus members · Esc ends", s.keymap.binding(Action::SchHighlightNets).name.trim_end_matches("..."))),
        Some(Active::InspectPick(p)) => return Some(inspect_pick::hint(p).to_owned()),
        Some(Active::PointEdit(_)) => return Some("Point editor · drag to the new place · Esc puts the point back".to_owned()),
        Some(Active::Plan(_)) => return Some(super::super::plan::status(s)),
        Some(Active::ZoomArea) => return Some(format!("{} · drag a rectangle to zoom to it · Esc ends", s.keymap.binding(Action::ZoomTool).name)),
        Some(Active::Origin("grid")) => return Some(format!("{} · click to place the grid origin · Esc ends", s.keymap.binding(Action::GridSetOrigin).name)),
        Some(Active::Origin(_)) => return Some(format!("{} · click to place the origin of the drill and place files · Esc ends", s.keymap.binding(Action::DrillOrigin).name)),
        Some(Active::LocalRatsnest) => return Some(format!("{} · click a pad or a footprint to toggle its ratsnest, click on nothing to restore all · Esc ends", s.keymap.binding(Action::LocalRatsnest).name)),
        None if matches!(s.ui.view, View::Board | View::Footprint) => return None,
        None => return s.entered_group_name().map(|name| if name.is_empty() { "Inside an unnamed group · Esc leaves it".to_string() } else { format!("Inside group {name} · Esc leaves it") }),
    };
    let name = s.action_name(action);
    Some(match &s.tools.active {
        Some(Active::Route(r)) if r.placing_via() => format!("{name} · Via at the end of the track · click places it and changes the layer · V takes it back"),
        Some(Active::Route(r)) if r.routing() => format!("{name} · {}{}", s.tools.router_mode.label(), pair_card::suffix(s)),
        Some(Active::Route(_)) => format!("{name} · {}{} · click a pad, via or track to start", s.tools.router_mode.label(), pair_card::suffix(s)),
        Some(Active::SymbolDraw(d)) => format!("{name} · {}", d.hint()),
        Some(Active::SheetDraw(d)) if d.unfold_member().is_some() => d.unfold_status(s).expect("the guard keeps a member"),
        Some(Active::SheetDraw(d)) if d.has_ghost() => name,
        Some(Active::SheetDraw(d)) => match super::super::sheet_sync::template(s, true) {
            Some((_, pin, _)) if sheet_drawing_kind(s) == Some(SheetDrawKind::SheetPin) => format!("{name} · click on the edge of the sheet to place {pin}"),
            _ => format!("{name} · {}", d.hint()),
        },
        _ => name,
    })
}
