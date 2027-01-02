use std::path::PathBuf;

use kelvin_ax::access::Job;
use kelvin_ax::bots::{Bot, Face, Mate, Model, Schedule, Standing as Lessons, Version};
use kelvin_ax::crew::{Choice, Cause, Crew, Event, Launch, Message, Note, Part, Party, Phase, Plan, Point, Pointer, Risk, Seat, Teammate};

use super::super::State;
use kelvin_ax::programs::agents::Like;
use super::thread::finished::{Finished, Made};
use super::thread::order::Stage;
use super::{Account, Chat, Here, Offered, Side, Standing};

type Row = (&'static str, fn(&mut State));

pub(in crate::shell) const TABLE: &[Row] = &[
    ("desk-first", first), ("desk-none", none), ("desk-list", list), ("desk-crew", crew), ("desk-crew-chat", crew_chat), ("desk-member", member), ("desk-question", question), ("desk-question-plain", question_plain), ("desk-question-new", question_new), ("desk-stopped", stopped), ("desk-held", held), ("desk-limit", limit), ("desk-done", done), ("desk-put", put), ("desk-put-clash", put_clash), ("desk-one", one), ("desk-page", page), ("desk-new-bot", new_bot), ("desk-accounts", accounts), ("desk-history", history), ("desk-design", design), ("desk-large", large), ("desk-page-stock", stock_page), ("desk-faces", faces), ("desk-models", models), ("desk-none-accounts", none_accounts), ("desk-accounts-missing", missing_account), ("desk-installing", installing), ("desk-install-failed", install_failed), ("desk-made", made), ("desk-page-made", page_made), ("desk-taught", taught), ("desk-page-versions", page_versions), ("desk-research", research), ("desk-plan", plan), ("desk-plan-working", plan_working), ("desk-live", live), ("desk-plan-changed", plan_changed), ("desk-plan-done", plan_done), ("desk-finished-short", finished_short), ("desk-order", order), ("desk-order-clean", order_clean), ("desk-order-ask", order_ask), ("desk-order-files", order_files), ("desk-order-new", order_new), ("desk-shown", shown), ("desk-offer", offer), ("desk-full", full), ("desk-full-working", full_working), ("desk-page-full", page_full), ("desk-case", case_reply), ("desk-assembly", assembly_reply),
];

pub(in crate::shell) const fn joined<const N: usize>(own: &[Row]) -> [Row; N] {
    let mut all: [Row; N] = [own[0]; N];
    let mut at = 0;
    while at < N {
        all[at] = if at < own.len() { own[at] } else if at < own.len()+TABLE.len() { TABLE[at - own.len()] } else { crate::shell::assembly::SCENES[at-own.len()-TABLE.len()] };
        at += 1;
    }
    all
}

fn model(account: &str, model: &str, effort: &str) -> Model {
    Model { account: account.into(), model: model.into(), effort: effort.into() }
}

fn opus() -> Model { model("claude", "opus", "high") }
fn astra() -> Model { model("codex", "gpt-6.3-astra", "high") }

fn account(key: &str, name: &str, like: Option<Like>, models: &[(&str, &str)], standing: Standing) -> Account {
    let efforts = || ["low", "medium", "high"].map(String::from).to_vec();
    Account { key: key.into(), name: name.into(), like, standing, allowed: true, models: models.iter().map(|(id, name)| Offered { id: (*id).into(), name: (*name).into(), efforts: efforts() }).collect() }
}

fn accounts_here() -> Vec<Account> {
    vec![
        account("claude", "Claude", Some(Like::Claude), &[("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku")], Standing::Ready),
        account("codex", "Codex", Some(Like::Codex), &[("gpt-6.3-astra", "GPT-6.3 Astra"), ("gpt-6.2-sol", "GPT-6.2 Sol")], Standing::Ready),
        account("codex-work", "Codex · Work", Some(Like::Codex), &[("gpt-6.3-astra", "GPT-6.3 Astra")], Standing::Limit),
        account("opencode", "OpenCode", Some(Like::OpenCode), &[("ollama/qwen3-coder", "qwen3-coder")], Standing::Ready),
        account("gemini", "Gemini", None, &[("gemini-4-neon", "Gemini 4 Neon")], Standing::SignedOut),
    ]
}

fn mate(bot: &str, model: Option<Model>, most: u8) -> Mate {
    Mate { bot: bot.into(), model, most }
}

fn own(number: u8, name: &str, instructions: &str, job: Job) -> Bot {
    Bot {
        id: format!("custom-00000000-0000-4000-8000-{number:012}"), name: name.into(), instructions: instructions.into(), requested: job, grant: Some(job),
        account: Some("claude".into()), model: "opus".into(), effort: "high".into(), schedule: Schedule::Manual, project: None,
        team: Vec::new(), helpers: Vec::new(), face: None, crew_trigger: String::new(), full: false, makes: false, made_by: None,
    }
}

const LEAD: &str = "custom-00000000-0000-4000-8000-000000000001";
const PROGRAMMER: &str = "custom-00000000-0000-4000-8000-000000000002";
const SHORTAGES: &str = "custom-00000000-0000-4000-8000-000000000003";
const LAMP: &str = "custom-00000000-0000-4000-8000-000000000004";

fn desk(s: &mut State) {
    let here = s.engine.as_ref().map(|engine| engine.design().dir.join("pic_programmer.kicad_pro"));
    let lamp = here.as_ref().and_then(|path| Some(path.parent()?.parent()?.join("desk-lamp/desk-lamp.kicad_pro")));
    let desk = &mut s.bots;
    desk.shown = true;
    desk.bots = Bot::stock().map(|bot| (bot.id.clone(), bot)).collect();
    let mut programmer = own(2, "PIC programmer", "Look after this board. Split larger changes between the specialists and check their work together before you show it.", Job::Design);
    programmer.project.clone_from(&here);
    programmer.team = vec![mate("schematic", None, 1), mate("layout", None, 1), mate("parts", Some(astra()), 3), mate("reviewer", Some(astra()), 1)];
    programmer.helpers = vec![astra()];
    let mut lamp_bot = own(4, "Desk lamp", "Look after the lamp board and its case.", Job::Design);
    lamp_bot.project = lamp;
    lamp_bot.team = vec![mate("layout", None, 1), mate("case", None, 1), mate("firmware", None, 1)];
    let mut lead = own(1, "Workbench", "Keep my boards moving. Give each project's work to its own bot and tell me only what needs a decision.", Job::Design);
    lead.team = vec![mate(PROGRAMMER, None, 1), mate(LAMP, None, 1)];
    lead.face = Some(Face { outline: 3, mark: 2, color: 5 });
    let mut shortages = own(3, "Shortages", "Check stock for 25 boards. Suggest a replacement with the same footprint for every part that runs short.", Job::Read);
    shortages.schedule = Schedule::Weekly;
    shortages.project.clone_from(&here);
    shortages.face = Some(Face { outline: 1, mark: 5, color: 2 });
    for bot in [lead, programmer, lamp_bot, shortages] {
        desk.bots.insert(bot.id.clone(), bot);
    }
    desk.order = [LEAD, PROGRAMMER, SHORTAGES, LAMP, "projects", "schematic", "parts", "layout", "reviewer", "case", "firmware"].map(String::from).to_vec();
    desk.accounts = accounts_here();
    desk.model = opus();
    desk.helpers = vec![astra()];
}

struct Tale {
    crew: Crew,
    at: u64,
}

impl Tale {
    fn new(bot: &str, name: &str, job: Job) -> Self {
        let mut tale = Tale { crew: Crew::default(), at: 1_798_272_000 };
        tale.add(Event::Opened { seat: seat(name, bot, "", &[], job, opus()) });
        tale
    }

    fn add(&mut self, event: Event) {
        self.at += 17;
        self.crew.apply(self.at, event).expect("the scene's crew is valid");
    }

    fn start(&mut self, by: &str, seat: Seat) {
        let name = seat.name.clone();
        self.add(Event::Started { by: by.into(), seat });
        self.launch(&name);
    }

    fn launch(&mut self, name: &str) {
        self.add(Event::Launched { name: name.into(), launch: Launch { attempt: 1, pid: 1, born: 1, run: String::new(), retry: false } });
    }

    fn does(&mut self, name: &str, words: &str) {
        self.add(Event::Doing { name: name.into(), words: words.into() });
    }

    fn says(&mut self, from: Party, to: Party, text: &str, ask: bool, answers: Option<u64>, about: &[&str], choices: &[&str]) -> u64 {
        let number = self.crew.messages().len() as u64 + 1;
        let about = about.iter().map(|label| Pointer::Item { document: "board".into(), id: String::new(), label: (*label).into() }).collect();
        self.add(Event::Said(Message { number, from, to, text: text.into(), ask, answers, about, choices: choices.iter().map(|&words| Choice { label: words.into(), effect: String::new(), advised: false }).collect(), why: String::new(), images: Vec::new(), on_behalf: None, passed: None }));
        number
    }

    fn ends(&mut self, name: &str, phase: Phase, text: &str, points: Vec<Point>) {
        self.add(Event::Ended { name: name.into(), phase, text: text.into(), points });
    }
}

fn seat(name: &str, bot: &str, job: &str, done: &[&str], access: Job, model: Model) -> Seat {
    Seat { name: name.into(), bot: bot.into(), run: String::new(), job: job.into(), done: done.iter().map(|&want| want.into()).collect(), checks: Vec::new(), access, model, project: None, tokens: 200_000, seconds: 1800, helpers: vec![astra(), opus()], team: Vec::new(), give: Vec::new(), part: None, full: false, makes: false, projects: Vec::new() }
}

fn bot(name: &str) -> Party {
    Party::Bot(name.into())
}

const ASKED: &str = "Swap the 13 V boost circuit for one that runs from USB, and keep the board the same size.";

fn working() -> Tale {
    let mut tale = Tale::new(PROGRAMMER, "lead", Job::Design);
    tale.says(Party::Person, bot("lead"), ASKED, false, None, &[], &[]);
    tale.launch("lead");
    tale.does("lead", "Read the board and the supply sheet");
    tale.does("lead", "Traced VPP from the boost circuit to the sockets");
    tale.says(bot("lead"), Party::Person, "The programmer needs 13 V only while it writes a chip, so a small boost from 5 V is enough. Schematic draws it, three helpers look for the converter, and Layout keeps the outline.", false, None, &[], &[]);
    tale.start("lead", seat("schematic", "schematic", "Replace the 13 V supply with a boost from USB 5 V", &["VPP reaches 12.5 to 13.5 V", "No electrical rule errors"], Job::Schematic, opus()));
    for (name, job) in [("parts-1", "Find a boost converter for 13 V from 5 V, in a package I can solder by hand"), ("parts-2", "Find an inductor and a diode for a 13 V boost at 50 mA"), ("parts-3", "Find a USB-C socket for power only")] {
        tale.start("lead", seat(name, "parts", job, &["In stock, 500 or more", "Datasheet on file"], Job::Read, astra()));
    }
    tale.start("lead", seat("layout", "layout", "Place and route the new supply inside the present outline", &["All nets routed", "The outline stays 95 × 80 mm"], Job::Layout, opus()));
    tale.does("schematic", "Drew the boost stage around U7");
    tale.does("parts-2", "Compared nine inductors");
    tale.ends("parts-3", Phase::Done, "TYPE-C-31-M-17 has 41,200 in stock at $0.11 and takes power only.", vec![Point { want: "In stock, 500 or more".into(), claim: Some((true, "41,200 at LCSC".into())), found: Some((true, "41,200".into())) }]);
    tale.add(Event::Noted(Note { key: "vpp".into(), text: "13 V at 50 mA, only while a chip is written".into(), source: "PIC16F84A datasheet, page 63".into(), means: String::new(), instead: String::new(), by: bot("lead") }));
    tale.add(Event::Noted(Note { key: "usb".into(), text: "USB-C socket TYPE-C-31-M-17, power only".into(), source: "LCSC C283540".into(), means: String::new(), instead: String::new(), by: bot("parts-3") }));
    tale.does("parts-1", "Reading the MT3608 datasheet");
    tale.does("layout", "Cleared the old supply from the left edge");
    tale.add(Event::Parked { name: "lead".into(), on: ["schematic", "parts-1", "parts-2", "layout"].map(String::from).to_vec() });
    tale
}

fn asking() -> Tale {
    let mut tale = working();
    let number = tale.says(bot("layout"), bot("schematic"), "Can the enable pin of U7 come from the other side of J1? Its present net crosses the socket rows.", true, None, &["U7", "J1"], &[]);
    tale.add(Event::Parked { name: "layout".into(), on: vec![format!("m{number}")] });
    tale
}

fn place(s: &mut State, tale: Tale, title: &str, member: &str) {
    let desk = &mut s.bots;
    let (id, bot) = ("now".to_owned(), tale.crew.lead().expect("a lead").seat.bot.clone());
    let project = desk.bots.get(&bot).and_then(|bot| bot.project.clone());
    desk.chats.push(Chat { id: id.clone(), bot, name: String::new(), project, title: title.into(), crew: tale.crew, draft: String::new(), draft_images: Vec::new(), unread: false, held: false });
    desk.here = Here::Chat { chat: id, member: member.into() };
}

fn other(s: &mut State, id: &str, bot_id: &str, asked: &str, finish: impl FnOnce(&mut Tale)) {
    let mut tale = Tale::new(bot_id, "lead", Job::Design);
    tale.says(Party::Person, bot("lead"), asked, false, None, &[], &[]);
    tale.launch("lead");
    finish(&mut tale);
    let project: Option<PathBuf> = s.bots.bots.get(bot_id).and_then(|bot| bot.project.clone());
    s.bots.chats.push(Chat { id: id.into(), bot: bot_id.into(), name: String::new(), project, title: asked.into(), crew: tale.crew, draft: String::new(), draft_images: Vec::new(), unread: false, held: false });
}

fn others(s: &mut State) {
    other(s, "a", LAMP, "Fit the touch strip along the front edge", |tale| {
        tale.does("lead", "Moving the touch strip to the front edge");
    });
    other(s, "b", SHORTAGES, "Weekly check, 21 December", |tale| {
        tale.ends("lead", Phase::Done, "Two parts run short for 25 boards: the 74HC125 and the 220 µF capacitor. Both have a replacement with the same footprint.", Vec::new());
    });
    other(s, "c", "case", "Is there room for a USB plug beside the lid screw?", |tale| {
        tale.says(bot("lead"), Party::Person, "How thick is the sleeve of your plug?", true, None, &[], &["Up to 11 mm", "Up to 13 mm"]);
        tale.add(Event::Parked { name: "lead".into(), on: vec!["m2".into()] });
    });
    other(s, "d", LEAD, "What is left before I can order both boards?", |tale| {
        tale.ends("lead", Phase::Done, "The lamp is ready. The programmer waits for its new 13 V supply.", Vec::new());
    });
    if let Some(chat) = s.bots.chats.iter_mut().find(|chat| chat.id == "b") { chat.unread = true; }
}

fn first(s: &mut State) {
    desk(s);
    let desk = &mut s.bots;
    desk.bots.retain(|id, _| !id.starts_with("custom-"));
    desk.order.retain(|id| !id.starts_with("custom-"));
}

fn none(s: &mut State) {
    first(s);
    s.bots.accounts.clear();
    s.bots.edit = rune::TextEdit::new("A rechargeable rear light for my bike");
}

fn list(s: &mut State) {
    desk(s);
    others(s);
    s.bots.here = Here::New { bot: PROGRAMMER.into(), project: s.bots.bots[PROGRAMMER].project.clone() };
}

fn crew_chat(s: &mut State) {
    desk(s);
    others(s);
    place(s, asking(), ASKED, "lead");
}

fn crew(s: &mut State) {
    crew_chat(s);
    s.bots.side = Some(Side::Crew);
}

fn member(s: &mut State) {
    crew(s);
    s.bots.here = Here::Chat { chat: "now".into(), member: "layout".into() };
}

fn asked(s: &mut State, message: Message, shortest: bool) {
    desk(s);
    others(s);
    let mut tale = working();
    let number = tale.crew.messages().len() as u64 + 1;
    tale.add(Event::Said(Message { number, from: bot("layout"), to: bot("lead"), ..message.clone() }));
    tale.add(Event::Parked { name: "layout".into(), on: vec![format!("m{number}")] });
    let passed = Message { number: number + 1, from: bot("lead"), to: Party::Person, images: Vec::new(), on_behalf: Some("layout".into()), passed: Some(number), ..message };
    tale.add(Event::Said(passed));
    if !shortest {
        tale.add(Event::Noted(Note { key: "return".into(), text: "GND pour under L3, two vias at C2".into(), source: "Layout".into(), means: "The new supply stays quiet enough for the chip.".into(), instead: String::new(), by: bot("lead") }));
    }
    place(s, tale, ASKED, "lead");
    s.bots.side = Some(Side::Crew);
}

fn corner(why: &str, choices: [(&str, &str, bool); 2], about: &[&str]) -> Message {
    Message {
        number: 0, from: bot("lead"), to: Party::Person, text: "The boost inductor and the mounting hole H2 want the same corner. Which one moves?".into(), ask: true, answers: None,
        about: about.iter().map(|label| Pointer::Item { document: "board".into(), id: String::new(), label: (*label).into() }).collect(),
        choices: choices.map(|(label, effect, advised)| Choice { label: label.into(), effect: effect.into(), advised }).to_vec(), why: why.into(), images: Vec::new(), on_behalf: None, passed: None,
    }
}

fn question(s: &mut State) {
    let message = corner("Both need 4.2 mm of the same edge, and the case is drawn around the holes.", [
        ("Move the inductor", "The case stays as it is. The supply trace gets 3 mm longer.", true),
        ("Move the hole", "The shortest supply trace. The case needs a new screw post.", false),
    ], &["L3", "H2"]);
    asked(s, message, false);
}

fn question_plain(s: &mut State) {
    let mut message = corner("", [("Move the inductor", "", false), ("Move the hole", "", false)], &["L3", "H2"]);
    message.choices.clear();
    asked(s, message, true);
}

fn question_new(s: &mut State) {
    asked(s, crate::first_run::talk::question(kelvin_ax::talk::Talk::New), true);
}

fn stopped(s: &mut State) {
    desk(s);
    others(s);
    let mut tale = working();
    tale.start("layout", seat("layout-check", "reviewer", "Check the return path under L3", &[], Job::Read, astra()));
    tale.ends("layout", Phase::Stopped, "", Vec::new());
    tale.ends("layout-check", Phase::Stopped, "", Vec::new());
    place(s, tale, ASKED, "lead");
    s.bots.side = Some(Side::Crew);
}

fn held(s: &mut State) {
    crew_chat(s);
    if let Some(chat) = s.bots.chats.last_mut() { chat.held = true; }
    s.bots.side = Some(Side::Crew);
}

fn limit(s: &mut State) {
    desk(s);
    others(s);
    let mut tale = working();
    tale.ends("parts-1", Phase::Failed(Cause::Limit), "Codex reached its usage limit. It resets at 18:00.", Vec::new());
    tale.ends("lead", Phase::Failed(Cause::Limit), "Claude reached its usage limit. It resets at 18:00.", Vec::new());
    place(s, tale, ASKED, "lead");
    s.bots.side = Some(Side::Crew);
}

fn done(s: &mut State) {
    desk(s);
    others(s);
    let mut tale = working();
    for (name, result) in [("parts-1", "MT3608, 60,300 in stock at $0.07."), ("parts-2", "A 22 µH shielded inductor and an SS34 diode."), ("schematic", "VPP is 13.1 V at 50 mA in the simulation."), ("layout", "The supply fits in the old corner.")] {
        tale.ends(name, Phase::Done, result, Vec::new());
    }
    tale.launch("lead");
    tale.does("lead", "Merged the circuit and the layout");
    tale.ends("lead", Phase::Short, "The new supply runs from USB and fits the old outline. It gives **13.1 V at 50 mA** in the simulation. I could not confirm how hot `L3` gets, because its maker gives no thermal figure.", vec![
        Point { want: "Swap the 13 V boost circuit for one that runs from USB".into(), claim: Some((true, "13.1 V at 50 mA from 5 V".into())), found: Some((true, "Simulation: 13.1 V".into())) },
        Point { want: "Keep the board the same size".into(), claim: Some((true, "The outline did not change".into())), found: Some((true, "95.0 × 80.0 mm".into())) },
        Point { want: "No new rule violations".into(), claim: Some((true, "None".into())), found: Some((false, "One: L3 stands 0.12 mm from H2, 0.20 mm needed".into())) },
    ]);
    place(s, tale, ASKED, "lead");
    s.bots.side = Some(Side::Crew);
}

fn putting(s: &mut State, clashes: bool) {
    desk(s);
    others(s);
    let mut tale = Tale::new(PROGRAMMER, "lead", Job::Design);
    tale.says(Party::Person, bot("lead"), ASKED, false, None, &[], &[]);
    tale.add(Event::Launched { name: "lead".into(), launch: Launch { attempt: 1, pid: 1, born: 1, run: "now".into(), retry: false } });
    tale.does("lead", "Adjusted the placement of the power supply parts");
    tale.ends("lead", Phase::Done, "The new supply runs from USB and fits the old outline. It gives **13.1 V at 50 mA** in the simulation.", Vec::new());
    place(s, tale, ASKED, "lead");
    let Some(engine) = &s.engine else { return };
    let Some((path, board)) = &engine.design().board else { return };
    let shifted = |dx| {
        let mut copy = board.as_ref().clone();
        for part in copy.footprints.iter_mut().take(20) {
            let mut pos = part.pos;
            pos.x += dx;
            part.set_position(pos);
        }
        [(PathBuf::from(path.file_name().unwrap_or_default()), kelvin_engine::pcb::write_board(&copy))].into()
    };
    let changes = kelvin_ax::crew::Changes { original: shifted(if clashes { -100_000 } else { 0 }), proposed: shifted(100_000), files: Vec::new() };
    super::accept::stage(s, "now", changes, clashes);
}

fn put(s: &mut State) {
    putting(s, false);
}

fn put_clash(s: &mut State) {
    putting(s, true);
}

fn one(s: &mut State) {
    desk(s);
    others(s);
    let mut tale = Tale::new("layout", "lead", Job::Layout);
    tale.says(Party::Person, bot("lead"), "Is there room for a 100 nF capacitor beside pin 14 of U2?", false, None, &[], &[]);
    tale.launch("lead");
    tale.does("lead", "Measured the free space around U2");
    tale.ends("lead", Phase::Done, "Yes. An 0805 fits 2.1 mm from **pin 14**, on the side of `R12`. The nearest copper is 0.42 mm away.", Vec::new());
    tale.says(Party::Person, bot("lead"), "Put it there and connect it.", false, None, &[], &[]);
    tale.launch("lead");
    tale.does("lead", "Placed C9 beside U2");
    tale.does("lead", "Routing C9 to VCC");
    place(s, tale, "Is there room for a 100 nF capacitor beside pin 14 of U2?", "lead");
}

fn page(s: &mut State) {
    list(s);
    s.bots.page.memory.insert(PROGRAMMER.into(), "Uses 0805 passives so they can be soldered by hand.\nKeeps the board at 95 × 80 mm.\nOrders from LCSC first, then Mouser.".into());
    other(s, "e", PROGRAMMER, "Is the reset line safe without a pull-up?", |tale| {
        tale.ends("lead", Phase::Done, "Add 10 kΩ from MCLR to VCC.", Vec::new());
    });
    other(s, "f", PROGRAMMER, ASKED, |tale| {
        tale.does("lead", "Reading the MT3608 datasheet");
    });
    s.bots.here = Here::Page(PROGRAMMER.into());
}

fn stock_page(s: &mut State) {
    list(s);
    s.bots.here = Here::Page("layout".into());
}

fn faces(s: &mut State) {
    list(s);
    s.bots.page.sheet = true;
    s.bots.here = Here::Page(String::new());
}

fn new_bot(s: &mut State) {
    list(s);
    s.bots.here = Here::Page(String::new());
}

fn accounts(s: &mut State) {
    list(s);
    s.bots.here = Here::Accounts;
}

fn models(s: &mut State) {
    one(s);
    s.bots.picking = Some(super::picker::Picking::Chat);
}

fn missing_account(s: &mut State) {
    accounts(s);
    s.bots.accounts.retain(|account| account.like != Some(Like::Codex));
    s.bots.places.look_for(Like::Codex);
}

fn installing(s: &mut State) {
    missing_account(s);
    s.bots.setup.installing = Some(Like::Codex);
}

fn install_failed(s: &mut State) {
    missing_account(s);
    s.bots.setup.failed = Some((Like::Codex, "Could not download the installer. Check your connection.".into()));
}

fn none_accounts(s: &mut State) {
    none(s);
    s.bots.here = Here::Accounts;
}

fn history(s: &mut State) {
    list(s);
    s.bots.here = Here::History;
}

fn design(s: &mut State) {
    desk(s);
    others(s);
    place(s, working(), ASKED, "lead");
    s.set_view(super::super::View::Board);
    s.bots.side = Some(Side::Design);
    for (name, part) in [("schematic", "U2"), ("layout", "J1")] {
        let found = s.engine.as_ref().and_then(|engine| {
            let footprint = engine.design().pcb().footprints.iter().find(|footprint| footprint.reference() == part)?;
            Some(Pointer::Item { document: engine.design().name(kelvin_engine::core::DocId::Board), id: footprint.uuid.to_string(), label: part.into() })
        });
        s.bots.map.at.extend(found.map(|pointer| (name.to_owned(), pointer)));
    }
}

fn large(s: &mut State) {
    desk(s);
    others(s);
    let mut tale = Tale::new(PROGRAMMER, "lead", Job::Design);
    tale.says(Party::Person, bot("lead"), ASKED, false, None, &[], &[]);
    tale.launch("lead");
    tale.does("lead", "Split the work into power, sockets and checks");
    for (name, id) in [("schematic", "schematic"), ("layout", "layout"), ("reviewer", "reviewer"), ("case", "case")] {
        tale.start("lead", seat(name, id, "Own one part of the change", &[], Job::Design, opus()));
    }
    let team: [(&str, &[(&str, &str, &str)]); 4] = [
        ("schematic", &[("parts-1", "parts", "Find the boost converter"), ("parts-2", "parts", "Find the inductor and the diode"), ("parts-3", "parts", "Find the USB-C socket"), ("parts-4", "parts", "Check stock for every new part with a name long enough to be cut off at the end of the line"), ("firmware", "firmware", "Write the first hardware test")]),
        ("layout", &[("layout-1", "layout", "Place the new supply"), ("layout-2", "layout", "Route the sockets"), ("layout-3", "layout", "Pour the ground zones"), ("parts-5", "parts", "Measure the courtyard of L3"), ("reviewer-1", "reviewer", "Check the return path")]),
        ("reviewer", &[("reviewer-2", "reviewer", "Run the electrical rules"), ("reviewer-3", "reviewer", "Run the design rules"), ("reviewer-4", "reviewer", "Read the datasheets again")]),
        ("case", &[("case-1", "case", "Move the USB cutout"), ("case-2", "case", "Check the lid screws")]),
    ];
    for (by, helpers) in team {
        for &(name, id, job) in helpers {
            tale.start(by, seat(name, id, job, &[], Job::Read, astra()));
        }
    }
    tale.ends("parts-1", Phase::Done, "MT3608 is in stock and needs four parts.", Vec::new());
    tale.ends("parts-3", Phase::Done, "TYPE-C-31-M-17 takes power only.", Vec::new());
    tale.ends("parts-4", Phase::Failed(Cause::Limit), "Codex reached its usage limit. It resets at 18:00.", Vec::new());
    tale.ends("layout-2", Phase::Stopped, "", Vec::new());
    tale.ends("layout-3", Phase::Done, "Both zones are poured.", Vec::new());
    tale.ends("reviewer-3", Phase::Failed(Cause::Died), "", Vec::new());
    tale.ends("case-2", Phase::Done, "The lid screws clear the plug.", Vec::new());
    tale.ends("case", Phase::Done, "The cutout moved 1.5 mm.", Vec::new());
    for (from, to, text) in [("parts-2", "parts-1", "Which switching frequency did you pick? The inductor depends on it."), ("layout-1", "schematic", "Can the enable pin of U7 come from the other side of J1?")] {
        let number = tale.says(bot(from), bot(to), text, true, None, &[], &[]);
        tale.add(Event::Parked { name: from.into(), on: vec![format!("m{number}")] });
    }
    tale.add(Event::Parked { name: "lead".into(), on: ["schematic", "layout", "reviewer"].map(String::from).to_vec() });
    tale.add(Event::Noted(Note { key: "vpp".into(), text: "13 V at 50 mA, only while a chip is written".into(), source: "PIC16F84A datasheet, page 63".into(), means: String::new(), instead: String::new(), by: bot("lead") }));
    place(s, tale, ASKED, "lead");
    s.bots.side = Some(Side::Crew);
}

const CHARGE_ASKED: &str = "A small USB-C charger for one lithium cell that tells me how full it is, with a case.";

fn charger(s: &mut State, full: bool) {
    desk(s);
    if let Some(chief) = s.bots.bots.get_mut("projects") {
        chief.full = full;
    }
}

fn begun(full: bool) -> Tale {
    let team = ["schematic", "parts", "layout", "reviewer", "case", "firmware"].map(|id| Teammate { bot: id.into(), access: Job::Whole, model: None, most: 2, project: None, helpers: vec![astra(), opus()], team: Vec::new(), name: String::new(), made_by: None }).to_vec();
    let mut tale = Tale { crew: Crew::default(), at: 1_798_272_000 };
    tale.add(Event::Opened { seat: Seat { team, full, ..seat("lead", "projects", "", &[], Job::Whole, opus()) } });
    tale.says(Party::Person, bot("lead"), CHARGE_ASKED, false, None, &[], &[]);
    tale.launch("lead");
    tale.does("lead", "Read the charger and gauge datasheets");
    tale
}

fn note(tale: &mut Tale, key: &str, text: &str, source: &str, means: &str, instead: &str) {
    tale.add(Event::Noted(Note { key: key.into(), text: text.into(), source: source.into(), means: means.into(), instead: instead.into(), by: bot("lead") }));
}

fn facts(tale: &mut Tale) {
    note(tale, "cell", "One lithium cell, 3.7 V, full at 4.20 V", "You said", "", "");
    note(tale, "current", "500 mA charge current, set by a 2.0 kΩ resistor", "nPM1300 datasheet, page 27", "Fills a 1,000 mAh cell in about two and a half hours", "");
    note(tale, "usb-c", "5.1 kΩ on CC1 and CC2", "USB Type-C specification, table 4-25", "Any USB-C charger will power it", "");
    note(tale, "size", "58.5 × 23 mm, two copper layers, parts on one side", "You said", "", "");
    note(tale, "charger", "nPM1300 charger at U2", "In stock, 18,000 at LCSC", "", "Not the TP4056: it needs more copper to shed its heat");
    note(tale, "gauge", "Cell level read from the charger, with its coil L1 beside it", "nPM1300 datasheet, page 61", "", "Not a resistor divider: it reads wrong under load");
    note(tale, "connector", "USB-C at J3 on a short edge, battery on the JST PH socket J4", "Drawn to fit 58.5 × 23 mm", "", "Not micro USB: its plug wears out sooner");
    note(tale, "mcu", "The module U1 reads the level and blinks it on D1", "BM15 datasheet, page 9", "", "Not an ESP32: it draws more while it sleeps");
}

fn part(name: &str, does: &str, bot_id: &str, done: &[&str], needs: &[&str], after: &[&str]) -> Part {
    let words = |list: &[&str]| list.iter().map(|&word| word.to_owned()).collect();
    Part { name: name.into(), does: does.into(), bot: bot_id.into(), done: words(done), needs: words(needs), settles: Vec::new(), after: words(after) }
}

fn charger_plan() -> Plan {
    let words = |list: &[&str]| list.iter().map(|&word| word.to_owned()).collect::<Vec<_>>();
    let risk = |what: &str, check: &str| Risk { what: what.into(), check: check.into() };
    Plan {
        goal: "A USB-C charger for one lithium cell that tells you how full it is".into(),
        gets: words(&["A 58.5 × 23 mm board that charges at 500 mA from any USB-C port", "A printed case with openings for the plug and the battery lead", "Firmware that blinks the charge level when you press the button"]),
        facts: words(&["cell", "current", "usb-c", "size"]),
        parts: vec![
            part("Power", "Charger and its status light", "schematic", &["The cell stops at 4.20 V in the simulation", "No electrical rule errors"], &["cell", "current"], &[]),
            part("USB", "USB-C socket and the two CC resistors", "schematic", &["5 V on VBUS with 5.1 kΩ on CC1 and CC2"], &["usb-c"], &[]),
            part("Gauge", "Fuel gauge and its two data lines", "parts", &["The gauge answers at address 0x36", "Pull-ups on SDA and SCL"], &[], &["Power"]),
            part("Case", "A shell with openings for the plug and lead", "case", &["The plug seats with the lid closed", "1.5 mm walls"], &["size"], &["USB"]),
            part("Layout", "Place and route on 58.5 × 23 mm", "layout", &["All nets routed", "No rule violations at 0.15 mm"], &["size"], &["Power", "USB", "Gauge"]),
            part("Firmware", "Read the gauge and blink the level", "firmware", &["Builds for the nRF54L15", "Four blinks when full"], &[], &["Gauge"]),
        ],
        risks: vec![
            risk("The charger runs warm with an empty cell", "A thermal simulation at 500 mA, with copper under its ground pin"),
            risk("The USB-C pads are only 0.3 mm wide", "Design rules at 0.15 mm clearance, and the maker's footprint"),
        ],
        unchecked: words(&["How warm the case feels in a pocket", "Whether your cell has its own protection board"]),
    }
}

fn heard(tale: &mut Tale) {
    let upto = tale.crew.messages().len() as u64;
    tale.add(Event::Shown { name: "lead".into(), upto, results: u64::MAX, over: true });
    tale.add(Event::Read { name: "lead".into(), upto });
}

fn planned(full: bool) -> Tale {
    let mut tale = begun(full);
    for (name, job) in [("parts-1", "Look up the charger"), ("parts-2", "Look up the connector")] {
        tale.start("lead", seat(name, "parts", job, &[], Job::Read, astra()));
    }
    facts(&mut tale);
    for name in ["parts-1", "parts-2"] {
        tale.ends(name, Phase::Done, "Found, with stock and datasheet.", Vec::new());
    }
    tale.add(Event::Planned(charger_plan()));
    heard(&mut tale);
    tale
}

fn start_part(tale: &mut Tale, name: &str, part: &str, bot_id: &str, access: Job) {
    let done: Vec<String> = charger_plan().part(part).map(|part| part.done.clone()).unwrap_or_default();
    let done: Vec<&str> = done.iter().map(String::as_str).collect();
    let mut chosen = seat(name, bot_id, "", &done, access, opus());
    chosen.part = Some(part.into());
    chosen.full = false;
    tale.start("lead", chosen);
}

fn building(full: bool) -> Tale {
    let mut tale = planned(full);
    if full {
        tale.start("lead", seat("reviewer", "reviewer", "Find what would make this plan fail", &[], Job::Read, astra()));
        tale.ends("reviewer", Phase::Done, "The plan stands. Add copper under the charger.", Vec::new());
    } else {
        tale.ends("lead", Phase::Done, "That is how I would build it.", Vec::new());
        tale.add(Event::Agreed);
        tale.says(Party::Person, bot("lead"), "Build it", false, None, &[], &[]);
        tale.launch("lead");
    }
    start_part(&mut tale, "power", "Power", "schematic", Job::Schematic);
    start_part(&mut tale, "usb", "USB", "schematic", Job::Schematic);
    tale.ends("power", Phase::Done, "The cell stops at 4.20 V. No rule errors.", Vec::new());
    tale.ends("usb", Phase::Done, "5 V on VBUS, both CC resistors in.", Vec::new());
    start_part(&mut tale, "gauge", "Gauge", "parts", Job::Schematic);
    start_part(&mut tale, "case", "Case", "case", Job::Case);
    tale.does("gauge", "Drawing the gauge and its pull-ups");
    tale.does("case", "Cutting the opening for the plug");
    tale.add(Event::Parked { name: "lead".into(), on: ["gauge", "case"].map(String::from).to_vec() });
    tale
}

fn show(s: &mut State, tale: Tale) {
    place(s, tale, CHARGE_ASKED, "lead");
    let project = s.engine.as_ref().map(|engine| engine.design().dir.join("pic_programmer.kicad_pro"));
    if let Some(chat) = s.bots.chats.last_mut() {
        chat.project = project;
    }
}

fn research(s: &mut State) {
    charger(s, false);
    let mut tale = begun(false);
    for (name, bot_id, job) in [("parts-1", "parts", "Look up the charger"), ("parts-2", "parts", "Look up the connector"), ("reviewer-1", "reviewer", "Look up the size")] {
        tale.start("lead", seat(name, bot_id, job, &[], Job::Read, astra()));
    }
    tale.add(Event::Parked { name: "lead".into(), on: ["parts-1", "parts-2", "reviewer-1"].map(String::from).to_vec() });
    show(s, tale);
}

fn plan(s: &mut State) {
    charger(s, false);
    let mut tale = planned(false);
    tale.ends("lead", Phase::Done, "That is how I would build it. Tell me what to change, or let it start.", Vec::new());
    show(s, tale);
}

fn plan_working(s: &mut State) {
    charger(s, false);
    show(s, building(false));
}

fn shown(s: &mut State) {
    s.bots.shown = true;
    ordering(s, "R15 and R16 set the 13 V supply, and they sit 20 mm from U4, the converter that listens to them. A long trace there picks up noise. I'd move both next to U4.", Stage::Clean);
    super::window::stage_shown(s, &["U4", "R15", "R16"]);
}

fn offer(s: &mut State) {
    s.bots.shown = true;
    ordering(s, "The schematic and the board don't match any more: R4 is in the schematic only.", Stage::Clean);
    super::window::stage_offer(s, "Update PCB from Schematic", "This puts R4 on your board. You choose what else comes along before anything changes.");
}

fn plan_changed(s: &mut State) {
    charger(s, false);
    let mut tale = building(false);
    tale.at = super::now();
    note(&mut tale, "light", "A 2 mm window in the lid over the light", "You said", "", "");
    let mut next = charger_plan();
    next.facts.push("light".into());
    if let Some(case) = next.parts.iter_mut().find(|part| part.name == "Case") {
        case.does = "A shell with a window over the light".into();
    }
    tale.add(Event::Planned(next));
    show(s, tale);
}

fn items(board: &str) -> Vec<std::ops::Range<usize>> {
    let (mut depth, mut start, mut quoted, mut escaped, mut out) = (0, 0, false, false, Vec::new());
    for (at, byte) in board.bytes().enumerate() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            b'(' if !quoted => {
                depth += 1;
                if depth == 2 { start = at; }
            }
            b')' if !quoted => {
                if depth == 2 { out.push(start..at + 1); }
                depth -= 1;
            }
            _ => {}
        }
    }
    out
}

