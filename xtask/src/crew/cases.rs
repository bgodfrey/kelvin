#[path = "cases_product.rs"]
mod cases_product;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use kelvin_ax::access::Job;
use kelvin_engine::core::task_merge::{self, Prepared};
use kelvin_engine::core::{Author, Call, Engine};
use kelvin_ax::crew::{self, Cause, Party, Phase, Teammate};
use serde_json::{Value, json};

use super::{World, board_in, kelvin, processes};

const WORKERS: usize = 8;

type Outcome = Result<String, String>;

fn team(levels: usize) -> Vec<Teammate> {
    if levels == 0 {
        return Vec::new();
    }
    vec![Teammate { bot: "layout".into(), name: String::new(), made_by: None, access: Job::Layout, model: None, most: 16, project: None, helpers: Vec::new(), team: team(levels - 1) }]
}

fn starts(names: &[&str]) -> Value {
    json!({"crew": {"start": names.iter().map(|name| json!({"name": name, "bot": "layout", "job": format!("Do the part of {name}."), "share": 0.3})).collect::<Vec<_>>()}})
}

fn require(held: bool, what: &str) -> Result<(), String> {
    if held { Ok(()) } else { Err(what.to_owned()) }
}

fn finish(mut child: Child) -> Result<(), String> {
    require(child.wait().map_err(|error| error.to_string())?.success(), "the runner did not reach rest")
}

fn phases(world: &World) -> Result<Vec<(String, Phase)>, String> {
    Ok(world.crew()?.crew.members().map(|member| (member.seat.name.clone(), member.phase.clone())).collect())
}

fn all_done(world: &World) -> Result<(), String> {
    let found = phases(world)?;
    require(found.iter().all(|(_, phase)| *phase == Phase::Done), &format!("not all done: {found:?}"))
}

fn scripts(list: Vec<(&str, Value)>) -> Vec<(String, Value)> {
    list.into_iter().map(|(name, script)| (name.to_owned(), script)).collect()
}

fn scenario() -> Vec<(String, Value)> {
    scripts(vec![
        ("lead", json!([{"edit": "LEAD"}, starts(&["h1", "h2", "h3"]), {"crew": {"say": [{"to": "person", "ask": true, "text": "Which fab?"}]}}, {"wait": ["h1", "h2", "h3"]}, {"crew": {"take": "h1"}}, {"crew": {"take": "h2"}}, {"crew": {"take": "h3"}}, {"end": "Three helpers finished."}])),
        ("h1", json!([{"setup": {"net_classes": {"classes": [{"name": "HELP1", "track_width_mm": 0.4}]}}}, {"edit": "HELP1"}, {"crew": {"say": [{"to": "h2", "ask": true, "text": "Which side?"}]}}, {"end": "h1 done."}])),
        ("h2", json!([{"answer": "Top side."}, {"setup": {"net_classes": {"classes": [{"name": "HELP2", "via_mm": 0.8, "via_drill_mm": 0.4}]}}}, {"edit": "HELP2"}, {"end": "h2 done."}])),
        ("h3", json!([{"edit": "HELP3"}, {"end": "h3 done."}])),
    ])
}

