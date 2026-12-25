use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

use crate::drawing_sheet::civil_from_days;

const FILE: &str = "kelvin-usage.json";
const LOCK: &str = "kelvin-usage.json.lock";
const CRASHES: &str = "kelvin-crashes";
const URL: &str = "https://trykelvin.app/usage";
const DAY: u64 = 24 * 60 * 60;
const RETRY: u64 = 60 * 60;
const FLUSH: u64 = 60;
const KEPT: usize = 120;
const PARTS: [u64; 5] = [50, 200, 1000, 5000, 20_000];
const AGENTS: [(&str, &str); 12] = [
    ("claude-ai", "claude-desktop"),
    ("claude", "claude-code"),
    ("codex", "codex"),
    ("droid", "droid"),
    ("factory", "droid"),
    ("opencode", "opencode"),
    ("cursor", "cursor"),
    ("windsurf", "windsurf"),
    ("gemini", "gemini"),
    ("zed", "zed"),
    ("vscode", "vscode"),
    ("visual-studio-code", "vscode"),
];

#[derive(Clone, Copy, Debug)]
pub enum Counter {
    Saves,
    Checks,
    Exports,
}

#[derive(Clone, Copy, Debug)]
pub enum Fault {
    Save,
    Update,
}

#[derive(Clone, Copy, Debug)]
pub enum Timed {
    Start,
    Open,
    Check,
}

#[derive(Clone, Debug)]
pub enum Seen {
    App(Option<Counter>),
    AgentJoined(String),
    AgentCalls { client: String, calls: u64, errors: u64 },
    AgentEdit { client: String, accepted: bool },
    Failed(Fault),
    Took { what: Timed, ms: u64, parts: usize },
    Autorouted { routed: u64, failed: u64 },
}

#[derive(Default)]
struct Settings {
    share: bool,
    improve: bool,
    onboarding: Value,
}

#[derive(Default)]
pub struct AgentCalls(Option<Calls>);

struct Calls {
    client: String,
    calls: u64,
    errors: u64,
    kept: Instant,
}

pub fn today() -> u64 {
    now() / DAY
}

pub fn report(seen: Seen) {
    if !counts() {
        return;
    }
    let Some(dir) = crate::project::user_settings_dir() else { return };
    let started = std::thread::Builder::new().name("kelvin-usage".into()).spawn(move || {
        if let Err(error) = report_in(&dir, &seen, now(), post) {
            eprintln!("kelvin: the usage count was not sent: {error}");
        }
    });
    if let Err(error) = started {
        eprintln!("kelvin: the usage count did not start: {error}");
    }
}

impl AgentCalls {
    pub fn joined(&mut self, client: &str) {
        self.keep();
        if counts() {
            self.0 = Some(Calls { client: client.to_owned(), calls: 0, errors: 0, kept: Instant::now() });
            report(Seen::AgentJoined(client.to_owned()));
        }
    }

    pub fn answered(&mut self, failed: bool) {
        let Some(held) = &mut self.0 else { return };
        held.calls += 1;
        held.errors += u64::from(failed);
        if held.kept.elapsed().as_secs() >= FLUSH {
            let client = held.client.clone();
            self.keep();
            report(Seen::AgentJoined(client));
        }
    }

    fn keep(&mut self) {
        let Some(held) = self.0.as_mut().filter(|held| held.calls > 0) else { return };
        let seen = Seen::AgentCalls { client: held.client.clone(), calls: std::mem::take(&mut held.calls), errors: std::mem::take(&mut held.errors) };
        held.kept = Instant::now();
        if let Some(dir) = crate::project::user_settings_dir()
            && let Err(error) = keep(&dir, &seen, now(), false)
        {
            eprintln!("kelvin: the usage count was not kept: {error}");
        }
    }
}

impl Drop for AgentCalls {
    fn drop(&mut self) {
        self.keep();
    }
}

pub fn count_crash(dir: &Path) {
    if counts()
        && let Err(error) = OpenOptions::new().create(true).append(true).open(dir.join(CRASHES)).and_then(|mut file| file.write_all(b"x"))
    {
        eprintln!("kelvin: the crash was not counted: {error}");
    }
}

pub fn opted_out(dir: &Path) {
    if counts()
        && let Err(error) = keep(dir, &Seen::App(None), now(), false)
    {
        eprintln!("kelvin: the usage data that waited was not dropped: {error}");
    }
}

