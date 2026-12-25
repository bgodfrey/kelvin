// Port of KiCad 10.0.8 common/env_vars.cpp and KIwxExpandEnvVars in common/common.cpp.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

pub const KICAD_MAJOR_VERSION: u32 = 10;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Environment {
    pub variables: BTreeMap<String, String>,
}

pub fn versioned_env_var_name(base_name: &str) -> String {
    format!("KICAD{KICAD_MAJOR_VERSION}_{base_name}")
}

pub fn is_versioned_env_var(name: &str, base_name: &str) -> bool {
    let suffix = format!("_{base_name}");
    let Some(version) = name.strip_prefix("KICAD").and_then(|rest| rest.strip_suffix(suffix.as_str())) else { return false };
    !version.is_empty() && version.chars().all(|c| c.is_ascii_digit())
}

pub(super) const CLI_ENV: &str = "KICAD_CLI";

pub fn install_bin_dir() -> Option<PathBuf> {
    PathBuf::from(std::env::var_os(CLI_ENV)?).parent().map(PathBuf::from)
}

pub fn stock_data_dir() -> Option<PathBuf> {
    super::paths::process_sources(super::paths::find_stock_data_path)
}

impl Environment {
    pub fn new() -> Environment {
        Environment::default()
    }

    pub fn from_process() -> Environment {
        let mut environment = Environment { variables: std::env::vars().collect() };
        if let Some(stock) = stock_data_dir() {
            environment.set_stock_defaults(&stock);
        }
        environment
    }

    pub fn set_stock_defaults(&mut self, stock: &Path) {
        for (base_name, folder) in [("SYMBOL_DIR", "symbols"), ("FOOTPRINT_DIR", "footprints"), ("3DMODEL_DIR", "3dmodels"), ("TEMPLATE_DIR", "template"), ("DESIGN_BLOCK_DIR", "blocks")]
        {
            let path_with_sep = format!("{}{}", stock.join(folder).to_string_lossy(), std::path::MAIN_SEPARATOR);
            self.variables.entry(versioned_env_var_name(base_name)).or_insert(path_with_sep);
        }
    }

    pub fn set(&mut self, name: &str, value: &str) {
        self.variables.insert(name.to_string(), value.to_string());
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.variables.get(name).map(String::as_str)
    }

    pub fn expand(&self, text: &str, allow_escapes: bool) -> String {
        self.expand_once(text, allow_escapes, &mut None)
    }

    fn versioned(&self, base_name: &str) -> Option<&str> {
        self.get(&versioned_env_var_name(base_name))
    }

    fn expand_once(&self, text: &str, allow_escapes: bool, seen: &mut Option<HashSet<String>>) -> String {
        if let Some(seen) = seen
            && !seen.insert(text.to_string())
        {
            return text.to_string();
        }

        let chars: Vec<char> = text.chars().collect();
        let length = chars.len();
        let mut result = String::with_capacity(length);
        let mut n = 0;
        while n < length {
            let mut current = chars[n];
            match current {
                '%' | '$' if current == '$' || cfg!(windows) => {
                    let bracket = if current == '%' {
                        Bracket::Windows
                    } else if n == length - 1 {
                        Bracket::None
                    } else {
                        match chars[n + 1] {
                            '(' => Bracket::Normal,
                            '{' => Bracket::Curly,
                            _ => Bracket::None,
                        }
                    };
                    if matches!(bracket, Bracket::Normal | Bracket::Curly) {
                        n += 1;
                        current = chars[n];
                    }

                    let mut m = n + 1;
                    if m >= length {
                        n += 1;
                        continue;
                    }
                    let mut after_name = chars[m];
                    while after_name.is_alphanumeric() || after_name == '_' || after_name == ':' {
                        m += 1;
                        if m == length {
                            after_name = '\0';
                            break;
                        }
                        after_name = chars[m];
                    }

                    let name: String = chars[n + 1..m].iter().collect();
                    let expanded = self.expand_name(&name, &mut result);
                    let spelled_out = |result: &mut String| {
                        if bracket.opens_with_dollar() {
                            result.push(chars[n - 1]);
                        }
                        result.push(current);
                        result.push_str(&name);
                    };
                    if expanded == Expansion::Unknown {
                        spelled_out(&mut result);
                    }
                    if expanded == Expansion::Wildcard && bracket != Bracket::None {
                        spelled_out(&mut result);
                    }

                    if bracket != Bracket::None && m != length && after_name == bracket.close() {
                        if expanded != Expansion::Done {
                            result.push(bracket.close());
                        }
                        m += 1;
                    }
                    n = m;
                    continue;
                }
                '\\' if allow_escapes && n + 1 < length && matches!(chars[n + 1], '%' | '$') => {
                    n += 1;
                    result.push(chars[n]);
                }
                other => result.push(other),
            }
            n += 1;
        }

        let first = result.find(['{', '(', '%']);
        let last = result.rfind(['}', ')', '%']);
        match (first, last) {
            (Some(first), Some(last)) if first != last => {
                let mut again = Some(seen.take().unwrap_or_default());
                let expanded = self.expand_once(&result, allow_escapes, &mut again);
                *seen = again;
                expanded
            }
            _ => result,
        }
    }

