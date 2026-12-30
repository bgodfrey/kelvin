use crate::shell::feedback::Kind;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use crate::shell::chrome::{Cut, scrolled};
use crate::shell::net_name::display_net;
use kelvin_engine::core::Call;
use kelvin_engine::core::job::Job;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::plot::fmt::fixed;
use rune::{Cursor, El, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::TextInput;
use serde_json::{Value, json};

use super::{autoroute_card, autoroute_intent};
use super::autoroute_options::{Limit, Options, Scope};
use super::autoroute_review::{self, AutorouteReview};
use super::super::layers_panel::{check_row, choice, disclosure, radio_row};
use super::route;
use super::super::View;
use super::super::checks::panel_kit;
use super::super::chrome::{Weight, button_caps_if};
use super::super::parts::section_heading;
use super::super::State;
use crate::theme::{radius, space, step, text as ty};

mod costs;

const ROUTER_STACK: usize = 8 << 20;
const ROWS_SHOWN: f32 = 6.0;

pub(super) type Pairs = Vec<(String, String)>;

type PlanReply = (Option<Result<Value, String>>, Option<Result<Value, String>>, Option<Result<Value, String>>);

pub(super) struct AutorouteState {
    pub(super) options: Options,
    pub(super) repair: super::autoroute_repair::Prompt,
    pub(super) filter: TextEdit,
    costs: costs::Drafts,
    pub(super) whole: Option<Value>,
    pub(super) selected_desc: Option<Value>,
    pub(super) nets_desc: Option<Value>,
    pub(super) whole_for: Option<String>,
    pub(super) selected_for: Option<String>,
    pub(super) nets_for: Option<String>,
    plan_keys: (Option<String>, Option<String>, Option<String>),
    refresh_again: bool,
    pub(super) plan: Option<Receiver<PlanReply>>,
    pub(super) reading: bool,
    pub(super) plan_error: Option<String>,
    pub(super) more: bool,
    pub(super) open: bool,
    pub(super) review: Option<AutorouteReview>,
}

impl Default for AutorouteState {
    fn default() -> AutorouteState {
        AutorouteState {
            repair: Default::default(),
            options: Options::default(),
            filter: TextEdit::new(""),
            costs: Default::default(),
            whole: None,
            selected_desc: None,
            nets_desc: None,
            whole_for: None,
            selected_for: None,
            nets_for: None,
            plan_keys: (None, None, None),
            refresh_again: false,
            plan: None,
            reading: false,
            plan_error: None,
            more: false,
            open: false,
            review: None,
        }
    }
}

impl AutorouteState {
    pub(super) fn found(&self) -> Option<&Value> {
        match &self.options.scope {
            Scope::Whole => self.whole.as_ref(),
            Scope::Selected => self.selected_desc.as_ref(),
            Scope::Nets(_) => self.nets_desc.as_ref(),
        }
    }
}

pub(super) fn pairs_of(found: &Value) -> Pairs {
    found["pairs"]
        .as_array()
        .map_or_else(Vec::new, |pairs| pairs.iter().filter_map(|pair| Some((pair[0].as_str()?.to_owned(), pair[1].as_str()?.to_owned()))).collect())
}

pub(super) fn connections_word(count: usize) -> &'static str {
    if count == 1 { "connection" } else { "connections" }
}

pub(super) fn routes_word(count: usize) -> &'static str {
    if count == 1 { "route" } else { "routes" }
}

pub(super) fn mm_two(nm: i64) -> String {
    fixed(nm as f64 / 1e6, 2)
}

pub(super) fn mm_trim(nm: i64) -> String {
    let text = fixed(nm as f64 / 1e6, 3);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

pub(super) fn length_mm(nm: i64) -> String {
    let mm = nm as f64 / 1e6;
    if mm < 100.0 {
        return fixed(mm, 1);
    }
    let whole = mm.round() as i64;
    let digits = whole.to_string();
    let mut out = String::new();
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push('\u{2009}');
        }
        out.push(ch);
    }
    out
}

pub(super) fn seconds_text(elapsed_ms: u64) -> String {
    let seconds = elapsed_ms as f64 / 1000.0;
    if seconds < 10.0 {
        fixed(seconds, 1).trim_end_matches(".0").to_owned()
    } else {
        fixed(seconds, 0)
    }
}

fn routable(s: &State) -> Vec<Kiid> {
    s.engine.as_ref().map_or_else(Vec::new, |engine| engine.routable_items(&s.shown_selection()))
}

