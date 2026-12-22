// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/api/api_handler_board.cpp (handleSaveFootprintToLibrary).

use std::fs;
use std::path::{Path, PathBuf};

use kelvin_engine::core::footprint_edit::library_copy;
use kelvin_engine::core::Engine;
use kelvin_engine::import::common::string_utils::replace_illegal_file_name_chars;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::library::LibraryKind;
use kelvin_engine::pcb::footprint::{Footprint, LibId};
use kelvin_engine::pcb::text::FieldId;
use kelvin_engine::{atomic_file, same_file_on_disk};

use super::commit::staged_footprint;
use super::info::validate_document;
use super::{board, resolve_item, ItemRef, PcbHandler};
use crate::kiapi::backplane as bp;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::bad_request;

fn entry_name(given: &str, footprint: &Footprint) -> Result<String, ApiResponseStatus> {
    let value = footprint.fields.iter().find(|field| field.id == FieldId::Value).map_or("", |field| field.text.base.text.as_str());
    let name = [given.trim(), &footprint.fpid.item, value].into_iter().find(|name| !name.is_empty()).ok_or_else(|| bad_request("footprint name is required"))?;
    if name.contains(['/', '\\', ':']) || name == "." || name.contains("..") {
        return Err(bad_request(format!("invalid footprint name '{name}'")));
    }
    Ok(name.to_string())
}

fn target(engine: &Engine, library: &str) -> Result<(String, PathBuf), ApiResponseStatus> {
    let libraries = engine.libraries();
    let is_path = library.contains(['/', '\\']) || library.contains("${") || Path::new(library).extension().is_some_and(|extension| extension.eq_ignore_ascii_case("pretty"));
    if !is_path {
        let row = libraries.row(LibraryKind::Footprint, library).map_err(|_| {
            bad_request(format!("footprint library '{library}' not found in library tables (add it with AddLibraryTableEntry or pass a .pretty path)"))
        })?;
        if row.disabled {
            return Err(bad_request(format!("footprint library '{library}' is disabled")));
        }
        return Ok((row.nickname.clone(), row.path.clone()));
    }
    let folder = engine.project.as_ref().and_then(|project| project.path.parent()).unwrap_or(Path::new(""));
    let path: PathBuf = folder.join(libraries.environment.expand(library, true)).components().collect();
    let known = libraries.rows(LibraryKind::Footprint).iter().find(|row| !row.disabled && same_file_on_disk(&row.path, &path));
    Ok((known.map_or(String::new(), |row| row.nickname.clone()), path))
}

