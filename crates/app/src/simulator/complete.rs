use super::view::SPICE_FUNCTIONS;

const MOST: usize = 6;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    pub label: String,
    pub insert: String,
    pub start: usize,
}

fn vector_name(signal: &str) -> &str {
    signal.split(" (").next().unwrap_or(signal)
}

pub fn completions(text: &str, signals: &[String]) -> Vec<Completion> {
    let boundaries: Vec<usize> = std::iter::once(0).chain(text.char_indices().filter(|(_, c)| " +-*^,(<>=!&|".contains(*c)).map(|(at, c)| at + c.len_utf8())).collect();
    let candidates = signals
        .iter()
        .map(|signal| (vector_name(signal).to_owned(), vector_name(signal).to_owned()))
        .chain(SPICE_FUNCTIONS.iter().map(|function| ((*function).to_owned(), format!("{}(", function.split('(').next().unwrap_or(function)))));
    let mut found: Vec<Completion> = Vec::new();
    for (label, insert) in candidates {
        let start = boundaries.iter().copied().find(|&start| {
            let typed = &text[start..];
            !typed.is_empty() && insert.len() > typed.len() && insert.to_lowercase().starts_with(&typed.to_lowercase())
        });
        if let Some(start) = start.filter(|_| !found.iter().any(|known| known.insert == insert)) {
            found.push(Completion { label, insert, start });
        }
        if found.len() == MOST {
            break;
        }
    }
    found
}