fn counts() -> bool {
    !crate::backplane::compatible() && !cfg!(debug_assertions) && !crate::offline::network_is_forbidden() && std::env::var_os("CI").is_none()
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

fn post(body: &[u8]) -> Result<(), String> {
    let headers = [("Content-Type".to_owned(), "application/json".to_owned())];
    match crate::http_lib::transport::post_bytes(URL, &headers, body) {
        Ok((status, _)) if (200..300).contains(&status) => Ok(()),
        Ok((status, _)) => Err(format!("the server answered {status}")),
        Err(error) => Err(error.to_string()),
    }
}

fn settings(dir: &Path) -> Settings {
    let held = match std::fs::read_to_string(dir.join("kelvin.json")) {
        Ok(text) if text.trim().is_empty() => json!({}),
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(held) => held,
            Err(_) => return Settings::default(),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(_) => return Settings::default(),
    };
    Settings { share: held["usage"]["share"] != false, improve: held["usage"]["improve"] != false, onboarding: held["onboarding"].clone() }
}

fn change<T>(dir: &Path, change: impl FnOnce(&mut Value) -> T) -> Result<T, String> {
    let said = |error: std::io::Error| format!("{}: {error}", dir.join(FILE).display());
    std::fs::create_dir_all(dir).map_err(said)?;
    let lock = OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(LOCK)).map_err(said)?;
    lock.lock().map_err(said)?;
    let mut state = std::fs::read(dir.join(FILE)).ok().and_then(|text| serde_json::from_slice(&text).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    let result = change(&mut state);
    crate::atomic_file::write(&dir.join(FILE), state.to_string().as_bytes()).map_err(said)?;
    Ok(result)
}

fn date(day: u64) -> (i64, i64, i64) {
    civil_from_days(i64::try_from(day).unwrap_or_default())
}

fn agent_named(client: &str) -> &'static str {
    let client = client.to_lowercase().replace(' ', "-");
    AGENTS.iter().find(|(part, _)| client.contains(part)).map_or("other", |(_, name)| name)
}

fn allowed(event: &str, settings: &Settings) -> bool {
    match event {
        "app_active" => true,
        "app_usage" | "agent_active" | "agent_work" => settings.share,
        _ => settings.improve,
    }
}

fn push(state: &mut Value, name: &str, day: u64, properties: Value) {
    let (year, month, date) = date(day);
    let mut event = json!({
        "event": name,
        "day": format!("{year:04}-{month:02}-{date:02}"),
        "version": crate::update_check::RUNNING,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
    });
    if let (Some(event), Value::Object(properties)) = (event.as_object_mut(), properties) {
        event.extend(properties);
    }
    let mut queue = state["queue"].as_array().cloned().unwrap_or_default();
    queue.push(event);
    let extra = queue.len().saturating_sub(KEPT);
    queue.drain(..extra);
    state["queue"] = json!(queue);
}

fn add(state: &mut Value, group: &str, name: &str, count: u64) {
    let held = state["totals"][group][name].as_u64().unwrap_or(0);
    state["totals"][group][name] = json!(held.saturating_add(count));
}

fn first_time(state: &mut Value, list: &str, name: &str) -> bool {
    let mut known = state[list].as_array().cloned().unwrap_or_default();
    let new = !known.iter().any(|known| known == name);
    if new {
        known.push(json!(name));
        state[list] = json!(known);
    }
    new
}

fn new_day(state: &mut Value, place: &str, day: u64, settings: &Settings) {
    let last = state["active"].as_u64();
    let totals = state["totals"].as_object().cloned().unwrap_or_else(Map::new);
    for (group, mut totals) in totals {
        let (name, of) = group.split_once('/').unwrap_or((&group, ""));
        if !of.is_empty() {
            totals["of"] = json!(of);
        }
        push(state, name, last.unwrap_or(day), totals);
    }
    let week = |day: u64| (day + 3) / 7;
    let month = |day: u64| (date(day).0, date(day).1);
    let mut properties = json!({
        "place": place,
        "new_copy": last.is_none() && settings.onboarding["sessions"].as_u64().unwrap_or(0) <= 1,
        "first_this_week": last.is_none_or(|last| week(last) != week(day)),
        "first_this_month": last.is_none_or(|last| month(last) != month(day)),
    });
    if let Some(before) = state["version"].as_str().filter(|before| *before != crate::update_check::RUNNING) {
        properties["updated_from"] = json!(before);
    }
    let launched = settings.onboarding["first_launch_at"].as_u64().map(|ms| ms / 1000 / DAY);
    let first = state["first"].as_u64().or(launched).unwrap_or(day).min(day);
    state["first"] = json!(first);
    if settings.share {
        properties["days_since_start"] = json!(day - first);
    }
    push(state, "app_active", day, properties);
    state["active"] = json!(day);
    state["version"] = json!(crate::update_check::RUNNING);
    state["totals"] = json!({});
    state["agents"] = json!([]);
}

