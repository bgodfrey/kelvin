use crate::pcb::footprint::Footprint;

#[derive(Debug, Clone, Copy)]
pub struct Glob<'a>(pub &'a str);

impl Glob<'_> {
    pub(super) fn names_pad(&self, footprint: &Footprint, pad: &str) -> bool {
        self.matches(if self.0.contains('.') { pad } else { footprint.reference() })
    }

    pub fn matches(&self, text: &str) -> bool {
        if self.0.is_ascii() && text.is_ascii() && !self.0.contains(['*', '?']) {
            return self.0.eq_ignore_ascii_case(text);
        }
        let pattern: Vec<char> = self.0.to_lowercase().chars().collect();
        let text: Vec<char> = text.to_lowercase().chars().collect();
        let (mut p, mut t, mut star, mut mark) = (0, 0, None, 0);
        while t < text.len() {
            if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
                p += 1;
                t += 1;
            } else if p < pattern.len() && pattern[p] == '*' {
                star = Some(p);
                mark = t;
                p += 1;
            } else if let Some(s) = star {
                p = s + 1;
                mark += 1;
                t = mark;
            } else {
                return false;
            }
        }
        pattern[p..].iter().all(|&c| c == '*')
    }
}
