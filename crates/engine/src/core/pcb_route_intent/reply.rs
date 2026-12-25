use super::*;

impl DesignIntent {
    fn counts(&self) -> BTreeMap<NetRole, usize> {
        let mut counts = BTreeMap::new();
        for row in self.nets.values() {
            *counts.entry(row.role).or_default() += 1;
        }
        counts
    }

    pub(in crate::core) fn summary(&self) -> Value {
        json!({"board_only":self.board_only,"decoupling_count":self.decoupling.len(),"roles":self.counts(),"intent_rev":self.revision,"overridden":self.overridden,"relaxed":[]})
    }

    pub(super) fn pairs(&self, board: &Board) -> Vec<Value> {
        let label = |(f, p): (usize, usize)| pad_label(&board.footprints[f], p);
        self.decoupling
            .iter()
            .map(|pair| {
                json!({
                    "ic_pad":label(pair.ic_pad), "cap_pad":label(pair.cap_pad),
                    "rail":board.net_name(pair.rail), "ground":board.net_name(pair.ground),
                    "distance_mm":pair.distance_nm as f64 / 1e6
                })
            })
            .collect()
    }

    pub(in crate::core) fn table(&self, board: &Board) -> Vec<Value> {
        let mut rows: Vec<_> = self.nets.values().collect();
        rows.sort_unstable_by_key(|row| &row.name);
        rows.into_iter()
            .map(|row| {
                json!({
                    "net":row.name, "role":row.role, "confidence":row.confidence, "evidence":row.evidence, "hard":row.hard,
                    "tier":row.tier, "protect":row.protect, "skip":row.skip, "pair_mate":row.pair_mate.map(|net|board.net_name(net)),
                    "max_skew_mm":row.max_skew_nm.map(|v| v as f64 / 1e6), "forbid_plane_split":row.forbid_plane_split,
                    "current_a":row.sizing.current_a, "min_vias_per_jump":row.sizing.min_vias_per_jump,
                    "preferred_width_mm":row.sizing.widths.iter().map(|(&layer,&width)|(board.layer_name(layer),f64::from(width)/1e6)).collect::<BTreeMap<_,_>>(),
                    "clearance_mm":row.sizing.clearance_nm.map(|v| f64::from(v)/1e6),
                    "voltage":row.voltage, "width_mm":row.width_nm.map(|v| f64::from(v)/1e6), "min_width_mm":row.min_width_nm.map(|v| f64::from(v)/1e6),
                    "layers":row.layers.as_ref().map(|layers| layers.iter().map(|&layer| board.layer_name(layer)).collect::<Vec<_>>())
                })
            })
            .collect()
    }

    pub(in crate::core) fn page(&self, board: &Board, args: &Args) -> Result<Value, CommandError> {
        let limit = args.int("limit");
        if limit < 1 {
            return Err(CommandError::argument("limit", "expected a positive page size".into()));
        }
        let cursor = args.opt_text("cursor").unwrap_or("");
        let selected = args.opt_texts("nets");
        if let Some(nets) = selected {
            if let Some(name) = nets.iter().find(|net| crate::core::pcb_net_query::named_net(board, net).is_none()) {
                return Err(CommandError::argument("nets", format!("unknown net {name:?}")));
            }
        }
        let only_roles = args.bool("only_non_signal");
        let layers = board.enabled_layers.cu_stack();
        let planes = planes::classify(board);
        let shown = |layer| board.layer_name(layer);
        let mut counts = json!(self.counts());
        counts["Decoupling"] = json!(self.decoupling.len());
        let mut warnings = Vec::new();
        if self.board_only {
            warnings.push("No schematic is open. Only board evidence is available.");
        }
        let mut reply = json!({
            "intent_rev": self.revision, "board_only":self.board_only, "layers":layers.into_iter().map(shown).collect::<Vec<_>>(),
            "plane_layers":planes.into_iter().map(shown).collect::<Vec<_>>(), "total_nets":self.nets.len(),
            "role_counts":counts, "blocking":self.blocking(), "warnings":warnings,"nets":[],"decoupling":[], "next_cursor":null
        });
        let cap = if args.bool("full") { 32768 } else { 8192 };
        let mut used = reply.to_string().len();
        let mut page = Vec::new();
        let mut pairs = Vec::new();
        let offset =
            cursor.parse::<usize>().or_else(|_| if cursor.is_empty() { Ok(0) } else { Err(CommandError::argument("cursor", "invalid intent cursor".into())) })?;
        let mut rows = self.table(board);
        rows.retain(|row| (!only_roles || row["role"] != "signal") && selected.is_none_or(|nets| nets.iter().any(|name| row["net"] == *name)));
        let mut all_pairs = self.pairs(board);
        all_pairs.retain(|pair| selected.is_none_or(|nets| nets.iter().any(|name| pair["rail"] == *name || pair["ground"] == *name)));
        if offset > rows.len() + all_pairs.len() {
            return Err(CommandError::argument("cursor", "the cursor is past the last entry".into()));
        }
        let entries = rows.into_iter().map(|net| (false, net)).chain(all_pairs.into_iter().map(|pair| (true, pair)));
        for (index, (pair, entry)) in entries.enumerate().skip(offset) {
            let cost = entry.to_string().len() + 1;
            if !pair && page.len() >= limit as usize || used + cost + 22 > cap {
                if page.is_empty() && pairs.is_empty() {
                    return Err(CommandError::Refused("one intent entry exceeds the reply size".into()));
                }
                reply["next_cursor"] = json!(index.to_string());
                break;
            }
            used += cost;
            if pair {
                pairs.push(entry);
            } else {
                page.push(entry);
            }
        }
        reply["nets"] = Value::Array(page);
        reply["decoupling"] = Value::Array(pairs);
        Ok(reply)
    }
}
