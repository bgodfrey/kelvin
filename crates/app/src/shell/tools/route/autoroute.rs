use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use kelvin_engine::core::{Autorouted, Call};
use kelvin_engine::core::job::{Job, Stop};
use kelvin_engine::geom::V2;
use serde_json::{Value, json};

use super::super::{Active, autoroute_card, autoroute_keep, autoroute_panel, autoroute_repair, autoroute_review};
use super::super::super::State;
use super::{Route, advance};
use crate::shell::feedback::Kind;

pub(super) fn action(s: &mut State, action: super::Action) -> bool {
    use super::Action;
    match action {
        Action::RepairMoved => autoroute_repair::start(s),
        Action::KeepRouteArea if autoroute_review::open(s) => autoroute_keep::arm(s),
        Action::KeepRoutes if autoroute_review::open(s) => autoroute_review::keep(s),
        Action::DiscardRoutes if autoroute_review::open(s) => autoroute_review::discard(s),
        Action::RouteAutoroute => autoroute_panel::open(s),
        _ => return false,
    }
    true
}

pub struct AutorouteRun {
    pub(in crate::shell::tools) job: Arc<Job>,
    pairs: Vec<(String, String)>,
    pub(in crate::shell::tools) preview: Option<(usize, std::time::Instant, crate::shell::ghost_diff::Piece)>,
    pub(in crate::shell::tools) args: Value,
    result: Receiver<Result<Autorouted, String>>,
    finished: Arc<AtomicBool>,
}

impl AutorouteRun {
    pub(super) fn shown(job: Arc<Job>) -> AutorouteRun {
        let (send, result) = channel();
        std::mem::forget(send);
        AutorouteRun {
            job,
            preview: None,
            args: json!({}),
            pairs: Vec::new(),
            result,
            finished: Arc::default(),
        }
    }

    pub(in crate::shell::tools) fn spawned(job: Arc<Job>, pairs: Vec<(String, String)>, result: Receiver<Result<Autorouted, String>>, finished: Arc<AtomicBool>) -> AutorouteRun {
        AutorouteRun { job, preview:None, args:json!({}), pairs, result, finished }
    }

    pub(in crate::shell::tools) fn ready(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }
}

pub fn stop(s: &mut State) -> bool {
    let Some(run) = s.tools.autoroute_run.as_ref() else { return false };
    if run.job.stop() == Stop::Run {
        run.job.cancel();
    } else {
        run.job.discard();
    }
    true
}

pub fn forget(s: &mut State) {
    autoroute_card::close(s);
    super::super::autoroute_panel::forget(s);
    if let Some(run) = s.tools.autoroute_run.take() {
        run.job.cancel();
    }
}

pub fn take(s: &mut State) -> bool {
    super::super::autoroute_panel::take_plan(s);
    if s.away.is_some() || s.tools.active.is_some() || !s.tools.select.at_rest() || s.engine.as_ref().is_none_or(|engine| engine.drafting()) {
        return false;
    }
    let Some(run) = &mut s.tools.autoroute_run else { return false };
    let preview_changed = if run.job.discarded() {
        run.preview.take().is_some()
    } else if let Some(checkpoint) = run.job.latest()
        && run
            .preview
            .as_ref()
            .is_none_or(|(len, at, _)| *len != checkpoint.clean_len && at.elapsed().as_millis() >= 500)
    {
        let piece = super::super::autoroute_review::piece(String::new(), &checkpoint.changes);
        run.preview = Some((checkpoint.clean_len, std::time::Instant::now(), piece));
        true
    } else {
        false
    };
    let done = match run.result.try_recv() {
        Ok(done) => done,
        Err(TryRecvError::Empty) => return preview_changed,
        Err(TryRecvError::Disconnected) => Err("The autoroute stopped before it finished.".to_string()),
    };
    let run = s.tools.autoroute_run.take().unwrap();
    if run.job.discarded() {
        s.say(Kind::Info, "Autoroute", "Routes discarded.");
        return true;
    }
    match done {
        Ok(done) => {
            let routed = done.output()["routed"].as_u64().unwrap_or(0);
            if let Some(reference) = run.args["moved"][0].as_str() {
                super::super::autoroute_repair::finish(s, done, reference);
            } else if s.tools.autoroute.options.preview && (routed > 0 || done.output()["failed"].as_array().is_some_and(|v| !v.is_empty())) {
                super::super::autoroute_review::store(s, done, run.pairs);
            } else if s.engine.as_mut().is_some_and(|engine| engine.hand_over_autorouted(done)) {
                if !apply_autoroute(s, Call { command: "board.merge_autorouted".into(), args: json!({}) }) {
                    return true;
                }
                if s.tools.autoroute.options.preview {
                    let card_rows = autoroute_card::rows_of(&s.last_output);
                    autoroute_card::report(s, 0, &card_rows);
                    s.say(Kind::Info, "Autoroute", "Nothing was routed.");
                } else {
                    finished(s);
                }
            } else {
                s.say(Kind::Refusal { near: None }, "Autoroute", "The board changed while it routed, so the routes were not kept. Run it again.");
            }
        }
        Err(error) => s.say(Kind::Refusal { near: None }, "Not done", error),
    }
    true
}