fn stages(of: &[f32]) -> Vec<PathBuf> {
    let Some(from) = std::env::var_os("KELVIN_REF").map(|root| PathBuf::from(root).join("kicad/demos/royalblue54L_feather")) else { return Vec::new() };
    let name = "RoyalBlue54L-Feather";
    let Ok(board) = std::fs::read_to_string(from.join(name).with_extension("kicad_pcb")) else { return Vec::new() };
    let items = items(&board);
    let head = items.first().map_or(0, |item| item.start);
    let count = items.iter().filter(|item| board[item.start..].starts_with("(footprint ")).count() as f32;
    let to = std::env::temp_dir().join(format!("kelvin-stages-{}", std::process::id()));
    of.iter().enumerate().filter_map(|(stage, part)| {
        let mut seen = 0.0;
        let mut text = board[..head].to_owned();
        for item in &items {
            let item = &board[item.clone()];
            let keep = if item.starts_with("(footprint ") {
                seen += 1.0;
                seen <= count * part
            } else {
                *part > 1.0 || !["(segment", "(via", "(arc", "(zone", "(group"].iter().any(|start| item.starts_with(start))
            };
            if keep {
                text.push_str(item);
                text.push('\n');
            }
        }
        text.push(')');
        let dir = to.join(stage.to_string());
        std::fs::create_dir_all(&dir).ok()?;
        std::fs::write(dir.join(name).with_extension("kicad_pcb"), text).ok()?;
        let project = dir.join(name).with_extension("kicad_pro");
        for part in ["kicad_sch", "kicad_pro"] {
            std::fs::copy(from.join(name).with_extension(part), project.with_extension(part)).ok()?;
        }
        Some(project)
    }).collect()
}