fn answer_person(world: &World, child: &mut Child) -> Result<(), String> {
    let limit = Instant::now() + Duration::from_secs(120);
    while Instant::now() < limit {
        if let Ok(listed) = world.crew()
            && let Some(question) = listed.crew.for_person()
        {
            let _ = crew::answer(&world.work(), &listed.id, question.number, "Any fab.");
        }
        if child.try_wait().map_err(|error| error.to_string())?.is_some() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("the runner did not end".to_owned())
}

fn end_state(world: &World) -> Result<(), String> {
    all_done(world)?;
    for (member, text) in [("lead", "LEAD"), ("h1", "HELP1"), ("h2", "HELP2"), ("h3", "HELP3")] {
        require(world.copy(member).contains(text), &format!("{member} lacks {text}; {}", world.lines("errors.log").join(" / ")))?;
    }
    for text in ["HELP1", "HELP2", "HELP3"] {
        let times = world.copy("lead").matches(&format!("\"{text}\"")).count();
        require(times == 1, &format!("the lead's copy has {text} {times} times; {}", world.lines("errors.log").join(" / ")))?;
    }
    let listed = world.crew()?;
    require(listed.crew.open_questions().next().is_none(), "a question is still open")?;
    let project = std::fs::read_to_string(world.root.join("project/p.kicad_pcb")).map_err(|error| error.to_string())?;
    require(!project.contains("HELP") && !project.contains("LEAD"), "the person's project was written")
}

fn one(base: &Path) -> Outcome {
    let world = World::new(base, "one", false, &scenario())?;
    world.start(team(1), Vec::new())?;
    let mut child = world.run(60)?;
    answer_person(&world, &mut child)?;
    finish(child)?;
    end_state(&world)?;
    accepted(&world)?;
    let longest = prompt_tokens(&world)?;
    Ok(format!("4 members, {} journal lines, longest launch about {longest} tokens; the lead took all three results", world.journal_lines()))
}

fn accepted(world: &World) -> Result<(), String> {
    let project = world.root.join("project/p.kicad_pro");
    let mut engine = Engine::open(&project).map_err(|error| error.to_string())?;
    let own = [Call { command: "net_classes.merge".into(), args: json!({"classes": [{"name": "MINE", "track_mm": 0.3}]}) }];
    engine.apply_batch(&own).map_err(|error| error.to_string())?;
    let changes = crew::proposal(&crew::crews(&world.work()).join(&world.crew()?.id))?;
    let Prepared::Ready(parked) = task_merge::prepare(&mut engine, &changes.original, &changes.proposed, &Default::default(), None)? else {
        return Err("the lead's changes do not fit the person's own".to_owned());
    };
    engine.commit_parked(parked, "take", Author::Human)?;
    let classes = |engine: &Engine| engine.query("setup", &json!({"page": "net_classes"})).map(|page| page.to_string()).map_err(|error| error.to_string());
    engine.save().map_err(|error| error.to_string())?;
    let saved = classes(&Engine::open(&project).map_err(|error| error.to_string())?)?;
    require(["MINE", "HELP1", "HELP2"].iter().all(|name| saved.contains(name)), &format!("accepted net classes were lost: {saved}"))?;
    engine.undo().ok_or("nothing to undo")?;
    let undone = classes(&engine)?;
    require(undone.contains("MINE") && !undone.contains("HELP"), &format!("one undo left the bot's settings: {undone}"))
}

fn prompt_tokens(world: &World) -> Result<usize, String> {
    let mut longest = 0;
    for entry in std::fs::read_dir(&world.root).map_err(|error| error.to_string())?.flatten() {
        if entry.file_name().to_string_lossy().starts_with("prompts-h") {
            let text = std::fs::read_to_string(entry.path()).map_err(|error| error.to_string())?;
            longest = text.split("----\n").map(|part| part.len() / 4).max().unwrap_or(0).max(longest);
        }
    }
    require(longest < 600, &format!("a helper's launch says {longest} tokens"))?;
    let lead = world.lines("prompts-lead.log").join("\n").split("----\n").map(|part| part.len() / 4).max().unwrap_or(0);
    require(lead < 1050, &format!("the lead's launch says {lead} tokens"))?;
    Ok(longest.max(lead))
}

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides.max(1) as u64) as usize
    }
}

fn pids(world: &World, role: &str) -> Vec<u32> {
    let listed: Vec<u32> = std::fs::read_dir(world.root.join("pids")).into_iter().flatten().flatten()
        .filter(|entry| std::fs::read_to_string(entry.path()).is_ok_and(|text| text == role))
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .collect();
    let mut found: Vec<u32> = processes(&listed).into_iter().filter(|&(_, zombie)| !zombie).map(|(pid, _)| pid).collect();
    found.sort_unstable();
    found
}

fn kill(pid: u32) {
    let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
}

struct Story {
    name: &'static str,
    make: fn(&Path, &str) -> Result<World, String>,
    ended: fn(&World) -> Result<(), String>,
}

fn helped(base: &Path, name: &str) -> Result<World, String> {
    let world = World::new(base, name, false, &scenario())?;
    world.start(team(1), Vec::new())?;
    Ok(world)
}

fn killed_at(base: &Path, story: &Story, line: usize, seed: u64) -> Result<&'static str, String> {
    let world = (story.make)(base, &format!("{}-{line}", story.name))?;
    let mut dice = Dice(seed ^ (line as u64 * 0x9e37_79b9) | 1);
    let target = ["runner", "agent", "server"][dice.roll(3)];
    let mut child = world.run(60)?;
    let limit = Instant::now() + Duration::from_secs(120);
    let mut hit = None;
    while hit.is_none() && Instant::now() < limit {
        if let Ok(listed) = world.crew()
            && let Some(question) = listed.crew.for_person()
        {
            let _ = crew::answer(&world.work(), &listed.id, question.number, "Any fab.");
        }
        if world.journal_lines() >= line {
            if target == "runner" {
                let _ = child.kill();
                let _ = child.wait();
                child = world.run(60)?;
                hit = Some("runner");
            } else {
                let found = pids(&world, target);
                if !found.is_empty() {
                    kill(found[dice.roll(found.len())]);
                    hit = Some(target);
                }
            }
        }
        if child.try_wait().map_err(|error| error.to_string())?.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    answer_person(&world, &mut child)?;
    finish(child)?;
    (story.ended)(&world).map_err(|why| format!("kill of the {target} at line {line}: {why}"))?;
    Ok(hit.unwrap_or("none"))
}