pub(in crate::shell::tools) fn commit_routes(s: &mut State, call: Call) -> Result<bool, String> {
    s.engine_apply(call).map(|edit| edit.is_some())
}

pub(in crate::shell::tools) fn apply_autoroute(s: &mut State, call: Call) -> bool {
    match commit_routes(s, call) {
        Ok(_) => true,
        Err(error) => {
            s.say(Kind::Refusal { near: None }, "Not done", error);
            false
        }
    }
}

pub fn finished(s: &mut State) {
    let output = std::mem::take(&mut s.last_output);
    let routed = output["routed"].as_u64().unwrap_or(0);
    let failed: Vec<Value> = output["failed"].as_array().cloned().unwrap_or_default();
    let entries = output["skipped"].as_array().map_or(&[][..], Vec::as_slice);
    let excluded = entries.iter().filter(|entry| entry["reason"] == "skipped by you").count();
    let skipped_count = entries.len() - excluded;
    let stopped = output["cancelled"].as_bool().unwrap_or(false);
    let not_tried = output["not_tried_count"].as_u64().unwrap_or(0);
    let card_rows = autoroute_card::rows_of(&output);
    s.last_output = output;
    autoroute_card::report(s, routed, &card_rows);
    if stopped {
        s.say(Kind::Info, "Autoroute", format!("Stopped: {routed} routed, {not_tried} not tried."));
        return;
    }
    if !failed.is_empty() {
        let queue: VecDeque<V2> = failed.iter().filter_map(|entry| Some(V2::new(i32::try_from(entry["at"][0].as_i64()?).ok()?, i32::try_from(entry["at"][1].as_i64()?).ok()?))).collect();
        if s.ui.view == crate::shell::View::Board {
            hand_over(s, queue);
        }
        return;
    }
    let mut text = match (routed, skipped_count) {
        (0, 0) => "Nothing to route for the selection.".to_string(),
        (0, count) => format!("{count} connections end in a copper zone: add a via or a track to the pour."),
        (routed, 0) => format!("{routed} connections routed."),
        (routed, count) => format!("{routed} connections routed. {count} end in a copper zone."),
    };
    if excluded > 0 {
        text.push_str(&format!(" {excluded} skipped by you."));
    }
    s.say(Kind::Info, "Autoroute", text);
}

