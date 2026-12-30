use std::io;

use super::{BatchError, Call, CommandError, Engine, SaveError};

pub const VIEW_ONLY: &str = "View only is on for this design. Choose Edit beside the file name to change it.";

const READ_COMMANDS: &[&str] = &["footprint.edit", "board.find", "board.find_footprint", "board.test_points"];

impl Engine {
    pub fn view_only(&self) -> bool {
        self.view_only
    }

    pub fn set_view_only(&mut self, on: bool) -> Result<(), &'static str> {
        if on && self.drafting() {
            return Err(super::draft::BUSY);
        }
        self.view_only = on;
        Ok(())
    }

    pub(super) fn refuse_edit(&self, calls: &[Call]) -> Result<(), BatchError> {
        if self.view_only && let Some((index, call)) = calls.iter().enumerate().find(|(_, call)| !READ_COMMANDS.contains(&call.command.as_str())) {
            return Err(BatchError { index, command: call.command.clone(), error: CommandError::Refused(VIEW_ONLY.to_string()) });
        }
        Ok(())
    }

    pub(super) fn refuse_write(&self) -> Result<(), SaveError> {
        match self.view_only || self.files_locked {
            true => Err(SaveError { path: self.design.dir.clone(), error: io::Error::other(VIEW_ONLY) }),
            false => Ok(()),
        }
    }
}