fn staged(s: &mut State, index: Option<usize>, of: &[f32]) {
    let stages = stages(of);
    super::thread::reply::stage(s, index, &stages);
    if let Some(root) = stages.first().and_then(|file| file.parent()?.parent()) {
        if let Err(error) = std::fs::remove_dir_all(root) { s.bots.problem = Some(error.to_string()); }
    }
}

fn assembly_reply(s: &mut State) {
    let Some(root) = s.engine.as_ref().and_then(|e| e.design().dir.parent()) else { return };
    let Ok(project) = kelvin_ax::assembly::locate(root) else { return };
    let asked = "Check the wiring between the two boards and show me how they fit.";
    desk(s);
    let mut tale = Tale::new("projects", "lead", Job::Whole);
    tale.says(Party::Person, bot("lead"), asked, false, None, &[], &[]);
    tale.launch("lead");
    tale.does("lead", "Checked the four wires");
    tale.ends("lead", Phase::Done, "The two boards sit 6 mm apart. Connect the square pads first, then match pins 2 through 4 in order.\n~~~kelvin-view\nassembly\n~~~", Vec::new());
    let index = tale.crew.lead().map_or(0, |lead| lead.entries.len() - 1);
    place(s, tale, asked, "lead");
    super::thread::reply::stage_solid(s, index, &project);
}

