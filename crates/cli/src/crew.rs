use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use kelvin_ax::access::Job;
use kelvin_ax::bots::{Bot, Library, Model};
use kelvin_ax::crew::{self, Listed, Phase, Runner, Seat, Setup};
use kelvin_ax::talk::Talk;

pub(crate) const USAGE: &str = "usage: kelvin crew list
       kelvin crew show CREW
       kelvin crew run BOT \"JOB\" [--project PROJECT] [--full] [--talk new|some|expert]
       kelvin crew agree CREW
       kelvin crew deliver CREW --to FOLDER [--name NAME]   save a fresh copy and use it for future proposals
       kelvin crew full CREW on|off
       kelvin crew say CREW \"WORDS\" [--to NAME]
       kelvin crew stop CREW [NAME]
       kelvin crew resume CREW";

macro_rules! say_line {
    ($($words:tt)*) => {
        let _ = writeln!(std::io::stdout(), $($words)*);
    };
}

const LOOK: Duration = Duration::from_millis(500);

fn setup(folder: &Path) -> Result<Setup, String> {
    let kelvin = std::env::current_exe().map_err(|error| error.to_string())?;
    Setup::of_this_computer(&folder.join("agents.json"), kelvin, Arc::new(|| {}))
}

fn found(work: &Path, id: &str) -> Result<Listed, String> {
    crew::list(work).into_iter().find(|listed| listed.id == id).ok_or_else(|| format!("There is no crew {id}. kelvin crew list names them."))
}

fn state(phase: &Phase) -> String {
    format!("{phase:?}").to_lowercase()
}

fn show(listed: &Listed) {
    say_line!("{}  {}", listed.id, listed.title);
    for member in listed.crew.members() {
        let last = member.entries.iter().rev().find_map(|(_, entry)| match entry {
            crew::Entry::Ended { text, .. } => Some(text.as_str()),
            _ => None,
        });
        say_line!("  {} ({}) {}  {}", member.seat.name, member.seat.bot, state(&member.phase), last.unwrap_or(&member.doing));
    }
    if let Some(planned) = listed.crew.plan() {
        say_line!("plan{}: {}", if planned.agreed { " (agreed)" } else { "" }, planned.plan.goal);
        for part in &planned.plan.parts {
            let helper = listed.crew.members().filter(|member| member.seat.part.as_ref() == Some(&part.name)).last();
            say_line!("  {} {}  {}", part.name, helper.map_or_else(|| "not started".to_owned(), |member| state(&member.phase)), part.does);
        }
    }
    for note in listed.crew.decided() {
        say_line!("decided {}: {} (instead: {})", note.key, note.text, note.instead);
    }
    if let Some(question) = listed.crew.for_person() {
        say_line!("needs you: m{} {}", question.number, question.text);
    }
}

fn work_on(work: PathBuf, setup: Setup, id: &str) -> Result<(), String> {
    let runner = match Runner::start(work.clone(), setup) {
        Ok(runner) => runner,
        Err(held) => {
            eprintln!("{held}");
            return Ok(());
        }
    };
    runner.resume(id);
    let mut told = 0;
    loop {
        std::thread::sleep(LOOK);
        let listed = found(&work, id)?;
        let lines: Vec<&crew::Entry> = listed.crew.members().flat_map(|member| member.entries.iter().map(|(_, entry)| entry)).collect();
        if lines.len() != told {
            told = lines.len();
            show(&listed);
        }
        if crew::at_rest(&listed.crew) {
            return Ok(());
        }
    }
}

#[derive(Default)]
struct Wish<'a> {
    project: Option<&'a str>,
    full: bool,
    talk: Talk,
}

fn wish<'a>(mut words: &[&'a str]) -> Result<Wish<'a>, String> {
    let mut wish = Wish::default();
    loop {
        words = match words {
            [] => return Ok(wish),
            ["--full", rest @ ..] => {
                wish.full = true;
                rest
            }
            ["--project", project, rest @ ..] => {
                wish.project = Some(project);
                rest
            }
            ["--talk", talk, rest @ ..] => {
                wish.talk = match *talk {
                    "new" => Talk::New,
                    "some" => Talk::Some,
                    "expert" => Talk::Expert,
                    _ => return Err(USAGE.to_owned()),
                };
                rest
            }
            _ => return Err(USAGE.to_owned()),
        };
    }
}