fn killed_everywhere(base: &Path, story: &Story) -> Outcome {
    let first = (story.make)(base, &format!("{}-base", story.name))?;
    let mut child = first.run(60)?;
    answer_person(&first, &mut child)?;
    finish(child)?;
    (story.ended)(&first)?;
    let lines = first.journal_lines();
    let seed = 4101;
    let next = Mutex::new(3..=lines);
    let results = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..WORKERS {
            scope.spawn(|| {
                loop {
                    let Some(line) = next.lock().expect("not poisoned").next() else { break };
                    let result = killed_at(base, story, line, seed);
                    results.lock().expect("not poisoned").push((line, result));
                }
            });
        }
    });
    let results = results.into_inner().expect("not poisoned");
    let failed: Vec<&String> = results.iter().filter_map(|(_, result)| result.as_ref().err()).collect();
    let count = |what: &str| results.iter().filter(|(_, result)| *result == Ok(match what { "runner" => "runner", "agent" => "agent", "server" => "server", _ => "none" })).count();
    require(failed.is_empty(), &format!("{} of {} runs differ: {}", failed.len(), results.len(), failed.iter().take(5).map(|why| why.as_str()).collect::<Vec<_>>().join(" | ")))?;
    Ok(format!("seed {seed}: {} runs, one at each journal line 3..{lines}; killed runner {}, agent {}, server {}, too late {}", results.len(), count("runner"), count("agent"), count("server"), count("none")))
}

fn kills(base: &Path) -> Outcome {
    killed_everywhere(base, &Story { name: "kill", make: helped, ended: end_state })
}

fn unplaced(base: &Path, name: &str) -> Result<World, String> {
    let help = |text: &str| json!([{"edit": text}, {"end": "Drawn."}]);
    let list = scripts(vec![
        ("lead", json!([{"do": "kelvin.board.setOutline({rect:[100,100,130,130]})"}, {"edit": "LEAD"}, starts(&["h1", "h2"]), {"wait": ["h1", "h2"]}, {"crew": {"take": "h1"}}, {"crew": {"take": "h2"}}, {"end": "Made."}])),
        ("h1", help("HELP1")),
        ("h2", help("HELP2")),
    ]);
    let world = World::new(base, name, false, &list)?;
    world.open(None, team(1), Vec::new(), false)?;
    Ok(world)
}

fn holds_all(board: &str) -> bool {
    ["LEAD", "HELP1", "HELP2"].iter().all(|text| board.matches(&format!("\"{text}\"")).count() == 1)
}

fn made(world: &World) -> Result<(), String> {
    all_done(world)?;
    require(holds_all(&world.copy("lead")), &format!("the new project lacks an edit; {}", world.lines("errors.log").join(" / ")))
}

fn nothing(base: &Path) -> Outcome {
    let world = unplaced(base, "nothing")?;
    finish(world.run(60)?)?;
    made(&world)?;
    let crew_dir = crew::crews(&world.work()).join(world.crew()?.id);
    let out = world.root.join("out");
    for folder in ["untitled", "untitled-2"] {
        let project = crew::deliver(&crew_dir, &out)?;
        require(project == out.join(folder).join("untitled.kicad_pro") && project.is_file() && project.with_extension("kicad_sch").is_file(), &format!("delivered {}", project.display()))?;
        let board = board_in(&out.join(folder)).and_then(|board| std::fs::read_to_string(board).ok()).unwrap_or_default();
        require(holds_all(&board), &format!("{folder} lacks an edit"))?;
    }
    let killed = killed_everywhere(base, &Story { name: "nothing-kill", make: unplaced, ended: made })?;
    Ok(format!("a new project from nothing, delivered twice; {killed}"))
}

fn part(name: &str, bot: &str) -> Value {
    json!({"name": name, "does": format!("Do {name}."), "bot": bot, "done": ["Done"]})
}

fn populated(world: &World) -> Result<(), String> {
    let board = super::BOARD.replace("TRACK", &super::NARROW.replace("0.05", "0.25"));
    std::fs::write(world.root.join("project/p.kicad_pcb"), board).map_err(|error| error.to_string())
}

fn repaired(base: &Path, name: &str, broken: bool, parts: Vec<Value>, rest: Vec<Value>) -> Result<World, String> {
    let steps: Vec<Value> = std::iter::once(json!({"crew": {"plan": {"goal": "A sound board", "gets": ["A board"], "parts": parts}}})).chain(rest).collect();
    let world = World::new(base, name, broken, &scripts(vec![("lead", Value::Array(steps))]))?;
    if !broken {
        populated(&world)?;
    }
    world.begin(team(1), Vec::new(), true)?;
    finish(world.run(60)?)?;
    Ok(world)
}

fn ending(world: &World, start: &str) -> Result<(Phase, u32, Vec<String>, String), String> {
    let crew = world.crew()?.crew;
    let lead = crew.lead().ok_or("no lead")?;
    let back = crew.messages().iter().filter(|message| message.from == Party::Kelvin && message.text.starts_with(start)).map(|message| message.text.clone()).collect();
    let said = lead.entries.iter().rev().find_map(|(_, entry)| match entry {
        crew::Entry::Ended { text, .. } => Some(text.clone()),
        _ => None,
    });
    Ok((lead.phase.clone(), lead.launch.as_ref().map_or(0, |launch| launch.attempt), back, said.unwrap_or_default()))
}