impl PcbHandler {
    pub(super) fn save_footprint_to_library(
        &mut self,
        engine: &mut Engine,
        connection: u64,
        client: &str,
        request: &bp::SaveFootprintToLibrary,
    ) -> Result<bp::SaveFootprintToLibraryResponse, ApiResponseStatus> {
        if request.board.is_none() {
            return Err(bad_request("SaveFootprintToLibrary needs `board` (the board's DocumentSpecifier)"));
        }
        validate_document(engine, request.board.as_ref())?;
        let given = request.footprint_id.as_ref().map_or("", |id| id.value.as_str());
        if given.is_empty() {
            return Err(bad_request("footprint_id is required"));
        }
        let id = Kiid::parse(given).filter(|id| *id != Kiid::NIL).ok_or_else(|| bad_request(format!("invalid footprint_id '{given}'")))?;
        let library = request.library.trim();
        engine.reload_library_tables();
        let (_, board) = board(engine)?;
        let footprint = match resolve_item(board, self.board_uuid, id) {
            Some(ItemRef::Footprint(footprint)) => self.commits.staged_footprint(connection, client, id).unwrap_or(footprint),
            Some(_) => return Err(bad_request(format!("item '{given}' is not a footprint"))),
            None => return Err(bad_request(format!("footprint '{given}' not found on board"))),
        };
        if library.is_empty() {
            return Err(bad_request("library nickname or path is required"));
        }
        let name = entry_name(&request.name, footprint)?;
        let (nickname, folder) = target(engine, library)?;
        if !folder.is_dir() {
            if !request.create_library_if_missing {
                return Err(bad_request(format!("footprint library directory '{}' does not exist", folder.display())));
            }
            fs::create_dir_all(&folder).map_err(|_| bad_request(format!("failed to create footprint library directory '{}'", folder.display())))?;
        }
        let file = folder.join(format!("{}.kicad_mod", replace_illegal_file_name_chars(&name, '_')));
        let mut response = bp::SaveFootprintToLibraryResponse {
            saved: false,
            already_exists: true,
            lib_id: Some(ct::LibraryIdentifier { library_nickname: nickname.clone(), entry_name: name.clone() }),
            file_path: file.to_string_lossy().into_owned(),
        };
        if !request.overwrite && file.is_file() {
            return Ok(response);
        }
        if !atomic_file::is_writable(&folder) {
            let shown = if nickname.is_empty() { folder.to_string_lossy().into_owned() } else { nickname };
            return Err(bad_request(format!("footprint library '{shown}' is read-only")));
        }
        let text = kelvin_engine::pcb::write_footprint(&library_copy(footprint, &name));
        let relinked = (request.relink_board_footprint && !nickname.is_empty()).then(|| footprint.clone());
        atomic_file::write(&file, text.as_bytes()).map_err(|error| bad_request(format!("failed to save footprint '{name}': {error}")))?;
        if let Some(footprint) = relinked {
            staged_footprint(self.commits.current(connection, client), &footprint).fpid = LibId { library: nickname.clone(), item: name };
            if !self.commits.is_active(connection, client) {
                self.commits.push(engine, connection, client, "Relinked footprint to library via API")?;
            }
        }
        if !nickname.is_empty() {
            engine.forget_libraries(&[nickname]);
        }
        response.saved = true;
        response.already_exists = false;
        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{board_document, pic_programmer_copy};

    #[test]
    fn a_saved_footprint_is_in_the_library_is_kept_unless_overwrite_is_set_and_relinks_in_one_undo_step() {
        let directory = pic_programmer_copy("save-footprint");
        let mut engine = Engine::open(&directory.join("pic_programmer.kicad_pcb")).unwrap();
        let mut handler = PcbHandler::new();
        let before = engine.design().pcb().footprints[0].clone();
        let mut request = bp::SaveFootprintToLibrary {
            board: Some(board_document("pic_programmer.kicad_pcb")),
            footprint_id: Some(ct::Kiid { value: before.uuid.to_string() }),
            library: "mine.pretty".to_string(),
            name: "one".to_string(),
            ..Default::default()
        };
        let mut save = |engine: &mut Engine, request: &bp::SaveFootprintToLibrary| handler.save_footprint_to_library(engine, 1, "test", request);
        assert!(save(&mut engine, &request).unwrap_err().error_message.contains("does not exist"));
        request.create_library_if_missing = true;
        assert!(save(&mut engine, &request).unwrap().saved);
        let again = save(&mut engine, &request).unwrap();
        assert_eq!((again.saved, again.already_exists), (false, true));
        fs::write(directory.join("fp-lib-table"), "(fp_lib_table (version 7) (lib (name \"mine\") (type \"KiCad\") (uri \"${KIPRJMOD}/mine.pretty\") (options \"\") (descr \"\")))").unwrap();
        request.overwrite = true;
        request.relink_board_footprint = true;
        assert_eq!(save(&mut engine, &request).unwrap().lib_id.unwrap().library_nickname, "mine");
        assert_eq!(engine.design().pcb().footprints.iter().find(|footprint| footprint.uuid == before.uuid).unwrap().fpid.format(), "mine:one");
        assert_eq!(engine.libraries().footprint("mine:one").unwrap().pads.len(), before.pads.len());
        engine.undo().unwrap();
        assert_eq!(engine.design().pcb().footprints.iter().find(|footprint| footprint.uuid == before.uuid).unwrap().fpid, before.fpid);
        request.name = "a/b".to_string();
        assert!(save(&mut engine, &request).unwrap_err().error_message.contains("invalid footprint name"));
    }
}