fn steps(state: &mut Value, day: u64, onboarding: &Value) {
    let at = |value: &Value| value.as_u64();
    let board = &onboarding["first_board"];
    let reached = [
        ("agreed", Some(0)),
        ("settings_brought", at(&onboarding["imported"]["at"])),
        ("settings_incomplete", at(&onboarding["imported"]["at"]).filter(|_| onboarding["imported"]["failed"].as_u64().is_some_and(|failed| failed > 0))),
        ("started_fresh", at(&onboarding["started_fresh_at"])),
        ("own_board", at(&board["at"]).filter(|_| board["own"] == true)),
        ("demo_board", at(&board["at"]).filter(|_| board["own"] == false)),
        ("first_check", at(&onboarding["first_check"]["at"])),
        ("agent_asked", at(&onboarding["agents"]["first_message"])),
        ("agent_edit_accepted", at(&onboarding["agents"]["first_accepted"])),
    ];
    for (step, ms) in reached {
        if let Some(ms) = ms
            && first_time(state, "steps", step)
        {
            push(state, "setup_step", day, json!({ "of": step, "minutes": ms / 60_000 }));
        }
    }
}

fn note(state: &mut Value, seen: &Seen, day: u64, crashes: u64, settings: &Settings) {
    let place = if matches!(seen, Seen::AgentJoined(_) | Seen::AgentCalls { .. }) { "mcp" } else { "app" };
    if state["active"].as_u64() != Some(day) {
        new_day(state, place, day, settings);
    }
    match seen {
        Seen::App(None) => {}
        Seen::App(Some(counter)) => {
            let name = match counter {
                Counter::Saves => "saves",
                Counter::Checks => "checks",
                Counter::Exports => "exports",
            };
            add(state, "app_usage", name, 1);
        }
        Seen::AgentJoined(client) => {
            let agent = agent_named(client);
            if first_time(state, "agents", agent) {
                push(state, "agent_active", day, json!({ "of": agent }));
            }
        }
        Seen::AgentCalls { client, calls, errors } => {
            let group = format!("agent_work/{}", agent_named(client));
            add(state, &group, "calls", *calls);
            add(state, &group, "errors", *errors);
        }
        Seen::AgentEdit { client, accepted } => add(state, &format!("agent_work/{}", agent_named(client)), if *accepted { "accepted" } else { "rejected" }, 1),
        Seen::Failed(Fault::Save) => add(state, "faults", "saves", 1),
        Seen::Failed(Fault::Update) => add(state, "faults", "updates", 1),
        Seen::Took { what, ms, parts } => {
            let group = match what {
                Timed::Start => "speed/start",
                Timed::Open => "speed/open",
                Timed::Check => "speed/check",
            };
            if state["totals"][group]["ms"].as_u64().is_none_or(|slowest| slowest < *ms) {
                let parts = PARTS.into_iter().find(|bound| *parts as u64 <= *bound).unwrap_or(100_000);
                state["totals"][group] = json!({ "ms": ms, "parts_up_to": parts });
            }
        }
        Seen::Autorouted { routed, failed } => {
            add(state, "app_usage", "autoroutes", 1);
            add(state, "autoroute", "runs", 1);
            add(state, "autoroute", "routed", *routed);
            add(state, "autoroute", "failed", *failed);
        }
    }
    if crashes > 0 {
        add(state, "faults", "crashes", crashes);
    }
    if settings.improve {
        steps(state, day, &settings.onboarding);
    }
    if let Some(totals) = state["totals"].as_object_mut() {
        totals.retain(|group, _| allowed(group.split('/').next().unwrap_or_default(), settings));
    }
    if let Some(queue) = state["queue"].as_array_mut() {
        queue.retain(|event| allowed(event["event"].as_str().unwrap_or_default(), settings));
        for event in queue.iter_mut().filter_map(Value::as_object_mut).filter(|_| !settings.share) {
            event.remove("days_since_start");
        }
    }
}

fn crashes_since(dir: &Path) -> u64 {
    let path = dir.join(CRASHES);
    let count = std::fs::metadata(&path).map_or(0, |file| file.len());
    if count > 0 && std::fs::remove_file(&path).is_err() { 0 } else { count }
}

fn keep(dir: &Path, seen: &Seen, now: u64, send: bool) -> Result<Vec<Value>, String> {
    change(dir, |state| {
        note(state, seen, now / DAY, crashes_since(dir), &settings(dir));
        let waits = state["tried"].as_u64().is_some_and(|tried| (tried..tried.saturating_add(RETRY)).contains(&now));
        let queue = state["queue"].as_array().cloned().unwrap_or_default();
        if !send || waits || queue.is_empty() {
            return Vec::new();
        }
        state["tried"] = json!(now);
        queue
    })
}