fn revision_of(s: &State) -> u64 {
    s.engine.as_ref().map_or(0, |engine| engine.revision())
}

fn whole_key(revision: u64) -> String {
    format!("{revision}|whole")
}

fn selected_key(revision: u64, ids: &[Kiid]) -> String {
    let mut key = format!("{revision}|selected");
    for id in ids {
        key.push('|');
        key.push_str(&id.to_string());
    }
    key
}

fn nets_key(revision: u64, scope: &Scope) -> String {
    format!("{revision}|{scope:?}")
}

fn first_reading(s: &State) -> bool {
    let a = &s.tools.autoroute;
    let scope_of = |key: &str| key.split_once('|').map(|(_, scope)| scope.to_owned());
    let unread = |held: &Option<String>, wanted: String| held.as_deref().and_then(scope_of) != scope_of(&wanted);
    a.reading && match &a.options.scope {
        Scope::Whole => a.whole.is_none(),
        Scope::Selected => {
            let ids = routable(s);
            !ids.is_empty() && unread(&a.selected_for, selected_key(0, &ids))
        }
        Scope::Nets(set) => !set.is_empty() && unread(&a.nets_for, nets_key(0, &a.options.scope)),
    }
}

fn needs(s: &State) -> (bool, bool, bool) {
    let revision = revision_of(s);
    let ids = routable(s);
    let a = &s.tools.autoroute;
    let need_whole = a.whole_for.as_deref() != Some(whole_key(revision).as_str());
    let need_selected = !ids.is_empty() && a.selected_for.as_deref() != Some(selected_key(revision, &ids).as_str());
    let need_nets = matches!(&a.options.scope, Scope::Nets(set) if !set.is_empty())
        && a.nets_for.as_deref() != Some(nets_key(revision, &a.options.scope).as_str());
    (need_whole, need_selected, need_nets)
}

fn input_of(s: &mut State, args: &Value) -> Option<kelvin_engine::core::AutorouteInput> {
    match s.engine.as_ref().map(|engine| engine.autoroute_input(args)) {
        Some(Ok(input)) => Some(input),
        Some(Err(error)) => {
            s.tools.autoroute.plan_error = Some(error.to_string());
            None
        }
        None => None,
    }
}

fn describe_all(whole: Option<kelvin_engine::core::AutorouteInput>, selected: Option<kelvin_engine::core::AutorouteInput>, nets: Option<kelvin_engine::core::AutorouteInput>) -> PlanReply {
    (whole.map(|input| input.describe().map_err(|error| error.to_string())), selected.map(|input| input.describe().map_err(|error| error.to_string())), nets.map(|input| input.describe().map_err(|error| error.to_string())))
}

