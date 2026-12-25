use super::*;

impl Engine {
    pub fn board_item(&self, uuid: &crate::kiid::Kiid) -> Option<crate::pcb::expr::item::ItemId> {
        self.design.board.as_ref()?;
        self.board_items().get(uuid).copied()
    }

    pub(crate) fn board_items(&self) -> std::sync::Arc<BoardItems> {
        let board = self.design.pcb();
        self.board_items.get_from(self.revision, |previous| self.board_lineage.items(previous, board, self.revision))
    }

    pub fn prepare_board_lookups(&self) {
        if self.design.board.is_some() {
            self.board_items();
            pcb_snap::snap_index(self);
        }
    }

    pub fn warm_courtyards(&self) {
        if self.courtyard_cache.current(self.revision) {
            return;
        }
        if let Some(request) = self.courtyard_request() {
            pcb_courtyard_conflicts::warm(&self.courtyard_cache, request);
        }
    }

    fn courtyard_request(&self) -> Option<pcb_courtyard_conflicts::Request> {
        Some(pcb_courtyard_conflicts::Request {
            revision: self.revision,
            board: self.design.board_snapshot()?,
            file: self.project.as_ref().map(|project| project.file.clone()),
            rules: self.design.rules_source().to_owned(),
        })
    }

    pub fn courtyard_conflicts_without_waiting(&self, items: &[Kiid], offset: crate::geom::V2, highlight_moved: bool, built: impl FnOnce() + Send + 'static) -> Option<Result<Vec<Conflict>, Kiid>> {
        let ready = pcb_courtyard_conflicts::moving_conflicts_if_built(self, items, offset, highlight_moved);
        if ready.is_none()
            && let Some(request) = self.courtyard_request()
        {
            pcb_courtyard_conflicts::warm_and_tell(&self.courtyard_cache, request, Box::new(built));
        }
        ready
    }

    pub fn prepare_board_lookups_later(&self) {
        if self.courtyard_cache.recently_used() {
            self.warm_courtyards();
        }
        let Some(board) = self.design.board_snapshot() else { return };
        let revision = self.revision;
        let (items, snap) = (self.board_items.clone(), self.snap_index.clone());
        let lineage = self.board_lineage.clone();
        let children = (!self.design.knows_board_children()).then(|| self.board_children.clone());
        std::thread::Builder::new()
            .name("kelvin-board-lookups".into())
            .spawn(move || {
                if let Some(children) = children {
                    children.prepare(revision, || design::board_child_counts(&board));
                }
                crate::trace::mark("board lookups: start");
                items.prepare_from(revision, |previous| lineage.items(previous, &board, revision));
                crate::trace::mark("board lookups: item table");
                if let Some(table) = items.peek(revision) {
                    snap.prepare_from(revision, |previous| lineage.snap(previous, &board, &table, revision));
                }
                crate::trace::mark("board lookups: snap index");
            })
            .expect("the board lookup thread starts");
    }

    pub fn courtyard_facts(&self) -> Arc<CourtyardFacts> {
        let board = self.design.pcb();
        let mut held = self.courtyard_facts.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((revision, facts)) = held.as_ref()
            && *revision == self.revision
        {
            return facts.clone();
        }
        let max_error = BoardDesignSettings::load(self.project.as_ref().map(|project| &project.file), board).max_error;
        let facts = Arc::new(match held.as_ref() {
            Some((_, facts)) => facts.patched(board, max_error),
            None => CourtyardFacts::build(board, max_error),
        });
        *held = Some((self.revision, facts.clone()));
        facts
    }
}
