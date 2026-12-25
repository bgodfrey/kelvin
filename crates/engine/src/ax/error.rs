use std::fmt;

use serde::{Deserialize, Serialize};

use super::Hint;
use crate::core::{CommandError, PROBLEMS_SHOWN, Problem, problem_sentences};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    NoDesign,
    NoBoard,
    NoSchematic,
    NotFound,
    Ambiguous,
    BadArgument,
    Refused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    BadArgument,
    UnknownName,
    NotFound,
    Ambiguous,
    Refused,
    Permission,
    Approval,
    Busy,
    Deadline,
    Cancelled,
    Limit,
    Io,
    Script,
    Internal,
}

impl From<Fault> for Reason {
    fn from(fault: Fault) -> Reason {
        match fault {
            Fault::NoDesign | Fault::NoBoard | Fault::NoSchematic | Fault::NotFound => Reason::NotFound,
            Fault::Ambiguous => Reason::Ambiguous,
            Fault::BadArgument => Reason::BadArgument,
            Fault::Refused => Reason::Refused,
        }
    }
}

impl From<&CommandError> for Reason {
    fn from(error: &CommandError) -> Reason {
        match error {
            CommandError::UnknownCommand(_) => Reason::UnknownName,
            CommandError::Argument { .. } | CommandError::Arguments(_) | CommandError::Text(_) | CommandError::PropertyOutOfRange { .. } => Reason::BadArgument,
            CommandError::UnknownDocument(_) | CommandError::UnknownItem(_) | CommandError::UnknownProperty(_) => Reason::NotFound,
            CommandError::AmbiguousItem(_) | CommandError::DuplicateItem(_) => Reason::Ambiguous,
            CommandError::InsideItem { .. } | CommandError::Refused(_) | CommandError::ReadOnlyProperty(_) | CommandError::PropertyNotAvailable(_) => Reason::Refused,
            CommandError::Interrupted => Reason::Cancelled,
            CommandError::Internal(_) => Reason::Internal,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Touch {
    Unchanged,
    None,
    Written,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Effects {
    pub memory: Touch,
    pub disk: Touch,
    pub exports: Touch,
}

impl Effects {
    pub const UNTOUCHED: Effects = Effects { memory: Touch::Unchanged, disk: Touch::Unchanged, exports: Touch::None };
    pub const UNKNOWN_OUTPUT: Effects = Effects { memory: Touch::Unchanged, disk: Touch::Unknown, exports: Touch::Unknown };
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detail {
    pub reason: Reason,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub operation: String,
    pub effects: Effects,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<Problem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<String>,
}

impl Detail {
    pub fn new(reason: Reason, operation: &str, effects: Effects) -> Detail {
        let stop = match reason {
            Reason::Permission => "only the user can grant this access; ask them",
            Reason::Approval => "the user decides whether to accept the proposed changes",
            Reason::Busy => "another run holds the design; send this again after it ends",
            Reason::Limit => "split the work into smaller runs",
            Reason::Io => "inspect the output folder and fix the cause before a retry",
            Reason::Script => "fix the script before running it again",
            Reason::Internal => "report this as a Kelvin bug and inspect the design before any retry",
            Reason::Refused => "the call is refused as given",
            Reason::BadArgument | Reason::UnknownName | Reason::NotFound | Reason::Ambiguous | Reason::Deadline | Reason::Cancelled => "",
        };
        let next = match reason {
            Reason::BadArgument if operation.contains('.') => Some(format!("kelvin.help({operation:?})")),
            Reason::BadArgument | Reason::UnknownName => Some("kelvin.commands()".to_string()),
            Reason::NotFound => Some("kelvin.summary()".to_string()),
            Reason::Ambiguous => Some("kelvin.find({kind: \"part\"})".to_string()),
            Reason::Deadline | Reason::Cancelled => Some("kelvin.changes()".to_string()),
            _ => None,
        };
        let stop = (!stop.is_empty()).then(|| stop.to_string());
        Detail { reason, operation: operation.to_string(), effects, problems: Vec::new(), total: None, candidates: Vec::new(), next, stop }
    }

    pub fn command(error: &CommandError, operation: &str) -> Detail {
        let reason = Reason::from(error);
        let effects = if reason == Reason::Internal { Effects { memory: Touch::Unknown, ..Effects::UNTOUCHED } } else { Effects::UNTOUCHED };
        Detail::new(reason, operation, effects).problems(error.problems())
    }

    pub fn problems(mut self, mut problems: Vec<Problem>) -> Detail {
        if !problems.is_empty() {
            self.total = Some(problems.len());
            problems.truncate(PROBLEMS_SHOWN);
            self.problems = problems;
        }
        self
    }

    pub fn candidates(mut self, mut candidates: Vec<String>) -> Detail {
        candidates.truncate(PROBLEMS_SHOWN);
        self.candidates = candidates;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AxError {
    pub error: Fault,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub cause: String,
    pub hint: String,
    #[serde(skip)]
    pub next: Vec<Hint>,
    #[serde(skip)]
    pub choices: Vec<String>,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Box<Detail>>,
}

impl AxError {
    pub fn new(error: Fault, target: Option<&str>, cause: impl Into<String>, hint: impl Into<String>) -> AxError {
        AxError { error, target: target.map(str::to_owned), cause: cause.into(), hint: hint.into(), next: Vec::new(), choices: Vec::new(), detail: None }
    }

    pub fn choices(mut self, choices: Vec<String>) -> AxError {
        self.choices = choices;
        self
    }

    pub fn then(mut self, hint: Hint) -> AxError {
        self.next.push(hint);
        self
    }

    pub fn argument(name: &str, cause: impl Into<String>, hint: impl Into<String>) -> AxError {
        AxError::new(Fault::BadArgument, Some(name), cause, hint)
    }

    pub fn arguments(operation: &str, problems: Vec<Problem>, hint: impl Into<String>) -> AxError {
        let target = problems.first().map(|problem| problem.argument.clone());
        let cause = problem_sentences(&problems);
        let mut detail = Detail::new(Reason::BadArgument, operation, Effects::UNTOUCHED).problems(problems);
        detail.next = None;
        AxError { detail: Some(Box::new(detail)), ..AxError::new(Fault::BadArgument, target.as_deref(), cause, hint) }
    }

    pub fn no_board() -> AxError {
        AxError::new(Fault::NoBoard, None, "the open design has no board", "open a .kicad_pro or .kicad_pcb that has a board")
    }

    pub fn no_schematic() -> AxError {
        AxError::new(Fault::NoSchematic, None, "the open design has no schematic", "kelvin.build({from:\"board\"}) draws one from the open board")
    }
}

impl fmt::Display for AxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.target {
            Some(target) => write!(f, "{target}: {}; {}", self.cause, self.hint),
            None => write!(f, "{}; {}", self.cause, self.hint),
        }
    }
}

impl std::error::Error for AxError {}
