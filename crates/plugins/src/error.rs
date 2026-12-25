use std::fmt;

use kelvin_engine::ax::{AxError, Detail, Effects, Reason, Touch};
use kelvin_engine::core::{Problem, ProblemKind};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failure {
    pub error: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub target: String,
    pub cause: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hint: String,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Box<Detail>>,
}

fn reason_of(error: &str) -> Reason {
    match error {
        "bad arguments" | "bad argument" | "bad_argument" | "bad parameter" | "missing parameter" | "unknown parameter" | "bad id" | "bad preview" | "bad savepoint" | "bad output path" | "nothing to apply" | "page out of range" => Reason::BadArgument,
        "unknown command" | "unknown query" | "unknown command or query" | "unknown operation" | "not a command" | "not a query" => Reason::UnknownName,
        "no board" | "no design" | "no schematic" | "not found" | "no_board" | "no_design" | "no_schematic" | "not_found" | "no such net" | "no such pad" | "no such design" | "no such model" | "no zone of the net" | "no plugin has this id" | "no part has this reference" => Reason::NotFound,
        "needs level read" | "needs level design" | "needs level project" | "needs level all" | "permission denied" | "outside the project folder" | "not allowed for an agent" | "not allowed for an attached agent" | "plugin not trusted" => Reason::Permission,
        "the design changes of this run are not accepted" => Reason::Approval,
        "the design is busy" | "the folder is in use" => Reason::Busy,
        "time limit" => Reason::Deadline,
        "cancelled" => Reason::Cancelled,
        "memory limit" | "too many changes" | "too many engine calls" | "plugins nest too deep" => Reason::Limit,
        "cannot write the file" | "cannot replace the file" | "cannot write the plugin" => Reason::Io,
        "engine fault" => Reason::Internal,
        "the script threw" | "the script failed" | "the script stopped" | "the script never finished" | "unreadable result" => Reason::Script,
        name if name.ends_with("Error") => Reason::Script,
        _ => Reason::Refused,
    }
}

pub(crate) fn detail_of(error: &AxError, operation: &str) -> Detail {
    if let Some(detail) = &error.detail {
        return Detail::clone(detail);
    }
    let reason = Reason::from(error.error);
    let problem = error.target.as_deref().filter(|_| reason == Reason::BadArgument).map(|name| Problem::new(name, ProblemKind::InvalidValue, &error.cause));
    Detail::new(reason, operation, Effects::UNTOUCHED).problems(problem.into_iter().collect()).candidates(error.choices.clone())
}

fn lookup_of(error: &str) -> Option<&'static str> {
    match error {
        "no such net" | "no zone of the net" => Some("kelvin.nets()"),
        "no such pad" => Some("kelvin.pads()"),
        "no part has this reference" => Some("kelvin.footprints()"),
        "no plugin has this id" => Some("kelvin.plugins()"),
        _ => None,
    }
}

impl Failure {
    pub fn new(error: &str, target: impl Into<String>, cause: impl Into<String>, hint: impl Into<String>) -> Failure {
        Failure { error: error.to_owned(), target: target.into(), cause: cause.into(), hint: hint.into(), detail: None }
    }

    pub(crate) fn with(mut self, detail: Detail) -> Failure {
        self.detail = Some(Box::new(detail));
        self
    }

    pub(crate) fn detailed(self, operation: &str, effects: Effects) -> Failure {
        if self.detail.is_some() {
            return self;
        }
        let mut detail = Detail::new(reason_of(&self.error), operation, effects);
        if let Some(lookup) = lookup_of(&self.error) {
            detail.next = Some(lookup.to_owned());
        }
        self.with(detail)
    }

    pub(crate) fn settled(self, wrote: bool, doubtful: bool) -> Failure {
        let mut failure = self.detailed("", Effects::UNTOUCHED);
        if let Some(detail) = failure.detail.as_mut() {
            let internal = detail.reason == Reason::Internal;
            let unsure = doubtful || detail.effects.exports == Touch::Unknown;
            detail.effects = Effects {
                memory: if internal { Touch::Unknown } else { Touch::Unchanged },
                disk: if internal || unsure { Touch::Unknown } else { Touch::Unchanged },
                exports: if wrote { Touch::Written } else if unsure { Touch::Unknown } else { Touch::None },
            };
        }
        failure
    }

    pub fn choices<S: AsRef<str>>(error: &str, target: impl Into<String>, cause: impl Into<String>, fix: impl Into<String>, names: &[S]) -> Failure {
        let fix = fix.into();
        let shown: Vec<&str> = names.iter().map(AsRef::as_ref).take(8).collect();
        let hint = match shown.is_empty() {
            true => fix,
            false => format!("{fix}; choices: {}", shown.join(", ")),
        };
        Failure::new(error, target, cause, hint)
    }

    pub fn example(error: &str, target: impl Into<String>, cause: impl Into<String>, fix: impl Into<String>, example: impl Into<String>) -> Failure {
        let fix = fix.into();
        let example = example.into();
        let hint = match fix.is_empty() {
            true => format!("Example: {example}"),
            false => format!("{fix}. Example: {example}"),
        };
        Failure::new(error, target, cause, hint)
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.error)?;
        if !self.target.is_empty() {
            write!(f, " ({})", self.target)?;
        }
        write!(f, ": {}", self.cause)?;
        if !self.hint.is_empty() {
            write!(f, "\nhint: {}", self.hint)?;
        }
        Ok(())
    }
}

impl std::error::Error for Failure {}