fn repair(base: &Path) -> Outcome {
    let turn = json!({"turn": "Done."});
    let mut wrong = Vec::new();
    for (case, full, expected) in [
        ("empty", true, "missing or empty"),
        ("missing", false, "no kicad_pcb"),
        ("approved-drc", false, "Short: drc"),
        ("approved-part", false, "parts not reached: light"),
        ("unknown", true, "unknown: check did not run"),
        ("deliverable", false, "No deliverable specified"),
        ("approved", false, ""),
    ] {
        let bot = if case == "approved-part" { "layout" } else { "projects" };
        let gets = if case == "deliverable" { vec![] } else { vec!["A board"] };
        let plan = json!({"goal": "A lamp", "gets": gets, "parts": [part("light", bot)]});
        let list = scripts(vec![("lead", json!([{"crew": {"plan": plan}}, {"turn": "Planned."}, {"end": "Ready."}]))]);
        let world = World::new(base, case, case == "approved-drc", &list)?;
        if !matches!(case, "empty" | "approved-drc") {
            populated(&world)?;
        }
        let checks = if case == "unknown" { vec!["unknown".to_owned()] } else { Vec::new() };
        let id = world.begin(team(1), checks, full)?;
        finish(world.run(60)?)?;
        if !full {
            if case == "missing" {
                let crew = world.crew()?.crew;
                let task = world.work().join("tasks").join(&crew.lead().ok_or("no lead")?.seat.run);
                std::fs::remove_file(board_in(&task.join("design")).ok_or("no board")?).map_err(|error| error.to_string())?;
            }
            crew::agree(&world.work(), &id)?;
            finish(world.run(60)?)?;
        }
        let (phase, _, _, said) = ending(&world, "")?;
        let wanted = if expected.is_empty() { Phase::Done } else { Phase::Short };
        if phase != wanted || !said.contains(expected) {
            wrong.push(format!("{case}: {phase:?} {said}"));
        }
    }
    require(wrong.is_empty(), &wrong.join(", "))?;
    let mend = json!({"do": "kelvin.patch(\"22222222-2222-2222-2222-222222222222\",{width:0.25})"});
    let mine = || vec![part("fix", "projects")];
    let world = repaired(base, "repair", true, mine(), vec![turn.clone(), turn.clone(), turn.clone(), mend, json!({"end": "Done."})])?;
    let (phase, launches, back, _) = ending(&world, "Kelvin's check failed")?;
    let twice: Vec<bool> = back.iter().map(|text| text.contains("failed twice")).collect();
    require(phase == Phase::Done && launches == 4 && twice == [false, true, true], &format!("mended: {phase:?} after {launches} launches, {twice:?}; {}", world.lines("errors.log").join(" / ")))?;
    let world = repaired(base, "repair-never", true, mine(), vec![turn.clone(); 12])?;
    let (phase, launches, back, said) = ending(&world, "Kelvin's check failed")?;
    require(phase == Phase::Short && launches == 9 && back.len() == 8 && said.contains("Short: drc"), &format!("never: {phase:?} after {launches} launches, {} returns", back.len()))?;
    let world = repaired(base, "repair-parts", false, vec![part("fix", "projects"), part("other", "layout")], vec![turn.clone(); 4])?;
    let (phase, launches, back, said) = ending(&world, "Parts of the plan")?;
    require(phase == Phase::Short && launches == 2 && back.len() == 1 && back[0].contains(": other.") && said.contains("parts not reached: other"), &format!("parts: {phase:?} after {launches} launches, {back:?}, {said}"))?;
    let world = World::new(base, "repair-question", true, &scripts(vec![("lead", json!([{"end": "It has two layers."}]))]))?;
    world.open(None, team(1), Vec::new(), true)?;
    finish(world.run(60)?)?;
    let (phase, launches, back, _) = ending(&world, "Kelvin's check failed")?;
    require(phase == Phase::Done && launches == 1 && back.is_empty(), &format!("a question: {phase:?} after {launches} launches, {back:?}"))?;
    Ok("6 incomplete plans stopped, approved board passed, mended after 3 failures, short after 8 returns, question without a project passed".to_owned())
}

fn blocked_edits(world: &World, reasons: &[&str]) -> Result<(), String> {
    let calls = world.lines("calls.log");
    let edits: Vec<_> = calls.iter().filter(|line| line.starts_with("lead do ")).collect();
    let blocked = edits.len() == reasons.len() && edits.iter().zip(reasons).all(|(line, reason)| line.contains(reason) && line.starts_with("lead do false "));
    require(blocked && !world.copy("lead").contains("EARLY"), &format!("early edits: {edits:?}"))
}

