use kelvin_engine::fab::choice;
use kelvin_engine::fab::cliffs::price_cliffs;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::drc::code::DrcCode;
use kelvin_engine::pcb::marker::PcbMarker;

use super::super::State;
use super::super::model::Violation;
use super::run::without_severity;

const PREFIX: &str = "Price cliff: ";
const SECOND_LINE: usize = 44;

pub(super) fn rule(code_title: &str, text: &str) -> String {
    let message = without_severity(text);
    match message.strip_prefix(PREFIX).and_then(|rest| rest.split_once(": ")) {
        Some((kind, _)) => format!("{PREFIX}{kind}"),
        None => code_title.to_owned(),
    }
}

fn shortened(item: &str) -> String {
    if item.chars().count() <= SECOND_LINE {
        return item.to_owned();
    }
    let (mut depth, mut spaces) = (0usize, Vec::new());
    for (at, letter) in item.char_indices().take_while(|(at, _)| *at <= SECOND_LINE) {
        match letter {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ' ' if depth == 0 => spaces.push(at),
            _ => {}
        }
    }
    let ends_on_number = |at: usize| item[..at].rsplit(' ').next().is_some_and(|word| word.parse::<f64>().is_ok());
    match spaces.into_iter().rev().find(|at| !ends_on_number(*at)) {
        Some(at) => format!("{}\u{2026}", &item[..at]),
        None => item.to_owned(),
    }
}

pub(super) fn row_texts(violation: &Violation) -> Option<(String, String)> {
    let message = without_severity(&violation.message);
    let (kind, rest) = message.strip_prefix(PREFIX)?.split_once(": ")?;
    let item = rest.split_once(". ").map_or(rest, |(item, _)| item);
    Some((format!("{PREFIX}{kind}"), shortened(item)))
}

impl State {
    pub(in crate::shell) fn list_price_cliffs(&mut self) {
        let Some(engine) = self.engine.as_ref() else { return };
        let Some(house) = engine.project.as_ref().and_then(|project| choice::read(&project.file)).map(|choice| choice.house()) else { return };
        let Some((_, board)) = engine.design().board.as_ref() else { return };
        let markers: Vec<PcbMarker> = price_cliffs(house, board)
            .into_iter()
            .map(|cliff| PcbMarker {
                uuid: Kiid::random(),
                code: DrcCode::GenericWarning,
                message: format!("{}: {}. {}. To drop back to the standard price use {}", cliff.kind.title(), cliff.item, cliff.why, cliff.back),
                items: cliff.ids,
                position: cliff.at,
                layer: cliff.layer.0,
            })
            .collect();
        if !markers.is_empty() {
            self.list_injected_markers(markers);
        }
    }
}

pub(in crate::shell) fn scene(s: &mut State) {
    use kelvin_engine::core::Call;
    use kelvin_engine::fab::stackup::Preset;
    if let Some(project) = s.engine.as_mut().and_then(|engine| engine.project.as_mut()) {
        choice::write(&mut project.file, Preset::find("jlcpcb-2").expect("the JLCPCB 2 layer preset"));
    }
    let via = "(via (at 60 40) (size 0.4) (drill 0.15) (layers \"F.Cu\" \"B.Cu\") (net \"\") (uuid \"eeeeeeee-0000-4000-8000-000000000601\"))";
    s.engine_call(Call { command: "item.add".into(), args: serde_json::json!({ "document": "pic_programmer.kicad_pcb", "text": via }) });
    crate::shell::workspace::scenes::split_checks(s);
    s.ui.selected_violation = s.doc.violations.iter().find(|violation| violation.message.contains("Price cliff: small holes")).map(|violation| violation.id);
}
