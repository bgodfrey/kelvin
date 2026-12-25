use super::{DraftMark, Engine, HostState};

pub(crate) struct Savepoint {
    draft: DraftMark,
    reports: usize,
    pours: usize,
    routes: usize,
    build_failed: bool,
}

impl HostState {
    pub(crate) fn savepoint(&self) -> Savepoint {
        Savepoint {
            draft: self.draft.mark(),
            reports: self.reports.len(),
            pours: self.refilled.len(),
            routes: self.outputs.autoroute.len(),
            build_failed: self.outputs.build_failure.is_some(),
        }
    }

    pub(crate) fn rewind(&mut self, engine: &mut Engine, mark: Savepoint) {
        engine.rewind_draft(&mut self.draft, mark.draft);
        self.reports.truncate(mark.reports);
        self.refilled.truncate(mark.pours);
        self.outputs.autoroute.truncate(mark.routes);
        if !mark.build_failed {
            self.outputs.build_failure = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::Mode;
    use crate::tests::{engine, go, value};

    #[test]
    fn a_rejected_attempt_cannot_hide_an_earlier_move_by_replacing_its_checkpoint() {
        let mut engine = engine("attempt-checkpoint");
        let script = r#"
kelvin.checkpoint("before");
kelvin.apply("item.move", {ids:["R1"], dx:mm(1)});
kelvin.attempt(() => {
    kelvin.checkpoint("before");
    kelvin.attempt(() => kelvin.checkpoint("discarded"));
    return false;
});
const missing = kelvin.attempt(() => kelvin.changes("discarded"));
kelvin.attempt(() => kelvin.checkpoint("after"));
return [kelvin.changes("before").differences, missing.ok, kelvin.changes("after").differences];
"#;
        assert_eq!(value(go(&mut engine, script, Mode::Apply)), json!([1, false, 0]));
        let mut names = engine.checkpoint_names().collect::<Vec<_>>();
        names.sort_unstable();
        assert_eq!(names, ["after", "before"]);
        let read = "return ['before','after'].map(name => kelvin.changes(name).differences)";
        assert_eq!(value(go(&mut engine, read, Mode::Apply)), json!([1, 0]));
    }

    #[test]
    fn a_document_that_only_a_rejected_attempt_changed_is_not_written_by_the_next_save() {
        let mut engine = engine("attempt-unsaved");
        let script = r#"
kelvin.apply("drc_rules.set", {text: "(version 1)\n"});
kelvin.attempt(() => { kelvin.apply("item.move", {ids:["R1"], dx:mm(3)}); return false; });
"#;
        assert_eq!(value(go(&mut engine, script, Mode::Apply)), json!(null));
        assert_eq!(engine.ax().summary().unsaved.iter().filter(|name| name.ends_with(".kicad_pcb")).count(), 0);
        assert!(!engine.ax().summary().unsaved.is_empty());
    }
}