fn apply_reply(s: &mut State, reply: PlanReply) {
    let (whole, selected, nets) = reply;
    let keys = std::mem::take(&mut s.tools.autoroute.plan_keys);
    let mut first_error: Option<String> = None;
    for (slot, key_slot, reply, key) in [
        (&mut s.tools.autoroute.whole, &mut s.tools.autoroute.whole_for, whole, keys.0),
        (&mut s.tools.autoroute.selected_desc, &mut s.tools.autoroute.selected_for, selected, keys.1),
        (&mut s.tools.autoroute.nets_desc, &mut s.tools.autoroute.nets_for, nets, keys.2),
    ] {
        match reply {
            Some(Ok(value)) => {
                *slot = Some(value);
                if key.is_some() {
                    *key_slot = key;
                }
            }
            Some(Err(error)) => {
                *slot = None;
                *key_slot = None;
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
            None => {}
        }
    }
    s.tools.autoroute.reading = false;
    s.tools.autoroute.plan_error = first_error;
    if s.tools.autoroute.refresh_again {
        s.tools.autoroute.refresh_again = false;
        refresh(s);
    }
}

pub(super) fn refresh(s: &mut State) {
    if s.tools.autoroute.plan.is_some() {
        s.tools.autoroute.refresh_again = true;
        return;
    }
    let (need_whole, need_selected, need_nets) = needs(s);
    if !need_whole && !need_selected && !need_nets {
        return;
    }
    s.tools.autoroute.refresh_again = false;
    let revision = revision_of(s);
    s.tools.autoroute.plan_keys = (
        need_whole.then(|| whole_key(revision)),
        need_selected.then(|| selected_key(revision, &routable(s))),
        need_nets.then(|| nets_key(revision, &s.tools.autoroute.options.scope)),
    );
    let whole_input = need_whole.then(|| input_of(s, &json!({}))).flatten();
    let selected_input = need_selected.then(|| input_of(s, &json!({ "items": routable(s).iter().map(Kiid::to_string).collect::<Vec<_>>() }))).flatten();
    let nets_input = need_nets.then(|| {
        let nets: Vec<&String> = match &s.tools.autoroute.options.scope {
            Scope::Nets(set) => set.iter().collect(),
            _ => Vec::new(),
        };
        input_of(s, &json!({ "nets": nets }))
    }).flatten();
    if s.waker.is_none() {
        let reply = describe_all(whole_input, selected_input, nets_input);
        apply_reply(s, reply);
        return;
    }
    let (send, result) = channel();
    let waker = s.waker.clone();
    let spawned = std::thread::Builder::new().name("kelvin-autoroute-plan".into()).stack_size(ROUTER_STACK).spawn(move || {
        let _ = send.send(describe_all(whole_input, selected_input, nets_input));
        if let Some(waker) = waker {
            waker();
        }
    });
    match spawned {
        Ok(_) => {
            s.tools.autoroute.plan = Some(result);
            s.tools.autoroute.reading = true;
        }
        Err(error) => {
            s.tools.autoroute.reading = false;
            s.tools.autoroute.plan_error = Some(error.to_string());
        }
    }
}

pub(super) fn take_plan(s: &mut State) {
    costs::follow(s);
    if let Some(reply) = s.tools.autoroute.plan.as_ref().map(|plan| plan.try_recv()) {
        match reply {
            Ok(reply) => {
                s.tools.autoroute.plan = None;
                apply_reply(s, reply);
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                s.tools.autoroute.plan = None;
                s.tools.autoroute.plan_keys = (None, None, None);
                s.tools.autoroute.refresh_again = false;
                s.tools.autoroute.reading = false;
                s.tools.autoroute.plan_error = Some("the reader stopped".to_string());
            }
        }
    }
    if !s.tools.autoroute.open || s.tools.autoroute.plan.is_some() || s.tools.autoroute.plan_error.is_some() {
        return;
    }
    let (need_whole, need_selected, need_nets) = needs(s);
    if need_whole || need_selected || need_nets {
        refresh(s);
    }
}

pub(super) fn open(s: &mut State) {
    open_with(s, false, Vec::new());
}

pub(super) fn open_again(s: &mut State, nets: Vec<String>) {
    if matches!(s.tools.active, Some(super::Active::Route(_))) {
        super::cancel(s);
    }
    open_with(s, true, nets);
}

fn open_with(s: &mut State, again: bool, nets: Vec<String>) {
    if s.tools.autoroute.review.is_some() || s.tools.autoroute.open {
        crate::shell::dock::open_tab(s, crate::shell::dock::BottomTab::Autoroute, crate::shell::dock::via_of(s));
        return;
    }
    if s.tools.autoroute_run.is_some() {
        s.say(Kind::Refusal { near: None }, "Autoroute", "An autoroute is already running.");
        crate::shell::dock::open_tab(s, crate::shell::dock::BottomTab::Autoroute, crate::shell::dock::via_of(s));
        return;
    }
    if s.tools.active.is_some() {
        s.say(Kind::Refusal { near: None }, "Autoroute", if again { "Finish the current tool, then route again." } else { "Finish the current tool, then route." });
        return;
    }
    if !matches!(s.ui.view, View::Board) {
        return s.say(Kind::Refusal { near: None }, "Autoroute", "The board editor routes.");
    }
    if s.engine.as_ref().is_none() {
        return;
    }
    autoroute_card::close(s);
    if again {
        s.tools.autoroute.options.scope = Scope::Nets(nets.into_iter().collect());
    } else {
        s.tools.autoroute.options.scope = if routable(s).is_empty() { Scope::Whole } else { Scope::Selected };
    }
    s.tools.autoroute.open = true;
    costs::follow(s);
    crate::shell::dock::open_tab(s, crate::shell::dock::BottomTab::Autoroute, crate::shell::dock::via_of(s));
    refresh(s);
}

pub(super) fn close(s: &mut State) {
    s.tools.autoroute.open = false;
    s.tools.autoroute.plan = None;
    s.tools.autoroute.plan_keys = (None, None, None);
    s.tools.autoroute.refresh_again = false;
    s.tools.autoroute.reading = false;
}

pub(super) fn forget(s: &mut State) {
    let mut options = s.tools.autoroute.options.clone();
    options.intent = Default::default();
    s.tools.autoroute = AutorouteState { options, ..AutorouteState::default() };
}

fn count_of(s: &State) -> usize {
    s.tools.autoroute.found().map_or(0, |found| found["connections"].as_u64().unwrap_or(0) as usize)
}

fn status_text(s: &State) -> String {
    let a = &s.tools.autoroute;
    if first_reading(s) {
        return "Reading the board".to_string();
    }
    if a.found().is_none()
        && let Some(cause) = &a.plan_error
    {
        return format!("Could not read the board: {cause}");
    }
    if autoroute_intent::blocking(s).is_some() {
        return "Answer the voltage question first.".into();
    }
    match &a.options.scope {
        Scope::Selected if routable(s).is_empty() => "Select items, or choose Whole board.".to_string(),
        Scope::Nets(set) if set.is_empty() => "Choose at least one net.".to_string(),
        _ if a.found().is_some() && count_of(s) == 0 => "Every connection in this scope is already routed.".to_string(),
        _ => String::new(),
    }
}

pub(super) fn can_route(s: &State) -> bool {
    let a = &s.tools.autoroute;
    a.open && !a.reading && a.found().is_some() && s.engine.as_ref().is_some() && status_text(s).is_empty()
}

pub(super) fn on_key(s: &mut State, ev: &KeyEvent, tx: &Tx) -> bool {
    if !s.tools.autoroute.open || ev.key != rune::Key::Enter {
        return false;
    }
    if s.ui.view != View::Board || !crate::shell::dock::bottom_visible(s) || crate::shell::dock::bottom_tab(s) != crate::shell::dock::BottomTab::Autoroute {
        return false;
    }
    if tx.focused().is_some_and(|key| key.starts_with("autoroute-filter") || key.starts_with(costs::FIELD_KEY)) {
        return false;
    }
    if can_route(s) {
        start_run(s);
        true
    } else {
        false
    }
}

pub(super) fn start_run(s: &mut State) {
    if !s.tools.autoroute.open || autoroute_intent::blocking(s).is_some() {
        return;
    }
    if !matches!(s.ui.view, View::Board) {
        return s.say(Kind::Refusal { near: None }, "Autoroute", "The board editor routes.");
    }
    if s.tools.autoroute_run.is_some() {
        return s.say(Kind::Refusal { near: None }, "Autoroute", "An autoroute is already running.");
    }
    if s.tools.active.is_some() {
        return s.say(Kind::Refusal { near: None }, "Autoroute", "Finish the current tool, then route.");
    }
    if !costs::keep(s) {
        return;
    }
    let options = s.tools.autoroute.options.clone();
    let selected = routable(s);
    match &options.scope {
        Scope::Selected if selected.is_empty() => return,
        Scope::Nets(set) if set.is_empty() => return,
        _ => {}
    }
    let mut args = options.arguments(&selected);
    if args.get("intent_overrides").is_none()
        && let Some(revision) = s.tools.autoroute.found().and_then(|found| found["intent_summary"]["intent_rev"].as_str())
    {
        args["intent_rev"] = json!(revision);
    }
    launch(s, args);
}

pub(super) fn launch(s: &mut State, args: Value) {
    let options = s.tools.autoroute.options.clone();
    let pairs = s.tools.autoroute.found().map_or_else(Vec::new, pairs_of);
    autoroute_card::close(s);
    s.last_output = Value::Null;
    if s.waker.is_none() {
        close(s);
        if route::apply_autoroute(s, Call { command: "board.autoroute".into(), args }) {
            route::finished(s);
        }
        return;
    }
    let input = match s.engine.as_ref().map(|engine| engine.autoroute_input(&args)) {
        Some(Ok(input)) => input,
        Some(Err(error)) => return s.say(Kind::Refusal { near: None }, "Not done", error.to_string()),
        None => return,
    };
    let seconds = args["max_seconds"]
        .as_u64()
        .unwrap_or_else(|| options.preset.map_or(0, |i| [30, 120, 600][i]));
    let job = Arc::new(if seconds == 0 {
        Job::default()
    } else {
        Job::with_limit(Duration::from_secs(seconds))
    });
    let (send, result) = channel();
    let finished = Arc::new(AtomicBool::new(false));
    let (running, waker, ended) = (job.clone(), s.waker.clone(), finished.clone());
    let started = std::thread::Builder::new().name("kelvin-autoroute".into()).stack_size(ROUTER_STACK).spawn(move || {
        let _ = send.send(input.run(&running).map_err(|error| error.to_string()));
        ended.store(true, Ordering::Release);
        if let Some(waker) = waker {
            waker();
        }
    });
    match started {
        Ok(_) => {
            close(s);
            let mut run = route::AutorouteRun::spawned(job, pairs, result, finished);
            run.args = args;
            s.tools.autoroute_run = Some(run);
            crate::shell::dock::open_tab(s, crate::shell::dock::BottomTab::Autoroute, crate::shell::dock::Via::Key);
        }
        Err(error) => s.say(Kind::Refusal { near: None }, "Not done", error.to_string()),
    }
}

pub fn toggle_shove(s: &mut State) {
    s.tools.autoroute.options.shove = !s.tools.autoroute.options.shove;
}

fn toggle_pairs(s: &mut State) {
    s.tools.autoroute.options.pairs = !s.tools.autoroute.options.pairs;
}

fn toggle_vias(s: &mut State) {
    s.tools.autoroute.options.vias = !s.tools.autoroute.options.vias;
}

fn toggle_preview(s: &mut State) {
    s.tools.autoroute.options.preview = !s.tools.autoroute.options.preview;
}

fn toggle_full_check(s: &mut State) {
    s.tools.autoroute.options.check_set = true;
    s.tools.autoroute.options.full_check = !s.tools.autoroute.options.full_check;
}

fn toggle_more(s: &mut State) {
    s.tools.autoroute.more = !s.tools.autoroute.more;
}

fn pick_whole(s: &mut State) {
    s.tools.autoroute.options.scope = Scope::Whole;
    refresh(s);
}

fn pick_selected(s: &mut State) {
    s.tools.autoroute.options.scope = Scope::Selected;
    refresh(s);
}

fn pick_nets(s: &mut State) {
    if !matches!(s.tools.autoroute.options.scope, Scope::Nets(_)) {
        s.tools.autoroute.options.scope = Scope::Nets(BTreeSet::new());
    }
    refresh(s);
}

fn pick_limit(s: &mut State, index: usize) {
    s.tools.autoroute.options.limit_set = true;
    s.tools.autoroute.options.limit = [Limit::None, Limit::Minute, Limit::FiveMinutes, Limit::QuarterHour][index];
}

fn toggle_net(s: &mut State, name: &str) {
    if let Scope::Nets(set) = &mut s.tools.autoroute.options.scope {
        if !set.remove(name) {
            set.insert(name.to_string());
        }
    }
    refresh(s);
}

fn toggle_class(s: &mut State, members: Vec<String>) {
    if let Scope::Nets(set) = &mut s.tools.autoroute.options.scope {
        if members.iter().all(|name| set.contains(name)) {
            for name in &members {
                set.remove(name);
            }
        } else {
            for name in members {
                set.insert(name);
            }
        }
    }
    refresh(s);
}

pub fn dock_header(s: &State) -> Option<El> {
    let c = &s.theme.c;
    let words = if s.tools.autoroute.review.is_some() {
        "Routes are a preview. Nothing is on the board until you keep them."
    } else if s.tools.autoroute.open && !s.tools.autoroute.options.preview {
        "Routes go straight onto the board. Undo removes them in one step."
    } else if s.tools.autoroute.open {
        "Nothing moves until you keep the routes."
    } else {
        return None;
    };
    Some(text(words.to_string()).font(ty::LABEL).color(c.ink).ml(step::S4))
}

pub fn dock_body(s: &State) -> Option<El> {
    if s.tools.autoroute.review.is_some() {
        return Some(autoroute_review::body(s));
    }
    if s.tools.autoroute.open {
        if s.ui.view != View::Board {
            return None;
        }
        return Some(setup_body(s));
    }
    autoroute_card::body(s)
}

fn nets_word(count: usize) -> &'static str {
    if count == 1 { "net" } else { "nets" }
}

