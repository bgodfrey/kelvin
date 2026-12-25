// Port of KiCad 10.0.8 common/jobs/job.cpp (JOB::ResolveOutputPath, GetFullOutputPath) and common/common.cpp
// (ExpandPathVariables, ExpandEnvVarSubstitutions).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::drawing_sheet::Clock;
use crate::font::strings::{ExpandFlags, expand_text_vars};

use super::params::JobBase;

const WINDOWS: bool = cfg!(windows);

#[derive(Clone, Copy, PartialEq)]
enum Bracket {
    None,
    Normal,
    Curly,
    Windows,
}

fn closing(bracket: Bracket) -> char {
    match bracket {
        Bracket::Normal => ')',
        Bracket::Curly => '}',
        _ => '%',
    }
}

fn expand_env_vars(text: &str, variables: &BTreeMap<String, String>, seen: Option<&mut BTreeSet<String>>, allow_escapes: bool) -> String {
    let mut local = BTreeSet::new();
    let seen = seen.unwrap_or(&mut local);
    if !seen.insert(text.to_string()) {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let length = chars.len();
    let mut result = String::new();
    let mut n = 0;
    while n < length {
        let c = chars[n];
        if c == '$' || (WINDOWS && c == '%') {
            let mut marker = c;
            let bracket = if WINDOWS && c == '%' {
                Bracket::Windows
            } else if n == length - 1 {
                Bracket::None
            } else {
                match chars[n + 1] {
                    '(' => {
                        n += 1;
                        marker = chars[n];
                        Bracket::Normal
                    }
                    '{' => {
                        n += 1;
                        marker = chars[n];
                        Bracket::Curly
                    }
                    _ => Bracket::None,
                }
            };
            let mut m = n + 1;
            if m >= length {
                n += 1;
                continue;
            }
            let mut after = chars[m];
            while after.is_alphanumeric() || after == '_' || after == ':' {
                m += 1;
                if m == length {
                    after = '\0';
                    break;
                }
                after = chars[m];
            }
            let name: String = chars[n + 1..m].iter().collect();
            let expanded = match variables.get(&name).cloned().or_else(|| std::env::var(&name).ok()) {
                Some(value) => {
                    result.push_str(&value);
                    true
                }
                None => {
                    if bracket != Bracket::Windows && bracket != Bracket::None {
                        result.push(chars[n - 1]);
                    }
                    result.push(marker);
                    result.push_str(&name);
                    false
                }
            };
            if bracket != Bracket::None && m != length && after == closing(bracket) {
                if !expanded {
                    result.push(closing(bracket));
                }
                m += 1;
            }
            n = m;
            continue;
        }
        if c == '\\' && allow_escapes && n + 1 < length && (chars[n + 1] == '%' || chars[n + 1] == '$') {
            n += 1;
            result.push(chars[n]);
        } else {
            result.push(c);
        }
        n += 1;
    }
    let first = result.chars().position(|c| matches!(c, '{' | '(' | '%'));
    let last = result.chars().rev().position(|c| matches!(c, '}' | ')' | '%')).map(|from_end| result.chars().count() - 1 - from_end);
    if let (Some(first), Some(last)) = (first, last)
        && first != last
    {
        return expand_env_vars(&result, variables, Some(seen), allow_escapes);
    }
    result
}

pub fn expand_env_substitutions(text: &str, variables: &BTreeMap<String, String>) -> String {
    expand_env_vars(text, variables, None, true)
}

pub fn resolve_uri_by_env_vars(uri: &str, variables: &BTreeMap<String, String>) -> String {
    let resolver = |token: &mut String| match variables.get(token.as_str()) {
        Some(value) => {
            *token = value.clone();
            true
        }
        None => false,
    };
    let uri = expand_text_vars(uri, Some(&resolver), ExpandFlags { for_uri: true, ..ExpandFlags::default() }, 0);
    expand_env_vars(&uri, variables, None, false)
}

pub fn project_path_variables(project: &Path, overrides: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut variables = BTreeMap::new();
    let text_variables = std::fs::read_to_string(project.with_extension("kicad_pro"))
        .ok()
        .and_then(|text| crate::project::json::parse(&text).ok())
        .and_then(|file| file.get("text_variables").cloned());
    if let Some(serde_json::Value::Object(entries)) = text_variables {
        for (name, value) in entries {
            if let Some(value) = value.as_str() {
                variables.insert(name, value.to_string());
            }
        }
    }
    variables.extend(overrides.iter().map(|(name, value)| (name.clone(), value.clone())));
    let clock = Clock::now();
    let name = project.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    for (key, value) in [
        ("PROJECTNAME", name),
        ("CURRENT_DATE", clock.date),
        ("CURRENT_TIME_HH_MM_SS", clock.time_hh_mm_ss),
        ("CURRENT_TIME_LOCALE", clock.time_locale),
        ("ISSUE_DATE", String::new()),
        ("REVISION", String::new()),
        ("TITLE", String::new()),
        ("COMPANY", String::new()),
    ] {
        variables.insert(key.to_string(), value);
    }
    for number in 1..=9 {
        variables.insert(format!("COMMENT{number}"), String::new());
    }
    variables
}

pub fn expand_path_variables(path: &str, variables: &BTreeMap<String, String>) -> String {
    let path = path.replace("\\${", "/${").replace("\\@{", "/@{");
    let resolver = |token: &mut String| match variables.get(token.as_str()) {
        Some(value) => {
            *token = value.clone();
            true
        }
        None => false,
    };
    let path = expand_text_vars(&path, Some(&resolver), ExpandFlags::default(), 0);
    let path = expand_env_vars(&path, variables, None, true);
    if path == "~" || path.starts_with("~/") || path.starts_with("~\\") {
        let home = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_default();
        return format!("{home}{}", &path[1..]);
    }
    path
}

fn is_absolute(path: &str) -> bool {
    path.starts_with('/') || path.starts_with('\\') || path.chars().nth(1) == Some(':')
}

fn native(path: &str) -> String {
    let separator = if WINDOWS { '\\' } else { '/' };
    let mut result = String::new();
    for c in path.chars() {
        let c = if c == '/' || c == '\\' { separator } else { c };
        if c == separator && result.ends_with(separator) && result.chars().count() > 1 {
            continue;
        }
        result.push(c);
    }
    result
}

impl JobBase {
    pub fn resolve_output_path(&self, path: &str) -> String {
        let expanded = expand_path_variables(&path.replace('\\', "/"), &self.path_variables);
        if self.temp_output_directory.is_empty() {
            return expanded;
        }
        let temp = self.temp_output_directory.trim_end_matches(['/', '\\']);
        if self.output_path_is_directory {
            if is_absolute(&expanded) || expanded.is_empty() {
                let mut directory = native(&self.temp_output_directory);
                if !directory.ends_with(['/', '\\']) {
                    directory.push(if WINDOWS { '\\' } else { '/' });
                }
                return directory;
            }
            return native(&format!("{temp}/{expanded}"));
        }
        if is_absolute(&expanded) { native(&expanded) } else { native(&format!("{temp}/{expanded}")) }
    }

    pub fn full_output_path(&self) -> String {
        let path = if self.working_output_path.is_empty() { &self.output_path } else { &self.working_output_path };
        self.resolve_output_path(path)
    }
}
