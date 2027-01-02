use std::collections::BTreeSet;

use super::{Cause, Choice, Crew, Event, Launch, Message, Party, Phase, Seat};
use crate::access::Job;
use crate::bots::Model;

const RUNS: u64 = 10_000;
const STEPS: u64 = 80;
const NAMES: [&str; 4] = ["lead", "a", "b", "c"];

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides.max(1) as u64) as usize
    }

    fn pick<T: Clone>(&mut self, from: &[T]) -> Option<T> {
        from.get(self.roll(from.len())).cloned()
    }
}

fn seat(name: &str) -> Seat {
    let model = Model { account: "a".into(), model: "m".into(), effort: "low".into() };
    Seat { name: name.into(), bot: "bot".into(), run: String::new(), job: "work".into(), done: Vec::new(), checks: Vec::new(), access: Job::Design, model, project: None, tokens: 1000, seconds: 1000, helpers: Vec::new(), team: Vec::new(), give: Vec::new(), part: None, full: false, makes: false, projects: Vec::new() }
}

fn names(crew: &Crew, keep: impl Fn(&super::Member) -> bool) -> Vec<String> {
    crew.members().filter(|member| keep(member)).map(|member| member.seat.name.clone()).collect()
}

fn wakeable(crew: &Crew, name: &str) -> bool {
    crew.member(name).is_some_and(|member| member.phase == Phase::Ready || member.phase == Phase::Parked && crew.targets(name, &member.on).is_empty())
}

fn step(crew: &Crew, dice: &mut Dice) -> Vec<Event> {
    let working = names(crew, |member| member.phase == Phase::Working);
    let open: Vec<Message> = crew.open_questions().cloned().collect();
    let name = dice.pick(&working).unwrap_or_default();
    let choice = match dice.roll(40) {
        0..=7 => 0,
        8..=10 => 2,
        11..=18 => 3,
        19 => 4,
        20..=22 => 5,
        23..=31 => 6,
        32..=33 => 7,
        34 => 8,
        35 => 9,
        _ => 10,
    };
    let choice = if working.is_empty() && !matches!(choice, 4 | 9) { 0 } else { choice };
    let message = |from: Party, to: Party, ask: bool, answers: Option<u64>| {
        let number = crew.messages().len() as u64 + 1;
        Event::Said(Message { number, from, to, text: format!("t{number}"), ask, answers, about: Vec::new(), choices: Vec::new(), why: String::new(), images: Vec::new(), on_behalf: None, passed: None })
    };
    match choice {
        0 => dice.pick(&names(crew, |member| wakeable(crew, &member.seat.name))).into_iter()
            .map(|name| Event::Launched { name, launch: Launch { attempt: 1, pid: 1, born: 1, run: String::new(), retry: false } })
            .collect(),
        2 => dice.pick(&NAMES).into_iter().filter(|new| crew.member(new).is_none()).map(|new| Event::Started { by: name.clone(), seat: seat(new) }).collect(),
        3 => dice.pick(&NAMES).into_iter().map(|to| {
            let to = if dice.roll(5) == 0 { Party::Person } else { Party::Bot(to.to_owned()) };
            message(Party::Bot(name.clone()), to, dice.roll(3) > 0, None)
        }).collect(),
        4 => dice.pick(&NAMES).into_iter().map(|to| message(Party::Person, Party::Bot(to.to_owned()), false, None)).collect(),
        5 => dice.pick(&open).into_iter().map(|question| {
            let from = if dice.roll(4) == 0 { Party::Person } else { question.to.clone() };
            message(from, Party::Person, false, Some(question.number))
        }).collect(),
        6 => {
            let mut targets = names(crew, |member| member.parent.as_deref() == Some(name.as_str()) && !member.phase.ended());
            targets.extend(open.iter().filter(|question| question.from == Party::Bot(name.clone())).map(|question| format!("m{}", question.number)));
            let mut on: Vec<String> = targets.iter().filter(|_| dice.roll(3) > 0).cloned().collect();
            if on.is_empty() {
                on.extend(dice.pick(&targets));
            }
            match dice.roll(2) {
                0 => vec![Event::Parked { name, on }],
                _ => vec![Event::Waiting { name, on, any: false, until: 0 }],
            }
        }
        7 => vec![Event::Ended { name, phase: Phase::Done, text: "done".into(), points: Vec::new() }],
        8 => vec![Event::Ended { name, phase: Phase::Failed(Cause::Died), text: String::new(), points: Vec::new() }],
        9 => dice.pick(&names(crew, |member| !member.phase.ended())).into_iter()
            .map(|name| Event::Ended { name, phase: Phase::Stopped, text: String::new(), points: Vec::new() })
            .collect(),
        _ => dice.pick(&names(crew, |member| matches!(member.phase, Phase::Working | Phase::Waiting))).into_iter().flat_map(|name| {
            let member = crew.member(&name).expect("listed");
            let upto = crew.unread(&name, member.seen).last().map_or(member.seen, |message| message.number);
            [Event::Read { name: name.clone(), upto: member.seen }, Event::Shown { name, upto, results: crew.results(), over: false }]
        }).collect(),
    }
}