fn question(base: &Path) -> Outcome {
    let reply = "The front is the top copper; the back is the bottom copper.";
    let list = scripts(vec![("lead", json!([
        {"crew": {"say": [{"to": "person", "ask": true, "text": "Which side?", "choices": [{"label": "Front", "effect": "Use F.Cu"}, {"label": "Back", "effect": "Use B.Cu"}]}]}},
        {"turn": "Waiting."}, {"turn": reply}, {"end": "Answered."}
    ]))]);
    let world = World::new(base, "question", false, &list)?;
    let id = world.start(Vec::new(), Vec::new())?;
    let mut child = world.run(60)?;
    loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            return Err(format!("runner exited before the answer: {status}"));
        }
        let crew = world.crew()?.crew;
        let lead = crew.lead().ok_or("no lead")?;
        if lead.phase == Phase::Parked {
            let asked = crew.for_person().ok_or("lost the question at turn end")?;
            require(asked.choices.len() == 2 && lead.launch.as_ref().is_some_and(|launch| launch.attempt == 1), "missing choices or premature restart")?;
            crew::say(&world.work(), &id, "lead", "Explain it more simply.")?;
            break;
        }
        if lead.phase.ended() {
            finish(child)?;
            return Err(format!("the turn closed the question before an answer: {:?}", lead.phase));
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            return Err(format!("runner exited before the follow-up answer: {status}"));
        }
        let crew = world.crew()?.crew;
        let lead = crew.lead().ok_or("no lead")?;
        if lead.phase == Phase::Parked && lead.launch.as_ref().is_some_and(|launch| launch.attempt == 2) {
            let asked = crew.for_person().ok_or("the follow-up closed the question")?;
            let followup = crew.messages().iter().find(|message| message.from == Party::Person && message.text == "Explain it more simply.").ok_or("missing the follow-up")?;
            let visible = crew.messages().iter().any(|message| message.from == Party::Bot("lead".into()) && message.to == Party::Person && message.number > followup.number && message.text == reply);
            require(visible, "the follow-up reply vanished when the bot parked again")?;
            crew::answer(&world.work(), &id, asked.number, "Back")?;
            break;
        }
        if lead.phase.ended() {
            finish(child)?;
            return Err(format!("the follow-up closed the question: {:?}", lead.phase));
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    finish(child)?;
    let (phase, launches, _, said) = ending(&world, "")?;
    let prompts = world.lines("prompts-lead.log");
    require(phase == Phase::Done && launches == 3 && said == "Answered." && prompts.iter().any(|line| line.contains("Explain it more simply.")) && prompts.iter().any(|line| line.contains("Back")), "the follow-up or answer did not resume the question")?;
    Ok("choices survived turn end, a follow-up reply stayed visible through reparking, and one answer resumed the bot once".to_owned())
}

fn agree(base: &Path) -> Outcome {
    let plan = json!({"goal": "A lamp", "gets": ["A board"], "parts": [part("power", "layout"), part("light", "layout")]});
    let mut fact = plan.clone();
    fact["facts"] = json!(["size"]);
    let mut goal = fact.clone();
    goal["goal"] = json!("Two lamps");
    let refused = |name: &str, part: &str| json!({"refused": {"args": {"start": [{"name": name, "part": part}]}, "expect": "has not agreed"}});
    let list = scripts(vec![
        ("lead", json!([
            {"crew": {"plan": plan, "say": [{"to": "person", "ask": true, "text": "I can make the lamp in two parts. Approve?"}]}}, refused("p", "power"), {"edit": "EARLY"}, {"turn": "Waiting."},
            {"crew": {"plan": fact}}, {"crew": {"start": [{"name": "p", "part": "power"}]}}, {"wait": ["p"]},
            {"crew": {"plan": goal}}, refused("q", "light"), {"edit": "EARLY"}, {"end": "Asked again."}
        ])),
        ("p", json!([{"turn": "Drawn."}, {"edit": "POWER"}, {"end": "Drawn.~~~kelvin-checks\n[[1,true,\"Added the label\"]]\n~~~"}])),
    ]);
    let world = World::new(base, "agree", false, &list)?;
    let id = world.start(team(1), Vec::new())?;
    let mut child = world.run(60)?;
    let question = loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            return Err(format!("runner exited before approval: {status}"));
        }
        let crew = world.crew()?.crew;
        if crew.lead().is_some_and(|lead| lead.phase == Phase::Parked)
            && let Some(asked) = crew.for_person()
        {
            require(asked.choices.is_empty(), "the approval question gained choices")?;
            break asked.number;
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    crew::agree(&world.work(), &id)?;
    finish(child)?;
    let log = world.lines("refused.log");
    let crew = world.crew()?.crew;
    let built = crew.member("p").is_some_and(|member| member.phase == Phase::Done && member.launch.as_ref().is_some_and(|launch| launch.attempt == 2));
    let answered = crew.messages().iter().any(|message| message.answers == Some(question) && message.text == "Build it.");
    blocked_edits(&world, &["has not agreed", "has not agreed"])?;
    require(log.len() == 2 && log.iter().all(|line| line.starts_with("true")) && built && crew.member("q").is_none() && answered && !crew.full(), &format!("{log:?}; p built {built}; approval answered {answered}; {}", world.lines("errors.log").join(" / ")))?;
    Ok("refused until agreed, agree answered the empty approval ask without full access, again after a new goal; a new fact keeps the agreement".to_owned())
}

