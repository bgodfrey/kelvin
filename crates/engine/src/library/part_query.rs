use super::LibraryManager;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartKind {
    Resistor,
    Capacitor,
    Inductor,
}

impl PartKind {
    pub fn name(self) -> &'static str {
        match self {
            PartKind::Resistor => "Resistor",
            PartKind::Capacitor => "Capacitor",
            PartKind::Inductor => "Inductor",
        }
    }

    pub fn letter(self) -> &'static str {
        match self {
            PartKind::Resistor => "R",
            PartKind::Capacitor => "C",
            PartKind::Inductor => "L",
        }
    }

    fn unit(self) -> &'static str {
        match self {
            PartKind::Resistor => "Ω",
            PartKind::Capacitor => "F",
            PartKind::Inductor => "H",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartChoice {
    pub kind: PartKind,
    pub symbol: String,
    pub footprint: String,
    pub value: Option<String>,
    pub label: String,
    pub availability: Availability,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Checking,
    MissingSymbol,
    MissingFootprint,
    Ready,
}

impl PartChoice {
    pub fn resolve(&mut self, libraries: &LibraryManager, symbol: bool) {
        self.availability = if symbol && libraries.symbol(&self.symbol).is_err() {
            Availability::MissingSymbol
        } else if libraries.footprint(&self.footprint).is_err() {
            Availability::MissingFootprint
        } else {
            Availability::Ready
        };
    }
}

struct Package {
    imperial: &'static str,
    metric: &'static str,
    size: &'static str,
}

const PACKAGES: [Package; 10] = [
    Package { imperial: "01005", metric: "0402", size: "0.4 × 0.2 mm" },
    Package { imperial: "0201", metric: "0603", size: "0.6 × 0.3 mm" },
    Package { imperial: "0402", metric: "1005", size: "1.0 × 0.5 mm" },
    Package { imperial: "0603", metric: "1608", size: "1.6 × 0.8 mm" },
    Package { imperial: "0805", metric: "2012", size: "2.0 × 1.25 mm" },
    Package { imperial: "1206", metric: "3216", size: "3.2 × 1.6 mm" },
    Package { imperial: "1210", metric: "3225", size: "3.2 × 2.5 mm" },
    Package { imperial: "1812", metric: "4532", size: "4.5 × 3.2 mm" },
    Package { imperial: "2010", metric: "5025", size: "5.0 × 2.5 mm" },
    Package { imperial: "2512", metric: "6332", size: "6.3 × 3.2 mm" },
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum System {
    Imperial,
    Metric,
}

struct Value {
    typed: String,
    shown: String,
    kinds: Vec<PartKind>,
}

fn value_of(token: &str) -> Option<Value> {
    let lower = token.to_lowercase();
    let (body, unit) = [("ohms", PartKind::Resistor), ("ohm", PartKind::Resistor), ("ω", PartKind::Resistor), ("f", PartKind::Capacitor), ("h", PartKind::Inductor)]
        .iter()
        .find_map(|&(suffix, kind)| {
            lower.strip_suffix(suffix)?;
            let (end, _) = token.char_indices().rev().nth(suffix.chars().count() - 1)?;
            Some((&token[..end], Some(kind)))
        })
        .unwrap_or((token, None));
    let whole = body.find(|c: char| !c.is_ascii_digit()).unwrap_or(body.len());
    if whole == 0 {
        return None;
    }
    let mut end = whole;
    if let Some(fraction) = body[end..].strip_prefix('.') {
        let digits = fraction.find(|c: char| !c.is_ascii_digit()).unwrap_or(fraction.len());
        if digits == 0 {
            return None;
        }
        end += 1 + digits;
    }
    let mut number = body[..end].to_string();
    let mut prefix = None;
    let mut rest = body[end..].chars();
    if let Some(mark) = rest.next() {
        let after = rest.as_str();
        if !after.is_empty() {
            if number.contains('.') || !after.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            number = format!("{number}.{after}");
        }
        prefix = Some(match mark {
            'p' | 'n' | 'm' | 'M' | 'G' => mark,
            'u' | 'µ' | 'μ' => 'µ',
            'k' | 'K' => 'k',
            'R' | 'r' => 'R',
            _ => return None,
        });
    }
    let kinds = match (unit, prefix) {
        (Some(PartKind::Capacitor | PartKind::Inductor), Some('R' | 'k' | 'M' | 'G')) => return None,
        (Some(kind), _) => vec![kind],
        (None, Some('k' | 'M' | 'G' | 'R')) => vec![PartKind::Resistor],
        (None, Some('p')) => vec![PartKind::Capacitor],
        (None, Some('n' | 'µ')) => vec![PartKind::Capacitor, PartKind::Inductor],
        _ => Vec::new(),
    };
    let shown = prefix.filter(|&p| p != 'R').map(String::from).unwrap_or_default();
    Some(Value { typed: token.to_string(), shown: format!("{number} {shown}"), kinds })
}

fn kind_word(word: &str) -> Option<PartKind> {
    match word {
        "r" | "res" | "resistor" => Some(PartKind::Resistor),
        "c" | "cap" | "capacitor" => Some(PartKind::Capacitor),
        "l" | "ind" | "inductor" => Some(PartKind::Inductor),
        _ => None,
    }
}

struct Query {
    kinds: Vec<PartKind>,
    value: Option<Value>,
    packages: Vec<(usize, System)>,
}

fn parse(text: &str) -> Option<Query> {
    let (mut kind, mut value, mut code, mut system) = (None, None, None, None);
    for token in text.split_whitespace() {
        let word = token.to_lowercase();
        let (stem, suffix) = match (word.strip_suffix("metric"), word.strip_suffix("imperial")) {
            (Some(stem), _) => (stem, Some(System::Metric)),
            (_, Some(stem)) => (stem, Some(System::Imperial)),
            _ => (word.as_str(), None),
        };
        if PACKAGES.iter().any(|p| p.imperial == stem || p.metric == stem) {
            if code.replace(stem.to_string()).is_some() {
                return None;
            }
            if system.is_some() && suffix.is_some() && system != suffix {
                return None;
            }
            system = system.or(suffix);
        } else if stem.is_empty() {
            if system.is_some() && system != suffix {
                return None;
            }
            system = suffix;
        } else if let Some(found) = kind_word(&word) {
            if kind.replace(found).is_some() {
                return None;
            }
        } else if value.replace(value_of(token)?).is_some() {
            return None;
        }
    }
    let code = code?;
    let kinds = match (kind, &value) {
        (Some(kind), Some(value)) if value.kinds.is_empty() || value.kinds.contains(&kind) => vec![kind],
        (Some(_), Some(_)) => return None,
        (Some(kind), None) => vec![kind],
        (None, Some(value)) => value.kinds.clone(),
        (None, None) => return None,
    };
    let packages: Vec<(usize, System)> = [System::Imperial, System::Metric]
        .into_iter()
        .filter(|&wanted| system.is_none_or(|asked| asked == wanted))
        .filter_map(|wanted| PACKAGES.iter().position(|p| code == if wanted == System::Imperial { p.imperial } else { p.metric }).map(|at| (at, wanted)))
        .collect();
    (!kinds.is_empty() && !packages.is_empty()).then_some(Query { kinds, value, packages })
}

pub fn part_choices(text: &str) -> Vec<PartChoice> {
    let Some(query) = parse(text) else { return Vec::new() };
    let mut choices = Vec::new();
    for &kind in &query.kinds {
        let letter = kind.letter();
        for &(at, system) in &query.packages {
            let package = &PACKAGES[at];
            let library = format!("{}_SMD", kind.name());
            let name = format!("{letter}_{}_{}Metric", package.imperial, package.metric);
            let written = match system {
                System::Imperial => format!("{} imperial", package.imperial),
                System::Metric => format!("{} metric", package.metric),
            };
            let value = query.value.as_ref().map(|value| format!("{}{} · ", value.shown, kind.unit()));
            let package_label = format!("{written} · {}", package.size);
            choices.push(PartChoice {
                kind,
                symbol: format!("Device:{letter}"),
                value: query.value.as_ref().map(|value| value.typed.clone()),
                label: format!("{}{package_label}", value.unwrap_or_default()),
                availability: Availability::Checking,
                footprint: format!("{library}:{name}"),
            });
        }
    }
    choices
}