fn items_word(count: usize) -> &'static str {
    if count == 1 { "item" } else { "items" }
}

fn filter_of(s: &mut State) -> &mut TextEdit {
    &mut s.tools.autoroute.filter
}

fn heading(s: &State, words: &str) -> El {
    row().h(space::ROW_H).px(space::ROW_PAD).items_center().child(section_heading(&s.theme.c, words.to_string()))
}

fn net_row(s: &State, name: String, connections: usize, ticked: bool) -> El {
    let c = &s.theme.c;
    let pressed = name.clone();
    row().key(format!("autoroute-net-{name}"))
        .h(space::ROW_H)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .role("checkbox")
        .checked(ticked)
        .label(display_net(&name))
        .on_press(move |s: &mut State| toggle_net(s, &pressed))
        .child(crate::shell::chrome::tick(c, ticked))
        .child(Cut::Middle.text(display_net(&name)).font(ty::MONO).color(c.ink).grow(1.0).min_w(0.0))
        .child(text(connections.to_string()).font(ty::FIGURE).color(c.ink))
}

fn class_chip(s: &State, class: String, members: Vec<String>) -> El {
    let c = &s.theme.c;
    let ticked = matches!(&s.tools.autoroute.options.scope, Scope::Nets(set) if members.iter().all(|name| set.contains(name)));
    let count = members.len();
    row().key(format!("autoroute-class-{class}"))
        .h(24.0)
        .px(8.0)
        .gap(4.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if ticked { c.active } else { c.hover })
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .role("checkbox")
        .checked(ticked)
        .label(format!("Net class {class}, {count} nets"))
        .on_press(move |s: &mut State| toggle_class(s, members.clone()))
        .child(text(format!("{class} {count}")).font(ty::FIGURE).color(c.ink))
}