fn reaches_person(crew: &Crew, name: &str, been: &mut BTreeSet<String>) -> bool {
    let Some(member) = crew.member(name) else { return name == "person" };
    member.phase == Phase::Parked && been.insert(name.to_owned()) && crew.targets(name, &member.on).iter().any(|next| reaches_person(crew, next, been))
}

fn waits_for_itself(crew: &Crew, name: &str) -> bool {
    let parked = |next: &str| crew.member(next).filter(|member| member.phase == Phase::Parked).map(|member| crew.targets(next, &member.on));
    let mut left: Vec<String> = parked(name).into_iter().flatten().collect();
    let mut been = BTreeSet::new();
    while let Some(next) = left.pop() {
        if next == name {
            return true;
        }
        if been.insert(next.clone()) {
            left.extend(parked(&next).into_iter().flatten());
        }
    }
    false
}

fn holds(crew: &Crew) -> Result<(), String> {
    let mut answered = BTreeSet::new();
    for message in crew.messages() {
        if message.answers.is_some_and(|question| !answered.insert(question)) {
            return Err(format!("m{} is answered twice", message.number));
        }
    }
    for member in crew.members() {
        let name = member.seat.name.as_str();
        if waits_for_itself(crew, name) {
            return Err(format!("{name} waits for itself"));
        }
        if member.read > member.seen || member.seen > crew.messages().len() as u64 {
            return Err(format!("{name} read what it was not shown"));
        }
        if member.phase == Phase::Done && crew.unread(name, member.read).next().is_some() {
            return Err(format!("{name} is done with unread messages"));
        }
        if member.parent.as_deref().is_some_and(|parent| crew.member(parent).is_some_and(|parent| parent.phase == Phase::Stopped)) && !member.phase.ended() {
            return Err(format!("{name} goes on below a stopped job"));
        }
    }
    let at_rest = crew.members().all(|member| !matches!(member.phase, Phase::Working | Phase::Waiting) && !wakeable(crew, &member.seat.name));
    if at_rest {
        for member in crew.members().filter(|member| member.phase == Phase::Parked) {
            if !reaches_person(crew, &member.seat.name, &mut BTreeSet::new()) {
                return Err(format!("{} sleeps for ever", member.seat.name));
            }
        }
    }
    Ok(())
}

