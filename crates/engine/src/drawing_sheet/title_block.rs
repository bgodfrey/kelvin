// Port of KiCad 10.0.8 common/title_block.cpp and include/title_block.h, and of the project text variables of common/project.cpp.
use std::collections::HashMap;
use std::path::Path;

use crate::font::strings::{expand_text_vars, ExpandFlags};
use crate::project::platform::LocalTime;
use crate::text_eval::vcs;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TitleBlock {
    pub title: String,
    pub date: String,
    pub revision: String,
    pub company: String,
    pub comments: [String; 9],
}

impl TitleBlock {
    pub fn comment(&self, index: usize) -> &str {
        self.comments.get(index).map_or("", String::as_str)
    }

    pub fn is_empty(&self) -> bool {
        self.title.is_empty() && self.date.is_empty() && self.revision.is_empty() && self.company.is_empty() && self.comments.iter().all(String::is_empty)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Clock {
    pub date: String,
    pub time_hh_mm_ss: String,
    pub time_locale: String,
}

impl Clock {
    pub fn from_unix_seconds(seconds: i64) -> Clock {
        let days = seconds.div_euclid(86_400);
        let second_of_day = seconds.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days);
        let (hour, minute, second) = (second_of_day / 3600, second_of_day / 60 % 60, second_of_day % 60);
        Clock {
            date: format!("{year:04}-{month:02}-{day:02}"),
            time_hh_mm_ss: format!("{hour:02}h{minute:02}m{second:02}s"),
            time_locale: format!("{hour:02}:{minute:02}:{second:02}"),
        }
    }

    pub fn now() -> Clock {
        Clock::from_unix_seconds(LocalTime::now().ticks())
    }
}

pub fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 };
    (year_of_era + era * 400 + i64::from(month <= 2), month, day)
}

pub fn environment_text_var(token: &mut String, project_file: &Path) -> bool {
    let value = match token.as_str() {
        "CURRENT_DATE" => Clock::now().date,
        "CURRENT_TIME_HH_MM_SS" => Clock::now().time_hh_mm_ss,
        "CURRENT_TIME_LOCALE" => Clock::now().time_locale,
        "VCSHASH" => vcs::current_hash(project_file, false),
        "VCSSHORTHASH" => vcs::current_hash(project_file, true),
        _ => return false,
    };
    *token = value;
    true
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectVars {
    pub name: String,
    pub text_vars: HashMap<String, String>,
    pub vcs_hash: String,
    pub vcs_short_hash: String,
}

impl ProjectVars {
    pub fn text_var_resolver(&self, token: &mut String, clock: &Clock) -> bool {
        let value = match token.as_str() {
            "PROJECTNAME" => self.name.clone(),
            "CURRENT_DATE" => clock.date.clone(),
            "CURRENT_TIME_HH_MM_SS" => clock.time_hh_mm_ss.clone(),
            "CURRENT_TIME_LOCALE" => clock.time_locale.clone(),
            "VCSHASH" => self.vcs_hash.clone(),
            "VCSSHORTHASH" => self.vcs_short_hash.clone(),
            other => match self.text_vars.get(other) {
                Some(value) => value.clone(),
                None => return false,
            },
        };
        *token = value;
        true
    }

    pub fn expand(&self, source: &str, clock: &Clock, flags: ExpandFlags) -> String {
        expand_text_vars(source, Some(&|token| self.text_var_resolver(token, clock)), flags, 0)
    }
}

pub fn contextual_text_vars(vars: &mut Vec<String>) {
    if vars.iter().any(|var| var == "ISSUE_DATE") {
        return;
    }
    vars.extend(
        ["ISSUE_DATE", "CURRENT_DATE", "CURRENT_TIME_LOCALE", "CURRENT_TIME_HH_MM_SS", "REVISION", "TITLE", "COMPANY"]
            .into_iter()
            .map(String::from)
            .chain((1..=9).map(|n| format!("COMMENT{n}"))),
    );
}

impl TitleBlock {
    pub fn text_var_resolver(&self, token: &mut String, project: &ProjectVars, clock: &Clock, flags: ExpandFlags) -> bool {
        let original = token.clone();
        let mut updated = true;
        match original.as_str() {
            "ISSUE_DATE" => *token = self.date.clone(),
            "CURRENT_DATE" => *token = clock.date.clone(),
            "CURRENT_TIME_HH_MM_SS" => *token = clock.time_hh_mm_ss.clone(),
            "CURRENT_TIME_LOCALE" => *token = clock.time_locale.clone(),
            "REVISION" => *token = self.revision.clone(),
            "TITLE" => *token = self.title.clone(),
            "COMPANY" => *token = self.company.clone(),
            other => match other.strip_prefix("COMMENT").map(str::as_bytes) {
                Some([digit @ b'1'..=b'9']) => *token = self.comment(usize::from(digit - b'1')).to_string(),
                _ => updated = false,
            },
        }
        if !updated {
            return false;
        }
        if original == "CURRENT_DATE" {
            *token = clock.date.clone();
        } else {
            *token = project.expand(token, clock, flags);
        }
        *token != format!("${{{original}}}")
    }
}