fn case_reply(s: &mut State) {
    const CASE_ASKED: &str = "Make a slim snap-together case with holes for the light and both buttons.";
    desk(s);
    let mut tale = Tale::new("case", "lead", Job::Case);
    tale.says(Party::Person, bot("lead"), CASE_ASKED, false, None, &[], &[]);
    tale.launch("lead");
    tale.does("lead", "Measured the board");
    tale.does("lead", "Built the case");
    tale.ends("lead", Phase::Done, "The case is **65.6 × 30.1 × 17.1 mm** and snaps shut. It opens for USB-C, both buttons and the light. Print `base.stl` and `lid.stl` as they lie.", Vec::new());
    let index = tale.crew.lead().map_or(0, |lead| lead.entries.len() - 1);
    place(s, tale, CASE_ASKED, "lead");
    if let Some(project) = s.engine.as_ref().and_then(|engine| engine.project.as_ref()).map(|project| project.path.clone()) {
        super::thread::reply::stage_solid(s, index, &project);
    }
}

fn live(s: &mut State) {
    charger(s, true);
    let mut tale = finishing_with(true);
    tale.launch("lead");
    for words in ["Merged the power and USB sheets", "Checked the pin map against the datasheet", "Set the board outline to 58.5 × 23 mm", "Placed the USB-C socket on the short edge", "Moved the charger next to its coil", "Placing the parts around the charger"] {
        tale.does("lead", words);
    }
    show(s, tale);
    staged(s, None, &[0.15, 0.35, 0.6]);
}