    fn expand_name(&self, name: &str, result: &mut String) -> Expansion {
        if let Some(value) = self.get(name) {
            result.push_str(value);
            return Expansion::Done;
        }
        let base_name = if name.contains("KISYS3DMOD") || is_versioned_env_var(name, "3DMODEL_DIR") {
            "3DMODEL_DIR"
        } else if name == "KICAD_SYMBOL_DIR" || is_versioned_env_var(name, "SYMBOL_DIR") {
            "SYMBOL_DIR"
        } else if is_versioned_env_var(name, "FOOTPRINT_DIR") {
            "FOOTPRINT_DIR"
        } else if is_versioned_env_var(name, "3RD_PARTY") {
            "3RD_PARTY"
        } else {
            return Expansion::Unknown;
        };
        match self.versioned(base_name) {
            Some(value) => {
                result.push_str(value);
                Expansion::Done
            }
            None => Expansion::Wildcard,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bracket {
    None,
    Normal,
    Curly,
    Windows,
}

impl Bracket {
    fn close(self) -> char {
        match self {
            Bracket::Normal => ')',
            Bracket::Curly => '}',
            Bracket::Windows => '%',
            Bracket::None => '\0',
        }
    }

    fn opens_with_dollar(self) -> bool {
        matches!(self, Bracket::Normal | Bracket::Curly)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expansion {
    Done,
    Unknown,
    Wildcard,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn environment() -> Environment {
        let mut environment = Environment::new();
        environment.set("KIPRJMOD", "/work/board");
        environment.set("KICAD10_SYMBOL_DIR", "/share/symbols");
        environment
    }

    #[test]
    fn env_expand_cases() {
        let cases: [(&str, fn()); 2] = [
            ("expands_known_variables_and_keeps_unknown_ones", || {
                let environment = environment();
                assert_eq!(environment.expand("${KIPRJMOD}/a.kicad_sym", true), "/work/board/a.kicad_sym");
                assert_eq!(environment.expand("$(KIPRJMOD)/x", true), "/work/board/x");
                assert_eq!(environment.expand("${NOPE}/a", true), "${NOPE}/a");
                assert_eq!(environment.expand("\\${NOPE}", true), "${NOPE}");
            }),
            ("older_versioned_names_map_to_the_current_directory", || {
                let environment = environment();
                assert_eq!(environment.expand("${KICAD8_SYMBOL_DIR}/Device.kicad_sym", true), "/share/symbols/Device.kicad_sym");
                assert_eq!(environment.expand("${KICAD_SYMBOL_DIR}/x", true), "/share/symbols/x");
                assert_eq!(environment.expand("${KICAD9_FOOTPRINT_DIR}/x", true), "${KICAD9_FOOTPRINT_DIR}/x");
            }),
        ];
        crate::test_ref::run_cases(&cases);
    }

    #[test]
    fn the_stock_defaults_name_the_five_folders_of_the_stock_data_with_a_trailing_separator() {
        let mut environment = Environment::new();
        environment.set_stock_defaults(Path::new("/opt/kelvin/share/kicad"));
        let separator = std::path::MAIN_SEPARATOR;
        for (name, folder) in [("SYMBOL_DIR", "symbols"), ("FOOTPRINT_DIR", "footprints"), ("3DMODEL_DIR", "3dmodels"), ("TEMPLATE_DIR", "template"), ("DESIGN_BLOCK_DIR", "blocks")] {
            let value = environment.get(&versioned_env_var_name(name)).expect("the variable is set");
            assert!(value.ends_with(&format!("{folder}{separator}")), "{name}: {value}");
        }
    }

}
