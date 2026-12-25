use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use std::{fs, thread};

use kelvin_api::kiapi::common::commands as cmd;
use kelvin_api::kiapi::common::types as ct;
use kelvin_api::nng::RequestClient;
use kelvin_api::server::ApiServer;
use kelvin_engine::core::Engine;

use super::golden::directory;
use super::pairs_script::ask;
use super::{run_script, saved_copy, Snapshot, Tally};

use crate::fs_util::{copy_tree, kicad_ref};

const START_LIMIT: Duration = Duration::from_secs(180);
const RETRY: Duration = Duration::from_millis(500);

struct Editor(Child);

impl Drop for Editor {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn api_config(work: &Path) -> Result<PathBuf, String> {
    let [(_, private), _] = crate::kicad_cli::private_environment();
    let config = work.join("config");
    copy_tree(&private.join("10.0"), &config.join("10.0")).map_err(|error| error.to_string())?;
    let file = config.join("10.0").join("kicad_common.json");
    let text = fs::read_to_string(&file).map_err(|error| format!("{}: {error}", file.display()))?;
    let mut settings: serde_json::Value = serde_json::from_str(&text).map_err(|error| format!("{}: {error}", file.display()))?;
    settings["api"]["enable_server"] = serde_json::Value::Bool(true);
    fs::write(&file, settings.to_string()).map_err(|error| format!("{}: {error}", file.display()))?;
    Ok(config)
}

fn connect(socket: &Path, board: &str) -> Result<RequestClient, String> {
    let deadline = Instant::now() + START_LIMIT;
    loop {
        let problem = match RequestClient::dial(socket) {
            Ok(mut client) => {
                client.recv_max_size = 0;
                let documents = cmd::GetOpenDocuments { r#type: ct::DocumentType::DoctypePcb as i32 };
                match ask::<_, cmd::GetOpenDocumentsResponse>(&mut client, "", &documents) {
                    Ok(open) if open.documents.iter().any(|document| matches!(&document.identifier, Some(ct::document_specifier::Identifier::BoardFilename(name)) if name == board)) => return Ok(client),
                    Ok(open) => format!("{board} is not open: {:?}", open.documents),
                    Err(error) => error,
                }
            }
            Err(error) => error.to_string(),
        };
        if Instant::now() > deadline {
            return Err(format!("pcbnew did not answer at {} in {} s: {problem}", socket.display(), START_LIMIT.as_secs()));
        }
        thread::sleep(RETRY);
    }
}

fn record_board(source: &str, work: &Path, into: &Path) -> Result<(), String> {
    let relative = Path::new(source);
    let board = saved_copy(&kicad_ref().join(relative), relative, &work.join("project"))?;
    let api = ApiServer::new(Engine::open(&board).map_err(|error| error.to_string())?);
    let board_uuid = api.board_uuid().ok_or("the server has no board")?;
    let snapshot = Snapshot::of(&api.engine);
    drop(api);
    let config = api_config(work)?;
    let temp = PathBuf::from(work.to_string_lossy().replace('/', "\\"));
    let program = crate::kicad_cli::install().join("bin").join("pcbnew.exe");
    let child = Command::new(&program)
        .arg(&board)
        .env("KICAD_CONFIG_HOME", &config)
        .env("KICAD_CACHE_HOME", work.join("cache"))
        .env("TMP", &temp)
        .env("TEMP", &temp)
        .env_remove("TMPDIR")
        .spawn()
        .map_err(|error| format!("{}: {error}", program.display()))?;
    let _editor = Editor(child);
    let name = board.file_name().ok_or("a board file has a name")?.to_string_lossy().into_owned();
    let mut client = connect(&temp.join("kicad").join("api.sock"), &name)?;
    let mut tally = Tally::default();
    tally.golden.record_into(into.to_path_buf());
    run_script(&mut tally, &mut client, source, &snapshot, board_uuid, "");
    let unwritten: Vec<&String> = tally.failures.iter().filter(|failure| failure.contains("KiCad golden")).collect();
    if unwritten.is_empty() { Ok(()) } else { Err(format!("replies were not written: {unwritten:?}")) }
}

fn record() -> Result<(), String> {
    if !cfg!(windows) {
        return Err("the goldens are recorded on the Windows PC with KiCad 10.0.8".to_string());
    }
    if let Some(present) = crate::kipy::BOARDS.iter().map(|source| directory(source)).find(|dir| dir.exists()) {
        return Err(format!("{} exists and is reference evidence: move it away by hand to record again", present.display()));
    }
    let root = crate::kipy::work_root().join(format!("ipc-golden-{}", std::process::id()));
    for source in crate::kipy::BOARDS {
        let into = directory(source);
        let partial = into.with_extension("recording");
        if partial.exists() {
            fs::remove_dir_all(&partial).map_err(|error| format!("{}: {error}", partial.display()))?;
        }
        fs::create_dir_all(&partial).map_err(|error| format!("{}: {error}", partial.display()))?;
        let work = root.join(into.file_name().ok_or("a golden folder has a name")?);
        record_board(source, &work, &partial)?;
        fs::rename(&partial, &into).map_err(|error| format!("{}: {error}", into.display()))?;
    }
    fs::remove_dir_all(&root).map_err(|error| format!("{}: {error}", root.display()))
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "interactive: opens the pcbnew window of KiCad 10.0.8 on the desktop session and records its IPC replies"]
    fn record_kicad_ipc_replies() {
        super::record().expect("KiCad's replies are recorded");
    }
}
