// Port of wxWidgets 3.3.3 src/common/fileconf.cpp (wxFileConfig::Parse, FilterInValue, FilterInEntryName, SetPath,
// FindEntry, FindSubgroup, GetNextGroup, GetNextEntry, DeleteEntry, DoReadString, DoReadLong), src/common/config.cpp
// (wxConfigBase::Read, DoReadBool, DoReadDouble, wxExpandEnvVars) and src/common/arrstr.cpp (wxSplit), with the names
// case-insensitive as wxCONFIG_CASE_SENSITIVE is 0.
// wxWidgets is distributed under the wxWindows Library Licence, Version 3.1.

struct Group {
    name: String,
    parent: Option<usize>,
    entries: Vec<(String, String)>,
    groups: Vec<usize>,
}

pub struct WxFileConfig {
    groups: Vec<Group>,
    current: usize,
    project_dir: String,
}

use crate::ctext::eq_ignore_case as same_name;

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r')
}

fn filter_in_entry_name(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some(escaped) => result.push(escaped),
                None => break,
            }
        } else {
            result.push(c);
        }
    }
    result
}

fn filter_in_value(text: &str) -> String {
    let unquoted = text.strip_prefix('"');
    let mut result = String::with_capacity(text.len());
    let mut chars = unquoted.unwrap_or(text).chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n') => result.push('\n'),
                Some('r') => result.push('\r'),
                Some('t') => result.push('\t'),
                Some(escaped @ ('\\' | '"')) => result.push(escaped),
                _ => {}
            },
            '"' if unquoted.is_some() => {}
            _ => result.push(c),
        }
    }
    result
}

fn split_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(['\n', '\r']) {
        let (line, ending) = rest.split_at(at);
        lines.push(line);
        rest = ending.strip_prefix("\r\n").unwrap_or(&ending[1..]);
    }
    if !rest.is_empty() {
        lines.push(rest);
    }
    lines
}

fn split_at_unescaped(text: &str, separator: char) -> Option<(&str, &str)> {
    let mut escaped = false;
    let (at, _) = text.char_indices().find(|&(_, c)| {
        let found = !escaped && c == separator;
        escaped = !escaped && c == '\\';
        found
    })?;
    Some((&text[..at], &text[at + separator.len_utf8()..]))
}

pub fn split(text: &str, separator: char) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == separator {
            tokens.push(std::mem::take(&mut current));
        } else if c == '\\' {
            let Some(next) = chars.next() else {
                current.push(c);
                break;
            };
            if next != separator && next != '\\' {
                current.push(c);
            }
            current.push(next);
        } else {
            current.push(c);
        }
    }
    if !text.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn to_long(text: &str) -> Option<i32> {
    let trimmed = text.trim_end_matches(is_space).trim_start_matches(is_space);
    let digits = trimmed.strip_prefix('+').unwrap_or(trimmed);
    if digits.starts_with(['+', '-']) && trimmed.starts_with('+') {
        return None;
    }
    if cfg!(windows) { digits.parse::<i32>().ok() } else { digits.parse::<i64>().ok().map(|long| long as i32) }
}

fn to_c_double(text: &str) -> Option<f64> {
    let trimmed = text.trim_start_matches(is_space);
    let number = trimmed.strip_prefix('+').unwrap_or(trimmed);
    if number.is_empty() || number.starts_with(['+', '-']) && trimmed.starts_with('+') {
        return None;
    }
    number.parse::<f64>().ok()
}

impl WxFileConfig {
    pub fn parse(text: &str, project_dir: &str) -> WxFileConfig {
        let mut config = WxFileConfig {
            groups: vec![Group { name: String::new(), parent: None, entries: Vec::new(), groups: Vec::new() }],
            current: 0,
            project_dir: project_dir.to_string(),
        };
        for line in split_lines(text) {
            let line = line.trim_start_matches(is_space);
            if line.is_empty() || line.starts_with([';', '#']) {
                continue;
            }
            if let Some(header) = line.strip_prefix('[') {
                if let Some((name, _)) = split_at_unescaped(header, ']') {
                    config.set_path(&format!("/{}", filter_in_entry_name(name)));
                }
                continue;
            }
            let Some((key, value)) = split_at_unescaped(line, '=') else { continue };
            let key = filter_in_entry_name(key.trim_end_matches(is_space));
            let value = filter_in_value(value.trim_start_matches(is_space));
            let group = &mut config.groups[config.current];
            match group.entries.iter_mut().find(|(name, _)| same_name(name, &key)) {
                Some(entry) => entry.1 = value,
                None => group.entries.push((key, value)),
            }
        }
        config.current = 0;
        config
    }

    fn subgroup(&self, of: usize, name: &str) -> Option<usize> {
        self.groups[of].groups.iter().copied().find(|&child| same_name(&self.groups[child].name, name))
    }

