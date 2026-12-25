mod child;
mod gate;
mod host;
mod lock;
#[cfg(debug_assertions)]
mod probe;
mod shape;
mod spawn;

use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::core::{CommandError, DocId, Engine};

pub use child::serve;
pub use gate::Gate;
pub use host::{Limits, Stop, Worker, longest_wait};

pub const ARGUMENT: &str = "sim-worker";

const REPLY_LIMIT: usize = 8 << 20;
const PATH_LIMIT: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Tag {
    Ready = 1,
    Ask = 2,
    Done = 3,
    Failed = 4,
    Broken = 5,
    Request = 6,
    Bytes = 7,
    Nothing = 8,
}

const TAGS: [Tag; 8] = [Tag::Ready, Tag::Ask, Tag::Done, Tag::Failed, Tag::Broken, Tag::Request, Tag::Bytes, Tag::Nothing];

fn send(to: &mut impl Write, tag: Tag, body: &[u8]) -> io::Result<()> {
    let length = u32::try_from(body.len()).map_err(|_| io::Error::from(io::ErrorKind::FileTooLarge))?;
    let mut head = [tag as u8; 5];
    head[1..].copy_from_slice(&length.to_le_bytes());
    to.write_all(&head)?;
    to.write_all(body)?;
    to.flush()
}

fn receive(from: &mut impl Read, most: usize) -> io::Result<(Tag, Vec<u8>)> {
    let mut head = [0u8; 5];
    from.read_exact(&mut head)?;
    let tag = TAGS.into_iter().find(|tag| *tag as u8 == head[0]).ok_or(io::ErrorKind::InvalidData)?;
    let length = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if length > most {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut body = Vec::new();
    from.take(length as u64).read_to_end(&mut body)?;
    if body.len() != length {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok((tag, body))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub name: String,
    pub args: Value,
    root: PathBuf,
    project: Option<String>,
    sheets: BTreeMap<PathBuf, String>,
    pub strict: bool,
}

impl Request {
    pub fn of(engine: &Engine, name: &str, args: Value) -> Result<Request, CommandError> {
        let design = engine.design();
        let schematic = design.schematic.as_ref().ok_or_else(|| CommandError::Refused("the project has no schematic".to_string()))?;
        if let Some(problem) = schematic.errors.first() {
            return Err(CommandError::Refused(format!("the schematic did not load completely: {problem}")));
        }
        let root = schematic.screens[schematic.top_levels[0].screen].file.clone();
        let project = engine.project.as_ref().filter(|project| project.path == root.with_extension("kicad_pro")).map(|project| project.file.write());
        let sheets = (0..schematic.screens.len()).map(|index| (schematic.screens[index].file.clone(), design.render(DocId::Screen(index)))).collect();
        Ok(Request { name: name.to_string(), args, root, project, sheets, strict: false })
    }

    pub fn without_schematic(engine: &Engine, name: &str, args: Value) -> Request {
        Request { name: name.to_string(), args, root: engine.design().dir.clone(), project: None, sheets: BTreeMap::new(), strict: false }
    }
}