fn finished_made(s: &mut State) {
    let dir = s.engine.as_ref().map(|engine| engine.design().dir.clone()).unwrap_or_default();
    let finished = Finished {
        files: [(Made::Gerbers, "gerbers"), (Made::Parts, "parts.csv"), (Made::Case, "case.stl"), (Made::Firmware, "firmware")].map(|(kind, name)| (kind, dir.join(name))).to_vec(),
        saved_version: Some("9f8a17b".into()),
    };
    s.bots.thread.finished.made.insert("now".into(), finished);
}

fn finishing_with(full: bool) -> Tale {
    let mut tale = building(full);
    tale.ends("gauge", Phase::Done, "The gauge is drawn.", Vec::new());
    tale.ends("case", Phase::Done, "The case fits.", Vec::new());
    tale
}

fn finishing(last: Phase) -> Tale {
    let mut tale = finishing_with(false);
    start_part(&mut tale, "layout", "Layout", "layout", Job::Layout);
    start_part(&mut tale, "firmware", "Firmware", "firmware", Job::Firmware);
    tale.ends("layout", Phase::Done, "Routed with no violations.", Vec::new());
    tale.ends("firmware", last, "The firmware builds.", Vec::new());
    tale.launch("lead");
    heard(&mut tale);
    tale
}

