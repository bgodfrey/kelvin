use super::*;

pub(super) fn language_rows(s: &State) -> Row {
    let mut languages: Vec<Row> = language::languages()
        .map(|(index, language)| {
            let shown = if language == DEFAULT_LABEL { s.tr(language).to_owned() } else { language.to_owned() };
            item_row(s, shown, Target::Language(index), Some(s.is_selected_language(language)))
        })
        .collect();
    if s.partly_translated() {
        let current = language::languages().find(|(_, language)| s.is_selected_language(language)).map_or(0, |(index, _)| index);
        languages.push(Row::Separator);
        languages.push(Row::Item { label: language::PARTLY_TRANSLATED.to_owned(), keys: Vec::new(), disabled: Some("Partly translated"), pick: Pick::Run(Target::Language(current)), checked: None });
    }
    Row::Submenu { title: "Set Language", rows: languages }
}