fn whole_nets(s: &State) -> Vec<(String, String, usize)> {
    let Some(whole) = s.tools.autoroute.whole.as_ref() else { return Vec::new() };
    whole["nets"]
        .as_array()
        .map_or_else(Vec::new, |nets| nets.iter().map(|net| (net["net"].as_str().unwrap_or_default().to_owned(), net["class"].as_str().unwrap_or("Default").to_owned(), net["connections"].as_u64().unwrap_or(0) as usize)).collect())
}

fn chosen_section(s: &State) -> El {
    let c = &s.theme.c;
    let k = panel_kit(c);
    let mut by_class: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, class, _) in whole_nets(s) {
        by_class.entry(class).or_default().push(name);
    }
    let chips: Vec<El> = by_class.into_iter().map(|(class, members)| class_chip(s, class, members)).collect();
    let needle = s.tools.autoroute.filter.text.trim().to_lowercase();
    let nets = whole_nets(s);
    let shown: Vec<El> = nets
        .iter()
        .filter(|(name, _, _)| needle.is_empty() || display_net(name).to_lowercase().contains(&needle))
        .map(|(name, _, connections)| {
            let on = matches!(&s.tools.autoroute.options.scope, Scope::Nets(set) if set.contains(name));
            net_row(s, name.clone(), *connections, on)
        })
        .collect();
    let empty = if s.tools.autoroute.whole.is_none() {
        Some(if s.tools.autoroute.reading { "Reading the board".to_string() } else { String::new() })
    } else if shown.is_empty() {
        Some(if needle.is_empty() { "No nets with open connections.".to_string() } else { format!("No nets match \u{201c}{}\u{201d}.", s.tools.autoroute.filter.text.trim()) })
    } else {
        None
    };
    let filter = TextInput::new(&s.tools.autoroute.filter).width(None).label("Filter nets").placeholder(" Filter nets").text_style(ty::LABEL).height(28.0).on_edit(filter_of).build(&k).key("autoroute-filter").w_full();
    col().key("autoroute-chosen")
        .child(heading(s, "Chosen nets"))
        .child(row().px(8.0).pb(4.0).child(filter))
        .children((!chips.is_empty()).then(|| row().key("autoroute-classes").px(8.0).pb(4.0).gap(4.0).items_center().children(chips)))
        .child(scrolled(col().key("autoroute-nets").max_h(space::ROW_H * ROWS_SHOWN)).children(shown))
        .children(empty.filter(|words| !words.is_empty()).map(|words| row().px(8.0).py(4.0).child(text(words).font(ty::LABEL).color(c.ink_muted))))
}