fn plan_done(s: &mut State) {
    charger(s, false);
    let mut tale = finishing(Phase::Done);
    tale.ends("lead", Phase::Done, "The charger is in your project. It charges at 500 mA, and a press of the button blinks the level.", vec![
        Point { want: "erc".into(), claim: None, found: Some((true, "No errors or warnings".into())) },
        Point { want: "drc".into(), claim: None, found: Some((true, "3 warnings".into())) },
    ]);
    let index = tale.crew.lead().map(|lead| lead.entries.len() - 1);
    show(s, tale);
    finished_made(s);
    staged(s, index, &[0.15, 0.35, 0.6, 1.0, 2.0]);
}

fn ordering(s: &mut State, answer: &str, stage: Stage) {
    charger(s, false);
    let mut tale = begun(false);
    tale.ends("lead", Phase::Done, "The board is drawn.", Vec::new());
    tale.says(Party::Person, bot("lead"), "Check this board before I order 30. Tell me about anything wrong first, then stock, then cost.", false, None, &[], &[]);
    tale.launch("lead");
    for words in ["Read 4 datasheets", "Checked 38 pins against them", "Looked up 19 parts at LCSC", "Found 2 parts that do the same job for less"] {
        tale.does("lead", words);
    }
    tale.ends("lead", Phase::Done, answer, vec![Point { want: "drc".into(), claim: None, found: Some((true, "No errors or warnings".into())) }]);
    let index = tale.crew.lead().map(|lead| lead.entries.len() - 1);
    show(s, tale);
    staged(s, index, &[2.0]);
    let result = s.bots.chat().and_then(|chat| Some((chat.id.clone(), super::accept::result_id(chat.crew.lead()?.result))));
    s.bots.store.delivered.extend(result);
    super::thread::order::stage(s, stage);
}