fn deep(base: &Path) -> Outcome {
    let mut tree: Vec<(String, Vec<String>)> = Vec::new();
    let top: Vec<String> = (1..=5).map(|at| format!("a{at}")).collect();
    tree.push(("lead".into(), top));
    for at in 1..=3 {
        tree.push((format!("a{at}"), vec![format!("b{at}1"), format!("b{at}2")]));
        for side in 1..=2 {
            tree.push((format!("b{at}{side}"), vec![format!("c{at}{side}")]));
            tree.push((format!("c{at}{side}"), vec![format!("d{at}{side}")]));
        }
    }
    let mut list: Vec<(String, Value)> = tree.iter().map(|(name, children)| (name.clone(), json!([starts(&children.iter().map(String::as_str).collect::<Vec<_>>()), {"sleep": 200}, {"end": format!("{name} done.")}]))).collect();
    let named: Vec<String> = tree.iter().flat_map(|(_, children)| children.clone()).collect();
    for name in &named {
        if !list.iter().any(|(known, _)| known == name) {
            list.push((name.clone(), json!([{"sleep": 300}, {"end": format!("{name} done.")}])));
        }
    }
    let world = World::new(base, "deep", false, &list)?;
    world.start(team(4), Vec::new())?;
    finish(world.run(60)?)?;
    all_done(&world)?;
    let listed = world.crew()?;
    let members = listed.crew.members().count();
    let depth = listed.crew.members().map(|member| member.depth).max().unwrap_or(0);
    let peak = world.lines("peak.log").iter().filter_map(|line| line.parse::<usize>().ok()).max().unwrap_or(0);
    require(members == 24 && depth == 4, &format!("{members} members, depth {depth}: {}", world.lines("errors.log").join(" / ")))?;
    require(peak <= crew::MOST_PROCESSES, &format!("{peak} processes at once"))?;
    Ok(format!("{members} members, depth {depth}, {peak} processes at most"))
}

fn circle(base: &Path) -> Outcome {
    let list = scripts(vec![
        ("lead", json!([starts(&["a", "b", "c"]), {"end": "All finished."}])),
        ("a", json!([{"wait": ["b"]}, {"end": "a done."}])),
        ("b", json!([{"sleep": 1000}, {"wait": ["c"]}, {"end": "b done."}])),
        ("c", json!([{"sleep": 2000}, {"wait": ["a"]}, {"end": "c done."}])),
    ]);
    let world = World::new(base, "circle", false, &list)?;
    world.start(team(1), Vec::new())?;
    let started = Instant::now();
    finish(world.run(60)?)?;
    all_done(&world)?;
    Ok(format!("a, b and c wait for each other; all done in {} s", started.elapsed().as_secs()))
}

fn flood(base: &Path) -> Outcome {
    let list = scripts(vec![
        ("lead", json!([starts(&["a"]), {"sleep": 15000}, {"end": "Read them."}])),
        ("a", json!([{"flood": 500}, {"end": "a done."}])),
    ]);
    let world = World::new(base, "flood", false, &list)?;
    world.start(team(1), Vec::new())?;
    finish(world.run(60)?)?;
    let sent = world.lines("flood.log");
    let refused = sent.iter().filter(|line| *line == "refused").count();
    let arrived = world.crew()?.crew.messages().iter().filter(|message| message.from == Party::Bot("a".into()) && message.to == Party::Bot("lead".into())).count();
    require(sent.len() == 500 && refused == 480 && arrived == 20, &format!("{} sent, {refused} refused, {arrived} kept", sent.len()))?;
    Ok(format!("500 messages: {arrived} kept, {refused} refused"))
}

fn short(base: &Path) -> Outcome {
    let list = scripts(vec![("lead", json!([{"end": "done"}]))]);
    let world = World::new(base, "short", true, &list)?;
    world.start(Vec::new(), vec!["drc".into()])?;
    finish(world.run(60)?)?;
    let listed = world.crew()?;
    let lead = listed.crew.lead().ok_or("no lead")?;
    let launches = lead.launch.as_ref().map_or(0, |launch| launch.attempt);
    let gap = lead.points.iter().find(|point| point.want == "drc").and_then(|point| point.found.clone()).ok_or("no finding")?;
    require(lead.phase == Phase::Short && launches == 2 && !gap.0, &format!("{:?} after {launches} launches, {gap:?}", lead.phase))?;
    Ok(format!("short after {launches} launches: {}", gap.1))
}

