// Port of KiCad 10.0.8 pcbnew/pcb_io/allegro/allegro_builder.cpp: GetPrimaryNext, PadGetNextInFootprint and LL_WALKER.

use crate::io_error::IoError;
use super::block_types::{Block, RawBoard};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WalkNext {
    Primary,
    PadInFootprint,
}

fn next_of(block: &Block, next: WalkNext) -> Result<u32, IoError> {
    match next {
        WalkNext::Primary => Ok(block.primary_next()),
        WalkNext::PadInFootprint => {
            if block.block_type != 0x32 {
                return Err(IoError::new(format!(
                    "Unexpected next item in 0x32 pad list: block type {:#04x}, offset {:#x}, key {:#010x}",
                    block.block_type, block.offset, block.key
                )));
            }
            match &block.data {
                super::block_types::Data::PlacedPad(pad) => Ok(pad.next_in_fp),
                _ => unreachable!("a 0x32 block holds a placed pad"),
            }
        }
    }
}

pub fn walk(db: &RawBoard, head: u32, tail: u32, next: WalkNext) -> Result<Vec<&Block>, IoError> {
    let mut blocks = Vec::new();
    let Some(mut block) = db.object_by_key(head) else { return Ok(blocks) };
    let mut current = head;
    loop {
        blocks.push(block);
        if current == tail || blocks.len() > db.blocks.len() {
            break;
        }
        let following = next_of(block, next)?;
        if following == tail || db.is_sentinel(following) {
            break;
        }
        match db.object_by_key(following) {
            Some(found) => {
                current = following;
                block = found;
            }
            None => break,
        }
    }
    Ok(blocks)
}
