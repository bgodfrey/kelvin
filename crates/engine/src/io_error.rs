use std::borrow::Cow;
use std::fmt;

use crate::core::CommandError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IoError(Cow<'static, str>);

impl IoError {
    pub fn new(message: impl Into<Cow<'static, str>>) -> IoError {
        IoError(message.into())
    }

    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for IoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for IoError {}

impl From<&'static str> for IoError {
    fn from(message: &'static str) -> IoError {
        IoError(Cow::Borrowed(message))
    }
}

impl From<String> for IoError {
    fn from(message: String) -> IoError {
        IoError(Cow::Owned(message))
    }
}

impl From<IoError> for String {
    fn from(error: IoError) -> String {
        error.0.into_owned()
    }
}

impl From<IoError> for CommandError {
    fn from(error: IoError) -> CommandError {
        CommandError::Refused(error.into())
    }
}

macro_rules! from_shown {
    ($($source:ty),+ $(,)?) => {
        $(impl From<$source> for IoError {
            fn from(error: $source) -> IoError {
                IoError(Cow::Owned(error.to_string()))
            }
        })+
    };
}

from_shown!(
    std::io::Error,
    serde_json::Error,
    rusqlite::Error,
    crate::import::eagle::parser::EagleError,
    crate::json_schema::SchemaError,
    crate::pcb::lexer::PcbError,
    crate::project::library_table::LibraryTableError,
    crate::sch::LoadError,
    crate::sch::SchError,
);