fn found_row(s: &State, label: &str, value: String, warn: bool) -> El {
    let c = &s.theme.c;
    row().key(format!("autoroute-found-{label}"))
        .min_h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(8.0)
        .items_center()
        .child(el().w(132.0).child(text(label.to_string()).font(ty::LABEL).color(c.ink)))
        .child(text(value).font(ty::FIGURE).color(if warn { c.warning } else { c.ink }).grow(1.0).min_w(0.0).wrap())
}

fn found_section(s: &State) -> El {
    let c = &s.theme.c;
    let mut rows: Vec<El> = Vec::new();
    match s.tools.autoroute.found() {
        Some(found) => {
            let layers: Vec<&str> = found["layers"].as_array().map_or_else(Vec::new, |layers| layers.iter().filter(|layer| layer["searched"].as_bool().unwrap_or(false)).filter_map(|layer| layer["layer"].as_str()).collect());
            if !layers.is_empty() {
                rows.push(found_row(s, "Layers", layers.join(", "), false));
            }
            let mut widths: BTreeMap<String, i64> = BTreeMap::new();
            if let Some(nets) = found["nets"].as_array() {
                for net in nets {
                    widths.entry(net["class"].as_str().unwrap_or("Default").to_owned()).or_insert(net["width_nm"].as_i64().unwrap_or(0));
                }
            }
            if !widths.is_empty() {
                let value = widths.iter().map(|(class, width)| format!("{class} {} mm", mm_two(*width))).collect::<Vec<_>>().join(", ");
                rows.push(found_row(s, "Widths", value, false));
            }
            let pairs = pairs_of(found);
            if !pairs.is_empty() {
                let shown = pairs.iter().take(2).map(|(a, b)| format!("{} / {}", display_net(a), display_net(b))).collect::<Vec<_>>().join(", ");
                let mut value = format!("{}: {shown}", pairs.len());
                if pairs.len() > 2 {
                    value.push_str(&format!(" and {} more", pairs.len() - 2));
                }
                if !s.tools.autoroute.options.pairs {
                    value.push_str(" \u{b7} routed as separate nets");
                }
                rows.push(found_row(s, "Differential pairs", value, false));
            }
            let rules = found["length_rules"].as_u64().unwrap_or(0);
            if rules > 0 {
                rows.push(found_row(s, "Length rules", rules.to_string(), false));
            }
            let entries = found["skipped"].as_array().map_or(&[][..], Vec::as_slice);
            let excluded = entries.iter().filter(|entry| entry["reason"] == "skipped by you").count();
            if excluded > 0 {
                rows.push(found_row(s, "Skipped by you", excluded.to_string(), false));
            }
            let skipped = entries.len() - excluded;
            if skipped > 0 {
                let value = if skipped == 1 { "1 connection ends in a copper zone".to_string() } else { format!("{skipped} connections end in a copper zone") };
                rows.push(found_row(s, "Not routed", value, true));
            }
        }
        None if s.tools.autoroute.reading => {
            rows.push(row().px(space::ROW_PAD).py(4.0).child(text("Reading the board".to_string()).font(ty::LABEL).color(c.ink)));
        }
        None => {}
    }
    col().key("autoroute-found-section").child(heading(s, "What the router found")).children(rows)
}