fn image_message(crew: &mut Crew) -> Event {
    use kelvin_engine::kiid::Kiid;
    use super::runner::launch::attachments;

    let root = std::env::temp_dir().join(format!("kelvin-crew-image-{}", Kiid::random()));
    let work = root.join("work");
    let folder = root.join("conversations/images");
    std::fs::create_dir_all(&folder).unwrap();
    let bytes = b"image payload";
    let id = kelvin_engine::project::backup::sha256_hex(bytes);
    let path = folder.join(format!("{id}.png"));
    std::fs::write(&path, bytes).unwrap();
    let mut message = Message {
        number: 1, from: Party::Person, to: Party::Bot("lead".into()), text: String::new(),
        ask: false, answers: None, about: Vec::new(), choices: Vec::new(), why: String::new(),
        images: vec![id], on_behalf: None, passed: None,
    };
    let encoded = serde_json::to_value(&message).unwrap();
    let mut old = encoded.clone();
    old.as_object_mut().unwrap().remove("images");
    let blank: Message = serde_json::from_value(old).unwrap();
    assert!(blank.images.is_empty());

    assert!(matches!(crew.apply(2, Event::Said(blank)), Err(super::Fault::Empty)));
    let saved: Message = serde_json::from_value(encoded).unwrap();
    assert!(saved.text.is_empty());
    assert_eq!(attachments(&work, std::iter::once(&saved)).unwrap(), vec![bytes.to_vec()]);
    let mut team = crew.clone();
    team.apply(1, Event::Said(saved.clone())).unwrap();
    let mut helper = seat("helper");
    helper.give = vec!["m1".into(), "m1".into()];
    team.apply(2, Event::Started { by: "lead".into(), seat: helper }).unwrap();
    let bot = super::prompt::About { name: "helper", instructions: "", memory: "", talk: Default::default(), design: "" };
    let (_, given) = super::prompt::launch(&team, team.member("helper").unwrap(), &bot);
    let shared = attachments(&work, given.into_iter()).unwrap();
    let ask = Message { number: 2, from: Party::Bot("helper".into()), text: "Which board?".into(), ask: true, images: Vec::new(), ..saved.clone() };
    team.apply(3, Event::Said(ask.clone())).unwrap();
    team.apply(4, Event::Said(Message { number: 3, from: ask.to.clone(), to: Party::Person, passed: Some(2), ..ask })).unwrap();
    team.apply(5, Event::Said(Message { number: 4, answers: Some(3), ..saved.clone() })).unwrap();
    let forwarded = attachments(&work, team.unread("helper", 0)).unwrap();
    assert_eq!((shared, forwarded), (vec![bytes.to_vec()], vec![bytes.to_vec()]));
    message.from = Party::Bot("helper".into());
    assert!(attachments(&work, std::iter::once(&message)).unwrap().is_empty());
    std::fs::write(&path, b"replaced").unwrap();
    assert!(attachments(&work, std::iter::once(&saved)).is_err());
    kelvin_engine::fs_retry::remove_dir_all(&root).unwrap();
    Event::Said(saved)
}

