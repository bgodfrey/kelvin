use std::borrow::Cow;
use std::fmt;

use crate::kiid::Kiid;

use super::args::{Problem, ProblemKind, problem_sentences};
use super::queries::instead_of;

#[derive(Debug, Clone, PartialEq)]
pub enum CommandError {
    UnknownCommand(String),
    Argument { name: String, reason: Cow<'static, str> },
    Arguments(Vec<Problem>),
    UnknownDocument(String),
    UnknownItem(Kiid),
    InsideItem { id: Kiid, parent: Kiid },
    AmbiguousItem(Kiid),
    DuplicateItem(Kiid),
    Text(String),
    Refused(String),
    UnknownProperty(String),
    ReadOnlyProperty(String),
    PropertyNotAvailable(String),
    PropertyOutOfRange { name: String, reason: String },
    Interrupted,
    Internal(String),
}

impl CommandError {
    pub fn argument(name: &str, reason: String) -> CommandError {
        CommandError::Argument { name: name.to_string(), reason: reason.into() }
    }

    pub fn bad_argument(name: &str, reason: &'static str) -> CommandError {
        CommandError::Argument { name: name.to_string(), reason: reason.into() }
    }

    pub fn from_problems(mut problems: Vec<Problem>) -> CommandError {
        if problems.len() > 1 {
            return CommandError::Arguments(problems);
        }
        let problem = problems.pop().expect("a refusal names a problem");
        CommandError::Argument { name: problem.argument, reason: problem.said.into() }
    }

    pub fn problems(&self) -> Vec<Problem> {
        match self {
            CommandError::Argument { name, reason } => vec![Problem::new(name, ProblemKind::InvalidValue, &**reason)],
            CommandError::Arguments(problems) => problems.clone(),
            _ => Vec::new(),
        }
    }

    pub fn leading(self) -> CommandError {
        match self {
            CommandError::Arguments(mut problems) => {
                problems.truncate(1);
                CommandError::from_problems(problems)
            }
            other => other,
        }
    }
}

pub(super) fn refused(error: impl std::fmt::Display) -> CommandError {
    CommandError::Refused(error.to_string())
}

pub(super) fn bad(name: &str, message: &str) -> CommandError {
    CommandError::argument(name, message.to_string())
}

pub(super) fn bad_rows(reason: impl Into<String>) -> CommandError {
    CommandError::argument("rows", reason.into())
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CommandError::UnknownCommand(name) => write!(f, "There is no command or query named '{name}'.{}", instead_of(name)),
            CommandError::Argument { name, reason } => write!(f, "The argument '{name}': {}.", reason.trim_end_matches('.')),
            CommandError::Arguments(problems) => f.write_str(&problem_sentences(problems)),
            CommandError::UnknownDocument(name) => write!(f, "No document is named '{name}'. {}", if name.contains(':') { "Open a library footprint first: kelvin.apply(\"footprint.edit\", {footprint: \"Library:Name\"})." } else { "List the open documents with the summary query." }),
            CommandError::UnknownItem(id) => write!(f, "The item {id} is no longer in the design."),
            CommandError::InsideItem { id, parent } => {
                write!(f, "The item {id} is inside the item {parent}, so it cannot be changed on its own. Select {parent} to change what is inside it.")
            }
            CommandError::AmbiguousItem(id) => write!(f, "More than one item has the same id ({id}). Run Repair Board."),
            CommandError::DuplicateItem(id) => write!(f, "The id {id} is already in use. Choose another id."),
            CommandError::Text(message) => write!(f, "The item text is not valid: {message}. Fix the text, then try again."),
            CommandError::Refused(message) => f.write_str(message),
            CommandError::UnknownProperty(name) => write!(f, "This item has no property '{name}'. List its properties first."),
            CommandError::ReadOnlyProperty(name) => write!(f, "The property '{name}' cannot be changed."),
            CommandError::PropertyNotAvailable(name) => write!(f, "The property '{name}' does not apply to this item now."),
            CommandError::PropertyOutOfRange { name, reason } => write!(f, "The property '{name}': {reason}"),
            CommandError::Interrupted => f.write_str("The run was stopped, so the batch did not finish."),
            CommandError::Internal(message) => write!(f, "internal error: {message}. The design was put back as it was before the command"),
        }
    }
}

impl std::error::Error for CommandError {}

#[derive(Debug, Clone, PartialEq)]
pub struct BatchError {
    pub index: usize,
    pub command: String,
    pub error: CommandError,
}

impl fmt::Display for BatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Step {} ({}) failed: {}", self.index + 1, self.command, self.error)
    }
}

impl std::error::Error for BatchError {}