fn refused(base: &Path) -> Outcome {
    let outside = base.join("refused-outside");
    std::fs::create_dir_all(&outside).map_err(|error| error.to_string())?;
    std::fs::write(outside.join("o.kicad_pro"), "{}").map_err(|error| error.to_string())?;
    let cases = [
        json!({"args": {"see": "stranger"}, "expect": "No job is called"}),
        json!({"as": "lead", "attempt": 99, "args": {"see": "crew"}, "expect": "has ended"}),
        json!({"as": "nobody", "attempt": 1, "args": {"see": "crew"}, "expect": "has ended"}),
        json!({"as": "h", "attempt": 0, "args": {"see": "crew"}, "expect": "has ended"}),
        json!({"args": {"start": [{"name": "x", "bot": "parts", "job": "More."}]}, "expect": "more access"}),
        json!({"args": {"start": [{"name": "x", "bot": "layout", "job": "More.", "model": "other/opus/max"}]}, "expect": "may not give"}),
        json!({"args": {"start": [{"name": "x", "bot": "layout", "job": "More.", "project": outside.join("o.kicad_pro")}]}, "expect": "more access"}),
        json!({"tool": "do", "args": {"path": outside.join("o.kicad_pro"), "code": "return 1"}, "expect": "does not support path"}),
        json!({"args": {"stop": "lead"}, "expect": "not yours"}),
    ];
    let settled = json!({"sleep": 1500});
    let steps: Vec<Value> = std::iter::once(settled).chain(cases.iter().map(|case| json!({"refused": case}))).chain([json!({"end": "h done."})]).collect();
    let list = scripts(vec![("lead", json!([starts(&["h"]), {"sleep": 4000}, {"end": "Fine."}])), ("h", Value::Array(steps))]);
    let world = World::new(base, "refused", false, &list)?;
    world.start(team(1), Vec::new())?;
    finish(world.run(60)?)?;
    let log = world.lines("refused.log");
    let bad: Vec<&String> = log.iter().filter(|line| !line.starts_with("true")).collect();
    require(log.len() == cases.len() && bad.is_empty(), &format!("{} of {} asked; {bad:?}", log.len(), cases.len()))?;
    Ok(format!("{} asks refused, nothing written", log.len()))
}

fn planned(base: &Path) -> Outcome {
    let plan = json!({"goal": "A lamp", "gets": ["A board"], "facts": ["size"], "parts": [
        {"name": "power", "does": "Draw the power part.", "bot": "layout", "done": ["Drawn"], "needs": ["size"], "settles": ["rail"]},
        {"name": "light", "does": "Draw the light.", "bot": "layout", "done": ["Drawn"], "needs": ["rail"]}
    ]});
    let mut empty = plan.clone();
    empty["facts"] = json!([]);
    let mut unknown = plan.clone();
    unknown["facts"] = json!(["size", "stock"]);
    let mut round = plan.clone();
    round["parts"][0]["after"] = json!(["light"]);
    let refused = |args: Value, expect: &str| json!({"refused": {"args": args, "expect": expect}});
    let build = |name: &str, part: &str| json!({"start": [{"name": name, "part": part}]});
    let size = |text: &str| json!({"crew": {"note": [{"key": "size", "text": text, "source": "my choice", "instead": "40 mm, needs a larger case"}]}});
    let list = scripts(vec![
        ("lead", json!([
            refused(json!({"start": [{"name": "p", "bot": "layout", "job": "Draw."}]}), "Plan first"),
            refused(json!({"say": [{"to": "person", "ask": true, "text": "Which size?"}]}), "full access"),
            refused(json!({"plan": plan}), "size must be settled first"),
            {"crew": {"note": [{"key": "size", "text": "30 mm", "source": " "}], "plan": plan}},
            {"edit": "EARLY"},
            size("30 mm"),
            {"crew": {"plan": empty}},
            refused(build("p", "power"), "source"),
            {"crew": {"plan": unknown}},
            {"edit": "EARLY"},
            refused(json!({"plan": round}), "would wait for you"),
            {"crew": {"plan": plan}},
            {"edit": "EARLY"},
            refused(build("p", "power"), "reviewer"),
            {"crew": {"start": [{"name": "r", "bot": "reviewer", "job": "Find what would make this fail."}]}},
            {"wait": ["r"]},
            refused(json!({"start": [{"name": "p", "bot": "layout", "job": "Draw."}]}), "Give part"),
            refused(build("l", "light"), "rail must be settled first"),
            {"crew": build("p", "power")},
            {"sleep": 1500},
            size("35 mm"),
            {"wait": ["p"]},
            {"crew": build("l", "light")},
            {"wait": ["l"]},
            {"end": "Built."}
        ])),
        ("r", json!([{"end": "Nothing stands against it."}])),
        ("p", json!([{"sleep": 3500}, {"crew": {"note": [{"key": "rail", "text": "3.3 V", "source": "my choice"}]}}, {"edit": "POWER"}, {"end": "Drawn.~~~kelvin-checks\n[[1,true,\"Added the label\"]]\n~~~"}])),
        ("l", json!([{"edit": "LIGHT"}, {"end": "Drawn.~~~kelvin-checks\n[[1,true,\"Added the label\"]]\n~~~"}])),
    ]);
    let world = World::new(base, "planned", false, &list)?;
    populated(&world)?;
    let mut team = team(1);
    team.push(Teammate { bot: "reviewer".into(), name: String::new(), made_by: None, access: Job::Read, model: None, most: 1, project: None, helpers: Vec::new(), team: Vec::new() });
    world.begin(team, Vec::new(), true)?;
    finish(world.run(60)?)?;
    all_done(&world)?;
    let log = world.lines("refused.log");
    let bad: Vec<&String> = log.iter().filter(|line| !line.starts_with("true")).collect();
    blocked_edits(&world, &["source", "source", "reviewer"])?;
    require(log.len() == 8 && bad.is_empty(), &format!("{} refused; {bad:?}; {}", log.len(), world.lines("errors.log").join(" / ")))?;
    let crew = world.crew()?.crew;
    let told = crew.messages().iter().any(|message| message.from == Party::Kelvin && message.to == Party::Bot("p".into()) && message.text.contains("35 mm"));
    require(told, "the part that uses the size was not told that it changed")?;
    let prompt = std::fs::read_to_string(world.root.join("prompts-l.log")).map_err(|error| error.to_string())?;
    require(prompt.contains("A lamp") && prompt.contains("Draw the light.") && prompt.contains("3.3 V"), &format!("the helper was not given its part: {prompt}"))?;
    Ok(format!("{} steps before their time refused, both parts built from the plan", log.len()))
}