pub fn finish_by_hand(s: &mut State) {
    let queue: VecDeque<V2> = s.last_output["failed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(V2::new(i32::try_from(entry["at"][0].as_i64()?).ok()?, i32::try_from(entry["at"][1].as_i64()?).ok()?)))
        .collect();
    hand_over(s, queue);
}

pub fn hand_over(s: &mut State, queue: VecDeque<V2>) {
    if queue.is_empty() {
        return;
    }
    s.tools.select.cancel();
    s.set_selection(Default::default());
    s.tools.active = Some(Active::Route(Route { queue, looping: true, original_layer: Some(s.doc.active_layer), ..Route::default() }));
    advance(s);
}

#[cfg(test)]
mod tests {
    use kelvin_engine::kiid::Kiid;
    use kelvin_engine::pcb::track::BoardTrack;

    use super::*;
    use crate::shell::open;

    use crate::test_ref::pic_project as pic_path;

    fn start_now(s: &mut State) {
        super::super::super::autoroute_panel::open(s);
        s.tools.autoroute.options.preview = false;
        super::super::super::autoroute_panel::start_run(s);
    }

    fn wait_review(s: &mut State) {
        let began = std::time::Instant::now();
        while s.tools.autoroute.review.is_none() {
            take(s);
            assert!(began.elapsed() < std::time::Duration::from_secs(120), "the run ends in a review: {}", s.last_output);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    #[test]
    #[ignore = "release: two real autoroute runs on the demo board; one-undo atomicity is real but the runs cost far too much per edit"]
    fn the_connections_that_a_run_autoroutes_without_a_failure_are_one_undo_step() {
        let path = std::path::Path::new(pic_path());
        let mut s = State::blank();
        s.install(open::open(path, s.look(), None).unwrap());
        s.ui.view = crate::shell::View::Board;
        let horizontal: Vec<Kiid> = {
            let board = s.engine.as_ref().unwrap().design().pcb();
            board
                .tracks
                .iter()
                .filter_map(|t| match t {
                    BoardTrack::Track(t) if t.mid.is_none() && t.start.y == t.end.y && (t.end.x - t.start.x).abs() > 3_000_000 => Some(t.uuid),
                    _ => None,
                })
                .take(2)
                .collect()
        };
        let ids: Vec<String> = horizontal.iter().map(Kiid::to_string).collect();
        s.engine_apply(Call { command: "board_item.delete".into(), args: json!({ "ids": ids }) }).unwrap();
        let pads: Vec<Kiid> = {
            let design = s.engine.as_ref().unwrap().design();
            let board = design.board.as_ref().map(|(_, board)| &**board).unwrap();
            let edges = design.connectivity().unwrap().unconnected_edges();
            let first = edges.first().expect("the deleted tracks left connections");
            let second = edges.iter().find(|edge| edge.source != first.source && edge.source != first.target && edge.target != first.source && edge.target != first.target).expect("a second connection on other pads");
            vec![board.item_uuid(first.source), board.item_uuid(second.source)]
        };
        let before = s.engine.as_ref().unwrap().design().pcb().tracks.len();
        s.set_selection(pads.into_iter().collect());
        start_now(&mut s);
        assert!(s.tools.active.is_none(), "both connections routed without a hand over: {}", s.last_output);
        assert_eq!(s.last_output["routed"].as_u64(), Some(2), "{}", s.last_output);
        assert!(s.engine.as_ref().unwrap().design().pcb().tracks.len() > before);
        s.history_apply(false).unwrap();
        assert_eq!(s.engine.as_ref().unwrap().design().pcb().tracks.len(), before, "one undo takes the tracks of both connections back");
    }

    #[test]
    fn an_edit_while_an_autoroute_runs_is_refused_and_the_result_is_kept() {
        let (mut s, pad) = one_open_connection();
        let before = s.engine.as_ref().unwrap().design().pcb().tracks.len();
        s.set_selection(std::iter::once(pad).collect());
        start_now(&mut s);
        assert!(s.tools.autoroute_run.is_some(), "the run started");
        let drawing = s.engine.as_ref().unwrap().design().pcb().drawings[0].uuid();
        let refused = s.engine_apply(Call { command: "board_item.delete".into(), args: json!({ "ids": [drawing.to_string()] }) });
        assert!(refused.unwrap_err().contains("locked"), "the edit is refused while the board is locked");
        wait(&mut s);
        let board = s.engine.as_ref().unwrap().design().pcb();
        assert!(board.drawings.iter().any(|item| item.uuid() == drawing), "the refused delete did not happen");
        assert!(board.tracks.len() > before, "the routes of the run are on the board: {} tracks, was {before}", board.tracks.len());
        assert_eq!(s.last_output["routed"].as_u64(), Some(1), "{}", s.last_output);
    }

    #[test]
    fn undo_while_an_autoroute_runs_is_refused() {
        let (mut s, pad) = one_open_connection();
        s.set_selection(std::iter::once(pad).collect());
        start_now(&mut s);
        assert!(s.tools.autoroute_run.is_some(), "the run started");
        assert!(s.history_apply(false).unwrap_err().contains("locked"), "undo is refused while the board is locked");
        wait(&mut s);
    }

    #[test]
    fn leaving_the_project_stops_the_run_and_takes_no_result_of_it() {
        let (mut s, pad) = one_open_connection();
        s.set_selection(std::iter::once(pad).collect());
        start_now(&mut s);
        let job = s.tools.autoroute_run.as_ref().unwrap().job.clone();
        s.forget_work_beside_the_frame();
        assert!(job.cancelled());
        assert!(s.tools.autoroute_run.is_none() && !take(&mut s));
    }

    #[test]
    #[ignore = "release: real long autoroute beside live frames cancelled by Escape; interaction is real but the run dominates test time"]
    fn esc_stops_while_an_autoroute_routes_beside_them() {
        let (mut rt, _) = crate::shell::right_drag_tests::board();
        let mut tracks = 0;
        rt.update(|s: &mut State, _| {
            s.first_frame = true;
            s.waker = Some(Arc::new(|| {}));
            let ids: Vec<String> = s.engine.as_ref().unwrap().design().pcb().tracks.iter().map(|track| track.uuid().to_string()).collect();
            s.engine_apply(Call { command: "board_item.delete".into(), args: json!({ "ids": ids }) }).unwrap();
            let footprints = s.engine.as_ref().unwrap().design().pcb().footprints.iter().map(|footprint| footprint.uuid).collect();
            s.set_selection(footprints);
        });
        for frame in 0.. {
            rt.frame(1.0 / 120.0);
            if frame >= 120 && rt.state.away.is_none() && rt.state.engine.is_some() {
                break;
            }
        }
        rt.update(|s: &mut State, _| {
            tracks = s.engine.as_ref().unwrap().design().pcb().tracks.len();
            start_now(s);
        });
        let s = &rt.state;
        let job = s.tools.autoroute_run.as_ref().unwrap_or_else(|| panic!("the run started: engine {} away {} tool {} selected {}", s.engine.is_some(), s.away.is_some(), s.tools.active.is_some(), s.shown_selection().len())).job.clone();
        for _ in 0..40 {
            rt.frame(1.0 / 120.0);
        }
        assert!(rt.state.tools.autoroute_run.is_some(), "the run lasts longer than the frames measured");
        assert!(rt.state.away.is_none() && rt.state.engine.is_some(), "the engine stays with the frame");
        rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() });
        rt.frame(1.0 / 120.0);
        assert!(job.cancelled(), "Esc reaches the app while it routes");
        while rt.state.tools.autoroute_run.is_some() {
            std::thread::sleep(std::time::Duration::from_millis(5));
            rt.frame(1.0 / 120.0);
        }
        let (done, total) = job.progress();
        assert!(total == 0 || done < total, "stopped early: {done} of {total}");
        assert!(rt.state.engine.as_ref().unwrap().design().pcb().tracks.len() >= tracks);
    }

    fn one_open_connection() -> (State, Kiid) {
        let mut s = State::blank();
        s.install(open::open(std::path::Path::new(pic_path()), s.look(), None).unwrap());
        s.ui.view = crate::shell::View::Board;
        let track = s
            .engine
            .as_ref()
            .unwrap()
            .design()
            .pcb()
            .tracks
            .iter()
            .find_map(|t| match t {
                BoardTrack::Track(t) if t.mid.is_none() && t.start.y == t.end.y && (t.end.x - t.start.x).abs() > 3_000_000 => Some(t.uuid),
                _ => None,
            })
            .unwrap();
        s.engine_apply(Call { command: "board_item.delete".into(), args: json!({ "ids": [track.to_string()] }) }).unwrap();
        let design = s.engine.as_ref().unwrap().design();
        let pad = design.pcb().item_uuid(design.connectivity().unwrap().unconnected_edges()[0].source);
        s.waker = Some(Arc::new(|| {}));
        (s, pad)
    }

    fn wait(s: &mut State) {
        let began = std::time::Instant::now();
        while s.tools.autoroute_run.is_some() {
            take(s);
            assert!(began.elapsed() < std::time::Duration::from_secs(120), "the run ends");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    #[test]
    fn the_board_is_locked_while_a_review_is_open() {
        let (mut s, pad) = one_open_connection();
        s.set_selection(std::iter::once(pad).collect());
        super::super::super::autoroute_panel::open(&mut s);
        super::super::super::autoroute_panel::start_run(&mut s);
        wait_review(&mut s);
        assert!(s.tools.autoroute.review.is_some(), "the finished run waits as a preview");
        let drawing = s.engine.as_ref().unwrap().design().pcb().drawings[0].uuid();
        let refused = s.engine_apply(Call { command: "board_item.delete".into(), args: json!({ "ids": [drawing.to_string()] }) });
        assert!(refused.unwrap_err().contains("locked"), "the edit is refused while the review is open");
        super::super::super::autoroute_review::discard(&mut s);
        assert!(s.tools.autoroute.review.is_none());
        s.engine_apply(Call { command: "board_item.delete".into(), args: json!({ "ids": [drawing.to_string()] }) }).unwrap();
    }

    #[test]
    fn leaving_the_project_with_a_review_open_unlocks_the_board() {
        let (mut s, pad) = one_open_connection();
        s.set_selection(std::iter::once(pad).collect());
        super::super::super::autoroute_panel::open(&mut s);
        super::super::super::autoroute_panel::start_run(&mut s);
        wait_review(&mut s);
        assert!(s.tools.autoroute.review.is_some(), "the finished run waits as a preview");
        s.forget_work_beside_the_frame();
        assert!(s.tools.autoroute.review.is_none(), "the review does not survive into the next project");
        let drawing = s.engine.as_ref().unwrap().design().pcb().drawings[0].uuid();
        s.engine_apply(Call { command: "board_item.delete".into(), args: json!({ "ids": [drawing.to_string()] }) }).unwrap();
    }
    use super::super::super::{autoroute_keep as keep_area, autoroute_panel as panel, autoroute_review as review};

    #[test]
    fn keep_and_route_the_rest_writes_only_the_kept_part_and_starts_a_run_on_the_others() {
        use std::collections::BTreeSet;
        let mut s = State::blank();
        s.install(open::open(std::path::Path::new(pic_path()), s.look(), None).unwrap());
        s.ui.view = crate::shell::View::Board;
        s.waker = Some(Arc::new(|| {}));
        super::super::scenes::delete_open_tracks(&mut s, 12);
        let before = s.engine.as_ref().unwrap().design().pcb().clone();
        panel::open(&mut s);
        panel::start_run(&mut s);
        wait_review(&mut s);
        let (area, kept) = super::super::scenes::two_route_box(&s);
        let done = &s.tools.autoroute.review.as_ref().unwrap().done;
        let mut others: BTreeSet<_> = done
            .entries()
            .iter()
            .filter(|e| !kept.contains(&e.net_name))
            .map(|e| e.net_name.clone())
            .collect();
        for key in ["failed", "not_tried"] {
            others.extend(
                done.output()[key]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|r| r["net"].as_str().unwrap().to_owned()),
            );
        }
        assert!(!others.is_empty());
        keep_area::select(&mut s, area.origin(), area.end());
        keep_area::reroute(&mut s, None);
        let after = s.engine.as_ref().unwrap().design().pcb();
        assert!(before.tracks.iter().all(|old| after.tracks.contains(old)));
        let added: BTreeSet<_> = after
            .tracks
            .iter()
            .filter(|t| !before.tracks.contains(t))
            .map(|t| after.net_name(t.net()).to_owned())
            .collect();
        assert_eq!(added, kept);
        let args = &s
            .tools
            .autoroute_run
            .as_ref()
            .unwrap_or_else(|| panic!("{:?}", s.ui.toasts.last().map(|t| &t.detail)))
            .args;
        assert_eq!(args["nets"], json!(others));
        assert_eq!(args["keep_nets"], json!(kept));
        stop(&mut s);
        wait(&mut s);
    }

    #[test]
    fn a_stale_accept_writes_nothing_and_says_so() {
        let (mut s, pad) = one_open_connection();
        s.set_selection(std::iter::once(pad).collect());
        panel::open(&mut s);
        panel::start_run(&mut s);
        wait_review(&mut s);
        let engine = s.engine.as_mut().unwrap();
        let id = engine.design().pcb().tracks[0].uuid().to_string();
        engine
            .apply_batch(&[Call {
                command: "board_item.delete".into(),
                args: json!({"ids":[id]}),
            }])
            .unwrap();
        let before = kelvin_engine::pcb::write_board(engine.design().pcb());
        review::keep(&mut s);
        assert_eq!(kelvin_engine::pcb::write_board(s.engine.as_ref().unwrap().design().pcb()), before);
        assert!(s.ui.toasts.last().unwrap().detail.starts_with("The board changed"));
    }

}