fn left_cell(s: &State) -> El {
    let nets = matches!(s.tools.autoroute.options.scope, Scope::Nets(_));
    scrolled(col().key("autoroute-left").grow(1.0).min_w(0.0).min_h(0.0).h_full())
        .children(nets.then(|| chosen_section(s)))
        .child(autoroute_intent::section(s))
        .child(found_section(s))
}

fn scope_label(s: &State, words: &str) -> El {
    row().h(space::FIELD_H).px(8.0).items_center().child(text(words.to_string()).font(ty::LABEL).color(s.theme.c.ink))
}

fn whole_right(s: &State) -> String {
    s.tools.autoroute.whole.as_ref().map_or_else(|| "\u{2026}".to_string(), |whole| {
        let count = whole["connections"].as_u64().unwrap_or(0) as usize;
        format!("{count} {}", connections_word(count))
    })
}

fn selected_right(s: &State) -> String {
    let ids = routable(s);
    if ids.is_empty() {
        "Nothing selected".to_string()
    } else if matches!(s.tools.autoroute.options.scope, Scope::Selected) {
        format!("{} {}", count_of(s), connections_word(count_of(s)))
    } else {
        format!("{} {}", ids.len(), items_word(ids.len()))
    }
}

fn nets_right(s: &State) -> String {
    let set_len = match &s.tools.autoroute.options.scope {
        Scope::Nets(set) => set.len(),
        _ => 0,
    };
    if matches!(s.tools.autoroute.options.scope, Scope::Nets(_))
        && s.tools.autoroute.found().is_some()
    {
        format!("{} {}, {} {}", set_len, nets_word(set_len), count_of(s), connections_word(count_of(s)))
    } else {
        format!("{} {}", set_len, nets_word(set_len))
    }
}