fn order(s: &mut State) {
    ordering(s, "Don't order it yet. The SWD connector's reset pin isn't connected, and the board rules can't see that. Two parts are also worth swapping, one because LCSC is nearly out of it.", Stage::Found);
}

fn order_clean(s: &mut State) {
    ordering(s, "Both changes are in. I read the datasheets again and found no faults in the pins I checked, and LCSC has enough of every part for 30 boards.", Stage::Clean);
}

fn order_ask(s: &mut State) {
    ordering(s, "The SWD connector's reset pin isn't connected. I can't look up stock or prices until you allow it.", Stage::Refused);
}

fn order_files(s: &mut State) {
    ordering(s, "Both changes are in. I read the datasheets again and found no faults in the pins I checked, and LCSC has enough of every part for 30 boards.", Stage::Files);
}

fn order_new(s: &mut State) {
    charger(s, false);
    s.bots.here = Here::New { bot: "projects".into(), project: s.engine.as_ref().map(|engine| engine.design().dir.join("pic_programmer.kicad_pro")) };
}

fn finished_short(s: &mut State) {
    charger(s, false);
    let mut tale = finishing(Phase::Short);
    tale.ends("lead", Phase::Short, "The board and case are done. The firmware does not yet blink the level.", vec![
        Point { want: "Firmware that blinks the charge level".into(), claim: Some((true, "It builds".into())), found: Some((false, "It builds, but no blink happens in the simulation".into())) },
        Point { want: "A 58.5 × 23 mm board".into(), claim: Some((true, "58.5 × 23 mm".into())), found: Some((true, "58.5 × 23 mm".into())) },
        Point { want: "drc".into(), claim: None, found: Some((true, "No errors or warnings".into())) },
    ]);
    let index = tale.crew.lead().map(|lead| lead.entries.len() - 1);
    show(s, tale);
    finished_made(s);
    staged(s, index, &[2.0]);
}

