use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

const WARNING_LINES: usize = 20;
const WARNING_BYTES: usize = 8 * 1024;
const TRACKED_FILES: usize = 10_000;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Logs {
    pub lines: Vec<String>,
    pub dropped: usize,
    pub warnings: Vec<String>,
    pub warnings_dropped: usize,
    pub files: BTreeMap<String, bool>,
    pub files_untracked: bool,
    bytes: usize,
    warning_bytes: usize,
}

#[derive(Debug, Clone)]
pub struct LogSink {
    logs: Arc<Mutex<Logs>>,
    limit: usize,
}

impl LogSink {
    pub fn new(limit: usize) -> LogSink {
        LogSink { logs: Arc::default(), limit }
    }

    pub fn push(&self, line: String) {
        let mut logs = self.logs.lock().unwrap_or_else(PoisonError::into_inner);
        let bytes = line.len().max(1);
        if logs.bytes + bytes > self.limit {
            logs.dropped += 1;
            return;
        }
        logs.bytes += bytes;
        logs.lines.push(line);
    }

    pub fn warn(&self, line: String) {
        let mut logs = self.logs.lock().unwrap_or_else(PoisonError::into_inner);
        if logs.warnings.len() == WARNING_LINES || logs.warning_bytes + line.len() > WARNING_BYTES {
            logs.warnings_dropped += 1;
            return;
        }
        logs.warning_bytes += line.len();
        logs.warnings.push(line);
    }

    pub fn file(&self, path: &str, removed: bool) {
        let mut logs = self.logs.lock().unwrap_or_else(PoisonError::into_inner);
        if logs.files.len() == TRACKED_FILES && !logs.files.contains_key(path) {
            logs.files_untracked = true;
            return;
        }
        logs.files.insert(path.to_string(), removed);
    }

    pub fn files(&self) -> BTreeMap<String, bool> {
        self.logs.lock().unwrap_or_else(PoisonError::into_inner).files.clone()
    }

    pub fn take(&self) -> Logs {
        std::mem::take(&mut *self.logs.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_log_lines_cannot_bypass_the_script_budget() {
        let sink = LogSink::new(3);
        sink.push("ok".into());
        for _ in 0..50 {
            sink.push(String::new());
        }
        let logs = sink.take();
        assert_eq!(logs.lines, ["ok", ""]);
        assert_eq!(logs.dropped, 49);
    }

}
