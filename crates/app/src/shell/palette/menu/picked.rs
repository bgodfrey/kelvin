use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Weak};

use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::expr::item::{self, ItemId};

use crate::shell::State;

#[derive(Default)]
pub(crate) struct Picked(RefCell<Option<Held>>);

struct Held {
    board: Weak<Board>,
    revision: u64,
    wanted: Vec<Kiid>,
    items: Rc<[ItemId]>,
}

pub(crate) fn board_items(s: &State) -> Rc<[ItemId]> {
    let Some((engine, (_, board))) = s.engine.as_ref().and_then(|engine| Some((engine, engine.design().board.as_ref()?))) else { return Rc::from([]) };
    let wanted = s.shown_selection();
    let mut held = s.native_menu.picked.0.borrow_mut();
    if let Some(held) = held.as_ref()
        && held.board.as_ptr() == Arc::as_ptr(board)
        && held.revision == engine.revision()
        && held.wanted == wanted
    {
        return held.items.clone();
    }
    let set: std::collections::HashSet<Kiid> = wanted.iter().copied().collect();
    let items: Rc<[ItemId]> = if set.is_empty() { Rc::from([]) } else { item::all_items(board).into_iter().filter(|id| set.contains(&id.uuid(board))).collect() };
    *held = Some(Held { board: Arc::downgrade(board), revision: engine.revision(), wanted, items: items.clone() });
    items
}
