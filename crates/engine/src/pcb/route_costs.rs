use serde_json::{Map, Value, json};

use crate::project::project_file::ProjectFile;

const KEY: &str = "kelvin.route_costs";
const VIA_MM: &str = "via_mm";
const ACROSS_PERCENT: &str = "across_percent";
const DEFAULT_VIA_MM: f64 = 30.0;
const DEFAULT_DIRECTED_VIA_MM: f64 = 10.0;
const DEFAULT_ACROSS_PERCENT: u32 = 100;
pub const MOST_VIA_MM: f64 = 200.0;
pub const MOST_ACROSS_PERCENT: u32 = 1_000;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RouteCosts {
    pub via_mm: Option<f64>,
    pub across_percent: Option<u32>,
}

impl RouteCosts {
    pub fn read(project: Option<&ProjectFile>) -> RouteCosts {
        let row = project.and_then(|file| file.get(KEY)).and_then(Value::as_object);
        let number = |name: &str| row.and_then(|row| row.get(name)).and_then(Value::as_f64);
        RouteCosts {
            via_mm: number(VIA_MM).map(|mm| mm.clamp(0.0, MOST_VIA_MM)),
            across_percent: number(ACROSS_PERCENT).map(|percent| percent.clamp(0.0, f64::from(MOST_ACROSS_PERCENT)) as u32),
        }
    }

    pub fn write(self, project: &mut ProjectFile) {
        let mut row = Map::new();
        if let Some(mm) = self.via_mm {
            row.insert(VIA_MM.to_owned(), json!(mm));
        }
        if let Some(percent) = self.across_percent {
            row.insert(ACROSS_PERCENT.to_owned(), json!(percent));
        }
        if row.is_empty() {
            project.remove(KEY);
        } else {
            project.set(KEY, Value::Object(row));
        }
    }

    pub fn usual_via_mm(directed: bool) -> f64 {
        if directed { DEFAULT_DIRECTED_VIA_MM } else { DEFAULT_VIA_MM }
    }

    pub fn via_mm(self, directed: bool) -> f64 {
        self.via_mm.unwrap_or(Self::usual_via_mm(directed))
    }

    pub fn across_percent(self) -> u32 {
        self.across_percent.unwrap_or(DEFAULT_ACROSS_PERCENT)
    }
}
