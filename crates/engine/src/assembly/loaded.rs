use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{Assembly, BoardLink, FileError, Finding, Kind, PartRef, Place, Severity, read};
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::pad::Pad;
use crate::pcb::parse_board;
use crate::project::Project;

#[derive(Debug, Clone)]
pub struct LoadedBoard {
    pub file: PathBuf,
    pub board: Arc<Board>,
    pub project: Option<Arc<Project>>,
}

#[derive(Debug, Clone)]
pub struct Loaded {
    pub dir: PathBuf,
    pub assembly: Assembly,
    pub boards: BTreeMap<String, LoadedBoard>,
    pub missing: Vec<Finding>,
}

fn open(dir: &Path, link: &BoardLink) -> Result<LoadedBoard, String> {
    let project = dir.join(&link.project);
    let file = project.with_extension("kicad_pcb");
    let text = std::fs::read_to_string(&file).map_err(|error| error.to_string())?;
    let board = parse_board(&text).map_err(|error| error.to_string())?;
    Ok(LoadedBoard { file, board: Arc::new(board), project: Project::open(&project).ok().map(Arc::new) })
}

pub fn mounting_hole(footprint: &Footprint) -> Option<&Pad> {
    let named = footprint.fpid.format().contains("MountingHole") || footprint.reference().starts_with('H');
    let widest = footprint.pads.iter().max_by_key(|pad| pad.padstack.drill.size.x)?;
    (named && widest.padstack.drill.size.x >= 1_000_000).then_some(widest)
}

impl Loaded {
    pub fn open(path: &Path) -> Result<Self, FileError> {
        Ok(Self::of(path.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_owned(), read(path)?))
    }

    pub fn of(dir: PathBuf, assembly: Assembly) -> Self {
        let mut boards = BTreeMap::new();
        let mut missing = Vec::new();
        for link in &assembly.boards {
            match open(&dir, link) {
                Ok(board) => { boards.insert(link.id.clone(), board); }
                Err(error) => missing.push(Finding {
                    kind: Kind::BoardMissing,
                    severity: Severity::Error,
                    message: format!("The board {} cannot be read from {}: {error}", link.id, link.project),
                    places: vec![Place::Board(link.id.clone())],
                    at: None,
                }),
            }
        }
        Self { dir, assembly, boards, missing }
    }

    pub fn link(&self, id: &str) -> Option<&BoardLink> {
        self.assembly.boards.iter().find(|link| link.id == id)
    }

    pub fn part(&self, part: &PartRef) -> Option<(&BoardLink, &Board, &Footprint)> {
        let board = &*self.boards.get(&part.board)?.board;
        let footprint = board.footprints.iter().find(|footprint| footprint.reference() == part.reference)?;
        Some((self.link(&part.board)?, board, footprint))
    }
}