fn start(folder: &Path, work: PathBuf, bot: &str, job: &str, wish: Wish) -> Result<(), String> {
    let mut setup = setup(folder)?;
    setup.talk = wish.talk;
    let mut bots: BTreeMap<String, Bot> = Bot::stock().map(|bot| (bot.id.clone(), bot)).collect();
    let saved = Library::new(setup.library.clone()).list().map_err(|error| format!("Cannot read your bots. {error}"))?;
    bots.extend(saved.into_iter().map(|bot| (bot.id.clone(), bot)));
    let chosen = bots.values().find(|known| known.id == bot || known.name.eq_ignore_ascii_case(bot)).ok_or_else(|| format!("There is no bot called {bot}."))?;
    let account = match &chosen.account {
        Some(account) => account.clone(),
        None => setup.agents.iter().find(|agent| agent.configured).or_else(|| setup.agents.first()).map(|agent| agent.key()).ok_or("No agent program is on this computer.")?,
    };
    let model = Model { account, model: chosen.model.clone(), effort: chosen.effort.clone() };
    let project = wish.project.map(PathBuf::from).or_else(|| chosen.project.clone()).map(std::path::absolute).transpose().map_err(|error| error.to_string())?;
    let projects = project.iter().cloned().chain(bots.values().filter_map(|bot| bot.project.clone())).collect();
    let mut seat = Seat::lead(chosen, &bots, chosen.effective_job().unwrap_or(Job::Read), model, project, projects);
    seat.full |= wish.full;
    let runner_free = !crew::running(&work);
    let id = crew::start(&work, seat, job)?;
    say_line!("{id}");
    if runner_free { work_on(work, setup, &id) } else { Ok(()) }
}

fn done(words: &[&str]) -> Result<(), String> {
    let folder = crew::agent_folder();
    let work = folder.join("work");
    match words {
        ["list"] => {
            for listed in crew::list(&work) {
                let lead = listed.crew.lead().map_or_else(String::new, |lead| state(&lead.phase));
                say_line!("{}  {}  {lead}  {}", listed.id, listed.bot, listed.title);
            }
            Ok(())
        }
        ["show", id] => found(&work, id).map(|listed| show(&listed)),
        ["run", bot, job, rest @ ..] => start(&folder, work, bot, job, wish(rest)?),
        ["deliver", id, "--to", folder] | ["deliver", id, "--to", folder, "--name", _] => {
            let listed = found(&work, id)?;
            let lead = listed.crew.lead().ok_or("This crew has no lead.")?;
            let to = std::path::absolute(folder).map_err(|error| error.to_string())?;
            let dir = crew::crews(&work).join(&listed.id);
            let intent = words.get(5).map_or(crew::SaveIntent::NEW_COPY, |name| crew::SaveIntent::named_copy(name));
            let (path, _) = crew::save_with_intent(&dir, lead.result, &to, intent)?;
            say_line!("Saved {}. Future proposals use this copy.", path.display());
            Ok(())
        }
        ["agree", id] => {
            crew::agree(&work, id)?;
            carry_on(&folder, work, id)
        }
        ["full", id, on @ ("on" | "off")] => {
            crew::full(&work, id, *on == "on")?;
            carry_on(&folder, work, id)
        }
        ["say", id, text] => say(&folder, work, id, None, text),
        ["say", id, text, "--to", name] => say(&folder, work, id, Some(name), text),
        ["stop", id] => crew::leave(&work, id),
        ["stop", id, name] => crew::stop(&work, id, name),
        ["resume", id] => {
            found(&work, id)?;
            work_on(work, setup(&folder)?, id)
        }
        _ => Err(USAGE.to_owned()),
    }
}

fn say(folder: &Path, work: PathBuf, id: &str, to: Option<&str>, text: &str) -> Result<(), String> {
    let listed = found(&work, id)?;
    let asked = listed.crew.for_person().filter(|question| to.is_none_or(|name| {
        matches!(&question.from, crew::Party::Bot(from) if from == name) || question.on_behalf.as_deref() == Some(name)
    }));
    match asked {
        Some(question) => crew::answer(&work, id, question.number, text)?,
        None => crew::say(&work, id, to.unwrap_or("lead"), text)?,
    }
    carry_on(folder, work, id)
}

fn carry_on(folder: &Path, work: PathBuf, id: &str) -> Result<(), String> {
    if crew::running(&work) { Ok(()) } else { work_on(work, setup(folder)?, id) }
}

pub fn run(words: &[String]) -> i32 {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match done(&words) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}