    pub fn set_path(&mut self, path: &str) {
        let mut at = if path.starts_with('/') { 0 } else { self.current };
        for part in path.split('/') {
            match part {
                "" | "." => {}
                ".." => at = self.groups[at].parent.unwrap_or(at),
                name => {
                    at = match self.subgroup(at, name) {
                        Some(child) => child,
                        None => {
                            self.groups.push(Group { name: name.to_string(), parent: Some(at), entries: Vec::new(), groups: Vec::new() });
                            let child = self.groups.len() - 1;
                            self.groups[at].groups.push(child);
                            child
                        }
                    };
                }
            }
        }
        self.current = at;
    }

    pub fn group_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.groups[self.current].groups.iter().map(|&child| self.groups[child].name.clone()).collect();
        names.sort_by_key(|name| name.to_lowercase());
        names
    }

    pub fn entry_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.groups[self.current].entries.iter().map(|(name, _)| name.clone()).collect();
        names.sort_by_key(|name| name.to_lowercase());
        names
    }

    pub fn delete_entry(&mut self, key: &str, group_if_empty_also: bool) -> bool {
        let group = &mut self.groups[self.current];
        let Some(index) = group.entries.iter().position(|(name, _)| same_name(name, key)) else { return false };
        group.entries.remove(index);
        if group_if_empty_also && group.entries.is_empty() && group.groups.is_empty() && let Some(parent) = group.parent {
            let deleted = self.current;
            self.groups[parent].groups.retain(|&child| child != deleted);
            self.current = parent;
        }
        true
    }

    fn read_raw(&self, key: &str) -> Option<&str> {
        self.groups[self.current].entries.iter().find(|(name, _)| same_name(name, key)).map(|(_, value)| value.as_str())
    }

    pub fn read_string(&self, key: &str) -> Option<String> {
        self.read_raw(key).map(|value| self.expand_env_vars(value))
    }

    pub fn read_long(&self, key: &str) -> Option<i32> {
        to_long(&self.read_string(key)?)
    }

    pub fn read_bool(&self, key: &str) -> Option<bool> {
        self.read_long(key).map(|value| value != 0)
    }

    pub fn read_double(&self, key: &str) -> Option<f64> {
        to_c_double(&self.read_string(key)?)
    }

    fn env(&self, name: &str) -> Option<String> {
        let project = if cfg!(windows) { name.eq_ignore_ascii_case("KIPRJMOD") } else { name == "KIPRJMOD" };
        if project { Some(self.project_dir.clone()) } else { std::env::var(name).ok() }
    }

    fn expand_env_vars(&self, text: &str) -> String {
        let mut result = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            let after = &rest[c.len_utf8()..];
            if c == '$' || (cfg!(windows) && c == '%') {
                let (opening, close) = match after.chars().next() {
                    _ if c == '%' => ("%", Some('%')),
                    Some('(') => ("$(", Some(')')),
                    Some('{') => ("${", Some('}')),
                    _ => ("$", None),
                };
                let body = &rest[opening.len()..];
                let (name, tail) = body.split_at(body.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(body.len()));
                let closed = close.and_then(|close| tail.strip_prefix(close));
                match self.env(name) {
                    Some(value) => result.push_str(&value),
                    None => {
                        result.push_str(opening);
                        result.push_str(name);
                        result.extend(close.filter(|_| closed.is_some()));
                    }
                }
                rest = closed.unwrap_or(tail);
                continue;
            }
            rest = after;
            if c == '\\' && let Some(escaped @ ('%' | '$')) = after.chars().next() {
                result.push(escaped);
                rest = &after[1..];
            } else {
                result.push(c);
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_lose_their_quotes_and_escapes_and_unknown_variables_stay_as_written() {
        let config = WxFileConfig::parse("top=1\n[Group]\nKey = \"a \\\"b\\\" \\q\"\n[group]\nkey=again\nPlot=${NOT_SET_KELVIN}/x\nHere=${KIPRJMOD}/lib\n", "/project");
        let mut config = config;
        config.set_path("/GROUP");
        assert_eq!(config.read_string("KEY").as_deref(), Some("again"));
        assert_eq!(config.read_string("plot").as_deref(), Some("${NOT_SET_KELVIN}/x"));
        assert_eq!(config.read_string("here").as_deref(), Some("/project/lib"));
        let quoted = WxFileConfig::parse("k=\"a \\\"b\\\" \\q\"\n", "");
        assert_eq!(quoted.read_string("k").as_deref(), Some("a \"b\" "));
        assert_eq!(split("a\\:b:c", ':'), ["a:b", "c"]);
        assert_eq!(split("uuid:", ':'), ["uuid", ""]);
    }

}
