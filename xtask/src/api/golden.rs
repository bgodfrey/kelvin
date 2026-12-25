use std::fs;
use std::path::{Path, PathBuf};

use kelvin_api::kiapi::common::commands as cmd;
use kelvin_api::kiapi::common::{ApiRequest, ApiResponse};
use kelvin_api::utils::{pack_any, unpack_any};
use prost::Message;

use super::{describe, items_difference};

use crate::fs_util::oracle_dir;

#[derive(Default)]
pub(super) struct Goldens {
    open: Option<Open>,
    boards: usize,
    replies: usize,
    equal: usize,
}

struct Open {
    dir: PathBuf,
    record: bool,
    sent: usize,
}

pub(super) fn directory(source: &str) -> PathBuf {
    let stem = Path::new(source).file_stem().expect("a board file").to_owned();
    oracle_dir("ipc").join(stem)
}

fn file(dir: &Path, sequence: usize, label: &str, extension: &str) -> PathBuf {
    let slug: String = label.chars().take(60).map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    dir.join(format!("{sequence:03}-{slug}.{extension}"))
}

fn normalized_request(bytes: &[u8]) -> Vec<u8> {
    let Ok(mut request) = ApiRequest::decode(bytes) else { return bytes.to_vec() };
    match &mut request.header {
        Some(header) if header.kicad_token != "not-the-token" => header.kicad_token.clear(),
        _ => return bytes.to_vec(),
    }
    request.encode_to_vec()
}

fn normalized_reply(bytes: &[u8]) -> Result<ApiResponse, String> {
    let mut response = ApiResponse::decode(bytes).map_err(|error| format!("undecodable reply: {error}"))?;
    response.header = None;
    if let Some(message) = &mut response.message {
        if let Some(mut documents) = unpack_any::<cmd::GetOpenDocumentsResponse>(message) {
            for project in documents.documents.iter_mut().filter_map(|document| document.project.as_mut()) {
                project.path.clear();
            }
            *message = pack_any(&documents);
        }
    }
    Ok(response)
}

impl Goldens {
    pub(super) fn open(&mut self, board: &str) {
        if crate::kipy::BOARDS.contains(&board) {
            let dir = directory(board);
            if dir.is_dir() {
                self.boards += 1;
                self.open = Some(Open { dir, record: false, sent: 0 });
            }
        }
    }

    #[cfg(test)]
    pub(super) fn record_into(&mut self, dir: PathBuf) {
        self.open = Some(Open { dir, record: true, sent: 0 });
    }

    pub(super) fn reply(&mut self, board: &str, label: &str, request: &[u8], got: &[u8], failures: &mut Vec<String>) {
        let Some(open) = &mut self.open else { return };
        let request_file = file(&open.dir, open.sent, label, "request");
        let reply_file = file(&open.dir, open.sent, label, "reply");
        open.sent += 1;
        let request = normalized_request(request);
        if open.record {
            if let Err(error) = fs::write(&request_file, request).and_then(|()| fs::write(&reply_file, got)) {
                failures.push(format!("{board}: KiCad golden: {label}: {}: {error}", reply_file.display()));
            }
            return;
        }
        self.replies += 1;
        let verdict = match (fs::read(&request_file), fs::read(&reply_file)) {
            (Ok(recorded), Ok(golden)) if recorded == request => match (normalized_reply(got), normalized_reply(&golden)) {
                (Ok(got), Ok(golden)) if got == golden => Ok(()),
                (Ok(got), Ok(golden)) => Err(format!("got {}, KiCad answered {}{}", describe(&got), describe(&golden), items_difference(&got, &golden).unwrap_or_default())),
                (Err(error), _) | (_, Err(error)) => Err(error),
            },
            (Ok(_), Ok(_)) => Err("the request differs from the recorded one: record the goldens again".to_string()),
            (Err(error), _) | (_, Err(error)) => Err(format!("no recorded reply at {}: {error}", reply_file.display())),
        };
        match verdict {
            Ok(()) => self.equal += 1,
            Err(detail) => failures.push(format!("{board}: KiCad golden {label}: {detail}")),
        }
    }

    pub(super) fn close(&mut self, board: &str, failures: &mut Vec<String>) {
        let Some(open) = self.open.take() else { return };
        if open.record {
            return;
        }
        let recorded = fs::read_dir(&open.dir).map(|entries| entries.flatten().filter(|entry| entry.path().extension().is_some_and(|extension| extension == "request")).count());
        if !matches!(recorded, Ok(count) if count == open.sent) {
            failures.push(format!("{board}: KiCad golden count: {recorded:?} recorded, {} sent", open.sent));
        }
    }

    pub(super) fn summary(&self) -> String {
        if self.boards == 0 {
            return format!("KiCad goldens: none under {}, no reply was compared with KiCad", oracle_dir("ipc").display());
        }
        format!("KiCad goldens: {} of {} replies equal KiCad's on {} of {} boards", self.equal, self.replies, self.boards, crate::kipy::BOARDS.len())
    }
}