fn right_cell(s: &State) -> El {
    let c = &s.theme.c;
    let k = panel_kit(c);
    let a = &s.tools.autoroute;
    let o = &a.options;
    let pairs_exist = a.found().is_some_and(|found| !pairs_of(found).is_empty());
    let selected_enabled = !routable(s).is_empty();
    let more_rows = col().key("autoroute-more-body")
        .child(radio_row(s, "autoroute-scope-whole", "Whole board", matches!(o.scope, Scope::Whole), &whole_right(s), true, pick_whole))
        .child(radio_row(s, "autoroute-scope-selected", "Selected items", matches!(o.scope, Scope::Selected), &selected_right(s), selected_enabled, pick_selected))
        .child(radio_row(s, "autoroute-scope-nets", "Chosen nets", matches!(o.scope, Scope::Nets(_)), &nets_right(s), true, pick_nets))
        .children(pairs_exist.then(|| check_row(s, "autoroute-pairs", "Route differential pairs together", o.pairs, Vec::new(), toggle_pairs).help("Slower, and not every pair can be coupled. A pair that cannot is routed as two nets.")))
        .child(check_row(s, "autoroute-vias", "Use vias", o.vias, Vec::new(), toggle_vias))
        .child(scope_label(s, "Routing effort"))
        .child(choice(
            s,
            "autoroute-preset",
            &[
                ("Fast", "30 seconds without variants or manufacturing improvements"),
                ("Balanced", "Two minutes with a full check"),
                ("Thorough", "Ten minutes with a full check"),
            ],
            o.preset.unwrap_or(1),
            |s, index| {
                let options = &mut s.tools.autoroute.options;
                options.preset = Some(index);
                if !options.check_set {
                    options.full_check = index != 0;
                }
            },
        ))
        .child(scope_label(s, "Favour"))
        .child(costs::section(s))
        .child(scope_label(s, "Time limit"))
        .child(row().pb(4.0).child(choice(s, "autoroute-limit", &[("None", "No time limit"), ("1 min", "Stop after 1 minute and keep what is routed"), ("5 min", "Stop after 5 minutes and keep what is routed"), ("15 min", "Stop after 15 minutes and keep what is routed")], o.limit.index(), pick_limit)))
        .child(check_row(s, "autoroute-preview", "Preview before keeping", o.preview, Vec::new(), toggle_preview)
            .help("Show the proposed routes before adding them to the board."))
        .child(check_row(s, "autoroute-full-check", "Check all rules (slower)", o.full_check, Vec::new(), toggle_full_check)
            .help("Check the result against every design rule."));
    let status = status_text(s);
    let count = count_of(s);
    let label = if a.found().is_some() { format!("Route {count} {}", connections_word(count)) } else { "Route".to_string() };
    let button = button_caps_if(&k, c, "autoroute-route", &label, vec!["Enter".to_string()], Weight::Primary, can_route(s))
        .help("Route (Enter)")
        .on_press(|s: &mut State| start_run(s));
    row().key("autoroute-right")
        .w(232.0)
        .h_full()
        .min_h(0.0)
        .shrink()
        .child(el().w(1.0).h_full().fill(c.rule))
        .child(col().key("autoroute-right-col").grow(1.0).min_w(0.0).min_h(0.0).h_full()
            .child(col().key("autoroute-right-body").grow(1.0).min_w(0.0).min_h(0.0).px(8.0).pt(4.0).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(16.0)
                .children(first_reading(s).then(|| el().h(2.0).w_full().my(4.0).fill(c.rule)))
                .child(check_row(s, "autoroute-shove", "Allow moving existing tracks", o.shove, Vec::new(), toggle_shove).help("Off: every track and via on the board stays exactly as it is."))
                .child(disclosure(s, "autoroute-more", "More options", None, a.more, toggle_more))
                .children(a.more.then(|| more_rows)))
            .children(autoroute_intent::banner(s))
            .children((!status.is_empty()).then(|| row().key("autoroute-status").px(16.0).py(4.0).child(text(status).font(ty::FIGURE).color(c.ink).wrap())))
            .child(row().key("autoroute-route-row").px(16.0).py(8.0).child(button.w_full())))
}

fn setup_body(s: &State) -> El {
    row().key("autoroute-setup").w_full().grow(1.0).min_h(0.0).min_w(0.0).h_full()
        .child(left_cell(s))
        .child(right_cell(s))
}