#[test]
fn any_order_of_crew_events_keeps_the_rules_of_the_model_and_replays_to_the_same_crew() {
    let approval = |text: &str, before_plan: bool, choices: Vec<Choice>| {
        let mut crew = Crew::default();
        let message = |number, from, to, text: &str, ask, answers, choices| Event::Said(Message { number, from, to, text: text.into(), ask, answers, about: Vec::new(), choices, why: String::new(), images: Vec::new(), on_behalf: None, passed: None });
        crew.apply(0, Event::Opened { seat: seat("lead") }).unwrap();
        crew.apply(1, message(1, Party::Person, Party::Bot("lead".into()), "Make it.", false, None, Vec::new())).unwrap();
        let part = super::Part { name: "build".into(), does: "build it".into(), bot: "bot".into(), ..Default::default() };
        let plan = Event::Planned(super::Plan { goal: "build".into(), parts: vec![part], ..Default::default() });
        if before_plan {
            crew.apply(2, message(2, Party::Bot("lead".into()), Party::Person, text, true, None, choices)).unwrap();
            crew.apply(3, plan).unwrap();
        } else {
            crew.apply(2, plan).unwrap();
            crew.apply(3, message(2, Party::Bot("lead".into()), Party::Person, text, true, None, choices)).unwrap();
        }
        crew
    };
    assert!(approval("I can make it in two parts. Approve?", false, Vec::new()).plan_approval_question().is_some());
    assert!(approval("Which fab should make it?", false, Vec::new()).plan_approval_question().is_none());
    assert!(approval("I can make it in two parts. Approve?", true, Vec::new()).plan_approval_question().is_none());
    assert!(approval("I can make it in two parts. Approve?", false, vec![Choice { label: "Build it".into(), effect: String::new(), advised: true }]).plan_approval_question().is_none());
    for text in ["Before we proceed, which voltage should I use?", "Do you disagree with the pinout?", "Do you approve the purchase?", "Shall I build the unsafe variant?"] {
        assert!(approval(text, false, Vec::new()).plan_approval_question().is_none(), "{text}");
    }
    let mut agreed = approval("I can make it in two parts. Approve?", false, Vec::new());
    agreed.apply(4, Event::Agreed).unwrap();
    assert!(agreed.plan_approval_question().is_none());
    agreed.apply(5, Event::Launched { name: "lead".into(), launch: Launch { attempt: 1, pid: 1, born: 1, run: String::new(), retry: false } }).unwrap();
    let reply = Message { number: 3, text: "Build it.".into(), answers: Some(2), ..agreed.message(1).unwrap().clone() };
    agreed.apply(6, Event::Said(reply)).unwrap();
    assert!(agreed.answered(2));
    agreed.apply(7, Event::Revise { number: 3, text: None }).unwrap();
    assert_eq!(agreed.plan_approval_question().map(|q| q.number), Some(2));
    for run in 0..RUNS {
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15 ^ (run + 1).wrapping_mul(0x2545_f491_4f6c_dd1d));
        let mut crew = Crew::default();
        let mut log = vec![Event::Opened { seat: seat("lead") }];
        crew.apply(0, log[0].clone()).expect("opens");
        if run == 0 {
            let event = image_message(&mut crew);
            crew.apply(0, event.clone()).expect("an image without text is a message");
            log.push(event);
            let launch = Event::Launched { name: "lead".into(), launch: Launch { attempt: 1, pid: 1, born: 1, run: String::new(), retry: false } };
            let Event::Said(original) = &log[1] else { unreachable!() };
            let mut queued = crew.clone();
            queued.apply(0, launch.clone()).unwrap();
            let part = super::Part { name: "layout".into(), does: "place C2".into(), bot: "bot".into(), ..Default::default() };
            queued.apply(0, Event::Planned(super::Plan { goal: "place".into(), parts: vec![part], ..Default::default() })).unwrap();
            queued.apply(0, Event::Agreed).unwrap();
            queued.apply(0, Event::Said(Message { number: 2, text: "Build it.".into(), images: Vec::new(), ..original.clone() })).unwrap();
            let mut delivered = queued.clone();
            delivered.apply(1, Event::Shown { name: "lead".into(), upto: 2, results: 0, over: false }).unwrap();
            assert!(matches!(delivered.apply(2, Event::Revise { number: 2, text: None }), Err(super::Fault::NoLongerQueued)));
            assert!(delivered.plan().unwrap().can_deliver());
            queued.apply(1, Event::Revise { number: 2, text: None }).unwrap();
            assert!(!queued.plan().unwrap().can_deliver());
            assert_eq!(queued.unread("lead", 1).count(), 0);
            let events = [
                launch,
                Event::Said(Message { number: 2, text: "stale".into(), ..original.clone() }),
                Event::Said(Message { number: 3, text: "typo".into(), ..original.clone() }),
                Event::Revise { number: 2, text: None },
                Event::Revise { number: 3, text: Some("corrected".into()) },
            ];
            for event in events {
                crew.apply(0, event.clone()).unwrap();
                log.push(event);
            }
            let new = crew.unread("lead", 1).collect::<Vec<_>>();
            assert_eq!(new.iter().map(|m| (m.number, m.text.as_str())).collect::<Vec<_>>(), [(3, "corrected")]);
            assert_eq!(new[0].images.len(), 1);
            let shown = Event::Shown { name: "lead".into(), upto: 3, results: 0, over: false };
            crew.apply(0, shown.clone()).unwrap();
            log.push(shown);
            assert!(matches!(crew.apply(0, Event::Revise { number: 3, text: None }), Err(super::Fault::NoLongerQueued)));
        }
        for at in 0..STEPS {
            for event in step(&crew, &mut dice) {
                let before = crew.clone();
                match crew.apply(at, event.clone()) {
                    Ok(()) => log.push(event.clone()),
                    Err(_) => assert!(crew == before, "run {run}: a refused event changed the crew: {event:?}"),
                }
                if let Err(broken) = holds(&crew) {
                    panic!("run {run}: {broken}\n{log:#?}");
                }
            }
        }
        let mut again = Crew::default();
        for (at, event) in log.iter().enumerate() {
            again.apply(at as u64, event.clone()).expect("a kept event applies again");
        }
        assert_eq!(names(&again, |_| true), names(&crew, |_| true));
        assert_eq!(again.messages(), crew.messages());
        assert!(again.members().zip(crew.members()).all(|(one, two)| one.phase == two.phase && one.on == two.on && one.read == two.read));
    }
}
