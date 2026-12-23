use kelvin_render::pcb::ZoneDisplayMode;
use rune::{El, row, text};

use super::keymap::Action;
use super::tools::Active;
use super::{State, View};
use crate::theme::{Colors, radius, step, text as ty};

pub(super) fn mode_chip(c: &Colors, name: &str, exit: &str) -> El {
    let key: String = name.chars().map(|ch| if ch.is_alphanumeric() { ch.to_ascii_lowercase() } else { '-' }).collect();
    row()
        .key(format!("mode-chip-{key}"))
        .h(18.0)
        .px(step::S1H)
        .gap(4.0)
        .items_center()
        .radius(radius::KEYCAP)
        .fill(c.hover)
        .border(0.5, c.edge)
        .role("status")
        .label(format!("{name}, {exit}"))
        .child(text(name.to_owned()).font(ty::MICRO).color(c.ink))
        .child(text(exit.to_owned()).font(ty::MICRO).color(c.ink_muted))
}

pub(super) fn chips(s: &State) -> Vec<El> {
    if s.tour.is_some() {
        return Vec::new();
    }
    let c = &s.theme.c;
    let lens = s.lens_chip();
    s.active_modes()
        .iter()
        .map(|(name, exit)| {
            let chip = mode_chip(c, name, exit);
            if lens.as_deref() == Some(name.as_str()) {
                chip.role("button").help("Clear the focus lens").on_press(|s: &mut State| s.clear_lens())
            } else if name == "X-ray" {
                chip.role("button").help("Close X-ray").on_press(|s: &mut State| s.close_xray())
            } else {
                chip
            }
        })
        .collect()
}

impl State {
    pub(super) fn esc_clears_net_highlight(&self) -> bool {
        match self.ui.view {
            View::Schematic => self.ui.eeschema.input_esc_clears_net_highlight,
            _ => self.ui.pcbnew.editing_esc_clears_net_highlight,
        }
    }

    fn net_highlight_exit(&self) -> String {
        if self.esc_clears_net_highlight() { "Esc clears".to_owned() } else { "Click away clears".to_owned() }
    }

    pub(super) fn active_modes(&self) -> Vec<(String, String)> {
        let mut modes: Vec<(String, String)> = Vec::new();
        let sheet_net = self.sheets.as_ref().map_or_else(String::new, |sheets| sheets.highlighted.clone());
        if !sheet_net.is_empty() {
            modes.push((format!("Highlight {}", super::net_name::display_net(&sheet_net).trim_start_matches('/')), self.net_highlight_exit()));
        } else if let Some(code) = self.net {
            let name = self.doc.nets.iter().find(|net| net.code == code).map_or_else(|| "net".to_owned(), |net| net.label());
            let more = if self.also_nets.is_empty() { String::new() } else { format!(" +{}", self.also_nets.len()) };
            modes.push((format!("Highlight {name}{more}"), self.net_highlight_exit()));
        }
        if self.ui.view == View::Board && let Some(chip) = self.lens_chip() {
            modes.push((chip, "Esc clears".to_owned()));
        }
        if self.ui.view == View::Board && self.xray_open() {
            modes.push(("X-ray".to_owned(), if self.xray.stale { "Out of date" } else { "Esc closes" }.to_owned()));
        }
        match self.tools.active {
            Some(Active::Probe) => modes.push(("Probe".to_owned(), "Esc exits".to_owned())),
            Some(Active::Tune) => modes.push(("Tune".to_owned(), "Esc exits".to_owned())),
            _ => {}
        }
        if self.ui.view == View::Gerber {
            let g = &self.gerbview;
            let highlight = &g.highlight;
            let mut shown: Vec<String> = Vec::new();
            if !highlight.net.is_empty() {
                shown.push(format!("Net {}", super::net_name::display_net(&highlight.net)));
            }
            if !highlight.component.is_empty() {
                shown.push(format!("Component {}", highlight.component));
            }
            if !highlight.attribute.is_empty() {
                shown.push(format!("Attribute {}", highlight.attribute));
            }
            if highlight.dcode > 0 {
                shown.push(format!("D code D{}", highlight.dcode));
            }
            if !shown.is_empty() {
                let caps = self.keymap.caps(Action::GerbHighlightClear);
                let exit = if caps.is_empty() { "Clear in Gerber files".to_owned() } else { format!("{} clears", caps.join("+")) };
                modes.push((format!("Highlight {}", shown.join(", ")), exit));
            }
            if g.ghost {
                modes.push(("Ghost negatives".to_owned(), "toggle off".to_owned()));
            }
            if g.xor {
                modes.push(("XOR".to_owned(), "toggle off".to_owned()));
            }
            if g.force_opacity {
                modes.push((format!("Opacity {}%", (g.opacity * 100.0).round() as i32), "toggle off".to_owned()));
            }
            if g.high_contrast {
                modes.push(("High contrast".to_owned(), "H again".to_owned()));
            }
            if g.show_dcodes {
                modes.push(("D-code text".to_owned(), "D again".to_owned()));
            }
            if g.flip {
                modes.push(("Flipped".to_owned(), "flip again".to_owned()));
            }
            if !g.display.lines_fill {
                modes.push(("Sketch lines".to_owned(), "L again".to_owned()));
            }
            if !g.display.flashed_items_fill {
                modes.push(("Sketch flashed".to_owned(), "toggle off".to_owned()));
            }
            if !g.display.polygons_fill {
                modes.push(("Sketch polygons".to_owned(), "toggle off".to_owned()));
            }
        }
        if self.ui.view == View::Board {
            match self.appearance.zone_display {
                ZoneDisplayMode::ShowFilled => {}
                ZoneDisplayMode::ShowZoneOutline => modes.push(("Zone outlines".to_owned(), "Filled zones".to_owned())),
                ZoneDisplayMode::ShowFractureBorders => modes.push(("Zone fractures".to_owned(), "Filled zones".to_owned())),
                ZoneDisplayMode::ShowTriangulation => modes.push(("Zone mesh".to_owned(), "Filled zones".to_owned())),
            }
        }
        if self.ui.view == View::Footprint && self.footprint_editor.board.as_ref().is_some_and(|board| board.footprints.iter().flat_map(|footprint| &footprint.zones).any(|zone| zone.is_rule_area)) {
            modes.push(("Rule area".to_owned(), "keep-out hatch".to_owned()));
        }
        modes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::model::NetEntry;

    #[test]
    fn active_modes_names_the_highlighted_net_and_the_gerber_ghost_and_escape_drops_the_highlight() {
        let mut s = State::blank();
        s.doc.nets.push(NetEntry { code: 1, name: "GND".to_owned(), pads: 0, class: String::new() });
        s.net = Some(1);
        s.ui.view = View::Gerber;
        s.gerbview.ghost = true;
        assert_eq!(
            s.active_modes(),
            vec![
                ("Highlight GND".to_owned(), "Esc clears".to_owned()),
                ("Ghost negatives".to_owned(), "toggle off".to_owned())
            ]
        );
        super::super::tools::cancel(&mut s);
        assert_eq!(s.active_modes(), vec![("Ghost negatives".to_owned(), "toggle off".to_owned())]);
    }
}