fn full_working(s: &mut State) {
    charger(s, true);
    show(s, building(true));
}

fn full(s: &mut State) {
    full_working(s);
    s.bots.thread.access.open = true;
}

fn page_full(s: &mut State) {
    list(s);
    if let Some(bot) = s.bots.bots.get_mut(PROGRAMMER) {
        bot.full = true;
    }
    s.bots.here = Here::Page(PROGRAMMER.into());
}

fn chief_tale(s: &mut State) -> (Tale, PathBuf, PathBuf) {
    first(s);
    let root = s.engine.as_ref().and_then(|engine| engine.design().dir.parent().map(PathBuf::from)).unwrap_or_default();
    let (lamp, weather) = (root.join("desk-lamp/desk-lamp.kicad_pro"), root.join("weather-station/weather-station.kicad_pro"));
    let chief = s.bots.bots["projects"].clone();
    let lead = Seat::lead(&chief, &s.bots.bots, Job::Whole, opus(), None, vec![lamp.clone(), weather.clone()]);
    let mut tale = Tale { crew: Crew::default(), at: 1_798_272_000 };
    tale.add(Event::Opened { seat: lead });
    (tale, lamp, weather)
}

fn made_tale(s: &mut State) -> Tale {
    let (mut tale, lamp, weather) = chief_tale(s);
    tale.says(Party::Person, bot("lead"), "A desk lamp I can dim, and a small weather station for the window.", false, None, &[], &[]);
    tale.launch("lead");
    tale.does("lead", "Agreed the plan for both");
    tale.says(bot("lead"), Party::Person, "Both will go on, so each gets a bot of its own. Desk lamp starts on the dimmer now.", false, None, &[], &[]);
    for (number, name, job, project, team) in [
        (21, "Desk lamp", "Look after the lamp board and its case.", lamp, ["layout", "case", "firmware"]),
        (22, "Weather station", "Look after the sensor board that sits by the window.", weather, ["schematic", "parts", "layout"]),
    ] {
        let mut made = own(number, name, job, Job::Whole);
        (made.account, made.model, made.effort, made.project, made.made_by) = (None, String::new(), String::new(), Some(project), Some("projects".into()));
        made.team = team.iter().map(|&id| mate(id, None, 1)).collect();
        tale.add(Event::Made { by: "lead".into(), bot: Box::new(made) });
    }
    let lamp_id = tale.crew.made()[0].id.clone();
    tale.start("lead", seat("desk-lamp", &lamp_id, "Draw the dimmer for the lamp", &["Dims from 0 to 100 %"], Job::Schematic, opus()));
    tale.does("desk-lamp", "Choosing the LED driver");
    tale.add(Event::Parked { name: "lead".into(), on: vec!["desk-lamp".into()] });
    tale
}

fn made(s: &mut State) {
    let tale = made_tale(s);
    for bot in tale.crew.made().to_vec() {
        s.bots.order.insert(0, bot.id.clone());
        s.bots.store.layout.fresh.insert(bot.id.clone());
        s.bots.bots.insert(bot.id.clone(), bot);
    }
    place(s, tale, "A desk lamp and a weather station", "lead");
}

fn page_made(s: &mut State) {
    made(s);
    let id = s.bots.order[1].clone();
    s.bots.here = Here::Page(id);
}

const BEFORE: &str = "Look after this board. Split larger changes between the specialists and check their work together before you show it.";
const AFTER: &str = "Look after this board. Split larger changes between the specialists and check their work together before you show it. Keep every new part hand solderable, 0805 or larger.";

fn taught(s: &mut State) {
    desk(s);
    others(s);
    let mut tale = working();
    tale.add(Event::Taught { by: "lead".into(), bot: PROGRAMMER.into(), instructions: AFTER.into(), because: "You said you solder these by hand".into() });
    tale.add(Event::Taught { by: "lead".into(), bot: PROGRAMMER.into(), instructions: format!("{AFTER} Order from LCSC first."), because: "The stock check failed twice".into() });
    if let Some(bot) = s.bots.bots.get_mut(PROGRAMMER) { bot.instructions = AFTER.into(); }
    let version = |text: String, at: u64, by: Option<&str>, because: &str, standing: Lessons, key: &str| Version { text, at, by: by.map(Into::into), because: because.into(), standing, key: key.into(), before: BEFORE.into() };
    let now = super::now();
    s.bots.store.versions.insert(PROGRAMMER.into(), vec![
        version(BEFORE.into(), 0, None, "", Lessons::Used, ""),
        version(AFTER.into(), now - 7200, Some(PROGRAMMER), "You said you solder these by hand", Lessons::Used, "now:0"),
        version(format!("{AFTER} Order from LCSC first."), now - 600, Some(PROGRAMMER), "The stock check failed twice", Lessons::Unused, "now:1"),
    ]);
    place(s, tale, ASKED, "lead");
}

fn page_versions(s: &mut State) {
    taught(s);
    s.bots.here = Here::Page(PROGRAMMER.into());
    s.bots.page.bound = PROGRAMMER.into();
    s.bots.page.name = rune::TextEdit::new("PIC programmer");
    s.bots.page.instructions = rune::TextEdit::new(AFTER);
    s.bots.page.earlier = true;
    s.bots.page.version = Some(2);
}

#[cfg(test)]
pub(in crate::shell) fn saved_chat(s: &mut State, folder: &std::path::Path) {
    member(s);
    s.bots.store.home = Some(crate::shell::agentbar::Home { config: folder.join("agents.json"), store: folder.join("store"), work: folder.join("work"), dirs: Vec::new(), kelvin: None });
}

#[cfg(test)]
pub(in crate::shell) fn switch_draft(s: &mut State, here: Here) {
    super::act::go(s, here);
}

#[cfg(test)]
pub(in crate::shell) fn imported_chat(home: &crate::shell::agentbar::Home) -> Crew {
    assert_eq!(super::store::migrate(home), (None, true));
    let mut chats = kelvin_ax::crew::list(&home.work);
    assert_eq!(chats.len(), 1);
    chats.pop().unwrap().crew
}

#[cfg(test)]
pub(in crate::shell) fn draft_on_disk(folder: &std::path::Path) -> String {
    let home = crate::shell::agentbar::Home { config: folder.join("agents.json"), store: folder.join("store"), work: folder.join("work"), dirs: Vec::new(), kelvin: None };
    super::store::kept(&home, "now").draft
}