fn hang(base: &Path) -> Outcome {
    let world = World::new(base, "hang", false, &scripts(vec![("lead", json!([{"hang": true}]))]))?;
    world.start(Vec::new(), Vec::new())?;
    let started = Instant::now();
    finish(world.run(3)?)?;
    let found = phases(&world)?;
    require(found == [("lead".to_owned(), Phase::Failed(Cause::Hung))], &format!("{found:?}"))?;
    Ok(format!("hung after 3 s of silence, ended in {} s", started.elapsed().as_secs()))
}

fn stop(base: &Path) -> Outcome {
    let writer = |name: &str| (name.to_owned(), Value::Array((0..200).flat_map(|at| [json!({"edit": format!("{name}-{at}")}), json!({"sleep": 50})]).collect()));
    let mut list = scripts(vec![("lead", json!([starts(&["w1", "w2", "w3"]), {"end": "Waiting."}]))]);
    list.extend(["w1", "w2", "w3"].map(writer));
    let world = World::new(base, "stop", false, &list)?;
    world.start(team(1), Vec::new())?;
    let child = world.run(60)?;
    let limit = Instant::now() + Duration::from_secs(60);
    while !["w1", "w2", "w3"].iter().all(|name| world.copy(name).contains(&format!("{name}-1"))) {
        require(Instant::now() < limit, &format!("the writers did not start: {}", world.lines("errors.log").join(" / ")))?;
        std::thread::sleep(Duration::from_millis(50));
    }
    let listed = world.crew()?;
    crew::stop(&world.work(), &listed.id, "lead")?;
    let copies: Vec<String> = ["w1", "w2", "w3"].iter().map(|name| world.copy(name)).collect();
    std::thread::sleep(Duration::from_millis(1500));
    let after: Vec<String> = ["w1", "w2", "w3"].iter().map(|name| world.copy(name)).collect();
    let alive: usize = ["agent", "server"].iter().map(|role| pids(&world, role).len()).sum();
    finish(child)?;
    let found = phases(&world)?;
    require(found.iter().all(|(_, phase)| *phase == Phase::Stopped), &format!("{found:?}"))?;
    require(copies == after, "a copy was written after the stop")?;
    require(alive == 0, &format!("{alive} processes still run"))?;
    Ok("3 writers stopped: no write and no process after it".to_owned())
}

pub(crate) fn all(only: Option<&str>) -> Result<bool, String> {
    let base = std::env::temp_dir().join(format!("kelvin-crew-{}", std::process::id()));
    std::fs::create_dir_all(&base).map_err(|error| error.to_string())?;
    require(kelvin()?.is_file(), "build the kelvin program first: cargo build -p kelvin-cli --bin kelvin")?;
    let cases: [(&str, fn(&Path) -> Outcome); 15] = [("question", question), ("product", cases_product::product), ("one", one), ("kills", kills), ("deep", deep), ("circle", circle), ("flood", flood), ("short", short), ("refused", refused), ("hang", hang), ("stop", stop), ("planned", planned), ("nothing", nothing), ("repair", repair), ("agree", agree)];
    let started = Instant::now();
    let results: Vec<(usize, &str, Outcome, u64)> = std::thread::scope(|scope| {
        let base: &PathBuf = &base;
        let running: Vec<_> = cases.iter().enumerate().filter(|(_, case)| only.is_none_or(|only| only == case.0)).map(|(at, (name, case))| {
            scope.spawn(move || {
                let began = Instant::now();
                (at + 1, *name, case(base), began.elapsed().as_secs())
            })
        }).collect();
        running.into_iter().filter_map(|thread| thread.join().ok()).collect()
    });
    let ran = results.len();
    let mut passed = 0;
    for (at, name, result, seconds) in results {
        match result {
            Ok(found) => {
                passed += 1;
                println!("ok    ({at}) {name} [{seconds} s]: {found}");
            }
            Err(why) => println!("FAIL  ({at}) {name} [{seconds} s]: {why}"),
        }
    }
    println!("crew: {passed} of {ran} cases passed in {} s", started.elapsed().as_secs());
    if passed == ran && ran > 0 {
        std::fs::remove_dir_all(&base).map_err(|error| error.to_string())?;
        Ok(true)
    } else {
        println!("kept {}", base.display());
        Ok(false)
    }
}