fn report_in(dir: &Path, seen: &Seen, now: u64, send: impl FnOnce(&[u8]) -> Result<(), String>) -> Result<(), String> {
    let due = keep(dir, seen, now, true)?;
    if due.is_empty() {
        return Ok(());
    }
    send(json!({ "events": due }).to_string().as_bytes())?;
    change(dir, |state| {
        if let Some(queue) = state["queue"].as_array_mut() {
            queue.retain(|event| !due.contains(event));
        }
        state["tried"] = Value::Null;
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: u64 = 20_812 * DAY + 100;

    fn sent(dir: &Path, seen: Seen, now: u64) -> Vec<Value> {
        let mut events = Vec::new();
        report_in(dir, &seen, now, |body| {
            events = serde_json::from_slice::<Value>(body).unwrap()["events"].as_array().unwrap().clone();
            Ok(())
        })
        .unwrap();
        events
    }

    fn names(events: &[Value]) -> Vec<&str> {
        events.iter().map(|event| event["event"].as_str().unwrap()).collect()
    }

    fn everything() -> [Seen; 6] {
        let client = "codex-mcp-client".to_owned();
        [
            Seen::App(Some(Counter::Checks)),
            Seen::AgentJoined(client.clone()),
            Seen::AgentCalls { client, calls: 5, errors: 1 },
            Seen::Failed(Fault::Save),
            Seen::Took { what: Timed::Open, ms: 900, parts: 63 },
            Seen::Autorouted { routed: 9, failed: 1 },
        ]
    }

    #[test]
    fn each_switch_keeps_back_what_it_names_and_only_the_active_count_has_none() {
        let dir = crate::test_ref::scratch("usage-switches");
        let basic = ["app_active", "agent_active", "agent_work", "app_usage"];
        let detail = ["autoroute", "faults", "setup_step", "speed"];
        for (choices, expected) in [
            ("{}", [&basic[..], &detail[..]].concat()),
            (r#"{"improve":false}"#, basic.to_vec()),
            (r#"{"share":false}"#, [&["app_active"], &detail[..]].concat()),
            (r#"{"share":false,"improve":false}"#, vec!["app_active"]),
            ("not json", vec!["app_active"]),
        ] {
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            for seen in everything() {
                let _ = report_in(&dir, &seen, START, |_| Err("no network".to_owned()));
            }
            std::fs::write(dir.join("kelvin.json"), format!(r#"{{"usage":{choices}}}"#)).unwrap();
            let events = sent(&dir, Seen::App(None), START + DAY);
            let mut got = names(&events);
            got.sort_unstable();
            got.dedup();
            let mut expected = expected;
            expected.sort_unstable();
            assert_eq!(got, expected, "{choices}: what was counted before the switch is dropped too");
            if choices.contains(r#""share":false"#) {
                assert!(events.iter().all(|event| event["days_since_start"].is_null()), "{choices}: also not in an active count that waited");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn days_without_a_network_are_counted_once_each_on_their_own_date() {
        let dir = crate::test_ref::scratch("usage-days");
        std::fs::create_dir_all(&dir).unwrap();
        for day in 0..2 {
            for second in [0, 7200] {
                report_in(&dir, &Seen::App(Some(Counter::Checks)), START + day * DAY + second, |_| Err("no network".to_owned())).unwrap_err();
            }
        }
        report_in(&dir, &Seen::App(None), START + DAY + 7300, |_| panic!("a failed send waits an hour")).unwrap();
        let events = sent(&dir, Seen::AgentJoined("My Secret Agent".to_owned()), START + 2 * DAY);
        assert_eq!(names(&events), ["app_active", "setup_step", "app_usage", "app_active", "app_usage", "app_active", "agent_active"]);
        let days: Vec<&str> = events.iter().map(|event| event["day"].as_str().unwrap()).collect();
        assert_eq!(days, ["2026-12-25", "2026-12-25", "2026-12-25", "2026-12-26", "2026-12-26", "2026-12-27", "2026-12-27"]);
        assert_eq!((&events[0]["new_copy"], &events[3]["new_copy"]), (&json!(true), &json!(false)));
        assert_eq!((&events[0]["days_since_start"], &events[5]["days_since_start"]), (&json!(0), &json!(2)));
        assert_eq!((&events[2]["checks"], &events[6]["of"]), (&json!(2), &json!("other")), "an unknown agent's name never leaves");
        assert_eq!(sent(&dir, Seen::App(None), START + 2 * DAY + 5), Vec::<Value>::new());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
