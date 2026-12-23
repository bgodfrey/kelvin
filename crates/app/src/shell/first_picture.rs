use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::SystemTime;

use kelvin_app::canvas::picture::Capture;
use kelvin_engine::cache::{Cache, Key, kpic};
use kelvin_engine::drawing_sheet::Clock;
use rune::{El, Pixels, Waker, el};

use super::open::{self, Look};
use crate::theme::motion;

const SIDE_EXTENSIONS: [&str; 4] = ["kicad_pro", "kicad_prl", "kicad_wks", "kicad_dru"];

struct Entry {
    cache: Cache,
    key: Key,
    project: PathBuf,
    looks: String,
}

type Found = (Entry, Option<kpic::Picture>);

#[derive(Clone, Copy, PartialEq)]
struct Held {
    size: [u32; 2],
    points: [u32; 2],
    adapter: u64,
}

impl Held {
    fn of(picture: &kpic::Picture) -> Held {
        Held { size: picture.size, points: picture.points, adapter: picture.adapter }
    }
}

pub struct Shown {
    pixels: Pixels,
    held: Held,
}

impl Shown {
    pub fn new(picture: kpic::Picture) -> Shown {
        let held = Held::of(&picture);
        let pixels = Pixels::new();
        pixels.set(picture.size[0], picture.size[1], picture.rgba);
        Shown { pixels, held }
    }

    pub fn fits(&self, area: [f32; 2], scale: f32, adapter: u64) -> bool {
        let size = area.map(|side| (side * scale).round().max(1.0) as u32);
        let points = size.map(|side| (f64::from(side) / f64::from(scale)).round() as u32);
        self.held.size == size && self.held.points == points && (adapter == 0 || self.held.adapter == adapter)
    }

    pub fn view(&self) -> El {
        let [width, height] = self.held.points.map(|side| side as f32);
        el().size(width, height).pixels(&self.pixels).key("first-picture").transition(motion::at_once()).role("img").label("The board as it was drawn when it was last opened")
    }
}

#[derive(Default)]
pub struct Lookup {
    found: Option<Receiver<Found>>,
    entry: Option<(Entry, Option<Held>)>,
    pub shown: Option<Shown>,
    pub presses: Option<u64>,
    pub drawn: bool,
}

struct Wanted {
    known: Option<(Entry, Option<Held>)>,
    waiting: Option<Receiver<Found>>,
    adapter: u64,
}

impl Wanted {
    fn keep(self, size: [u32; 2], points: [u32; 2], rgba: Vec<u8>) {
        let Wanted { known, waiting, adapter } = self;
        let arrived = known.or_else(|| waiting.and_then(|found| found.recv().ok()).map(|(entry, picture)| (entry, picture.as_ref().map(Held::of))));
        let Some((Entry { cache, key: wanted, project, looks }, held)) = arrived else { return };
        if held != Some(Held { size, points, adapter }) && key(&project, &looks) == Some(wanted) {
            kpic::store(cache, wanted, kpic::Picture { size, points, adapter, rgba });
        }
    }
}

fn looks(look: &Look) -> String {
    let theme: Option<BTreeMap<i32, String>> = look.theme.as_ref().map(|theme| theme.iter().map(|(layer, color)| (*layer, format!("{color:?}"))).collect());
    format!("{:?} {theme:?} {:?} {:?} {} {}", look.palette, look.display, look.hi_contrast_factor, look.ratsnest_global, look.ratsnest_curved)
}

fn file_identity(path: &Path) -> String {
    let meta = std::fs::metadata(path).ok();
    let modified = meta.as_ref().and_then(|meta| meta.modified().ok()).and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok()).map_or(0, |since| since.as_nanos());
    format!("{} {} {modified}", path.display(), meta.map_or(0, |meta| meta.len()))
}

fn drawn_inputs<'a>(files: impl Iterator<Item = &'a [u8]>) -> Option<Vec<(String, Vec<u8>)>> {
    const FACE: &str = "(face \"";
    let mut faces = BTreeSet::new();
    let mut dated = false;
    for bytes in files {
        let text = kelvin_engine::richio::utf8_text(bytes);
        faces.extend(text.match_indices(FACE).filter_map(|(at, _)| text[at + FACE.len()..].split('"').next()).map(str::to_owned));
        for (at, _) in text.match_indices('{') {
            if !text[..at].ends_with(['$', '@']) {
                continue;
            }
            let expression = text[at + 1..].split(['"', '\n']).next().unwrap_or_default();
            if ["CURRENT_TIME", "VCSHASH", "VCSSHORTHASH", "now(", "random("].iter().any(|changing| expression.contains(changing)) {
                return None;
            }
            dated |= expression.contains("CURRENT_DATE") || expression.contains("today(");
        }
    }
    let mut inputs = Vec::new();
    if dated {
        inputs.push(("date".to_owned(), Clock::now().date.into_bytes()));
    }
    for name in faces {
        for (bold, italic) in [(false, false), (true, false), (false, true), (true, true)] {
            let found = kelvin_engine::font::fontconfig::find_font(&name, bold, italic, &[]);
            let identity = found.map_or_else(String::new, |font| format!("{} {}", file_identity(&font.file), font.face_index));
            inputs.push((format!("font {name} {bold} {italic}"), identity.into_bytes()));
        }
    }
    Some(inputs)
}

fn key(project: &Path, looks: &str) -> Option<Key> {
    let board = std::fs::read(project.with_extension("kicad_pcb")).ok()?;
    kelvin_engine::trace::mark("first picture: board read");
    let mut inputs: Vec<(String, Vec<u8>)> = std::fs::read_dir(project.parent()?)
        .ok()?
        .flatten()
        .filter(|entry| entry.path().extension().and_then(|extension| extension.to_str()).is_some_and(|extension| SIDE_EXTENSIONS.contains(&extension)))
        .filter_map(|entry| Some((entry.file_name().to_string_lossy().into_owned(), std::fs::read(entry.path()).ok()?)))
        .collect();
    inputs.sort();
    if let Some(sheet) = kelvin_engine::project::Project::open(project).ok().and_then(|opened| opened.board_drawing_sheet_file) {
        inputs.push((format!("sheet {}", sheet.display()), std::fs::read(&sheet).unwrap_or_default()));
    }
    let drawn = drawn_inputs(inputs.iter().map(|(_, bytes)| bytes.as_slice()).chain([board.as_slice()]))?;
    inputs.extend(drawn);
    inputs.push(("project".into(), project.as_os_str().as_encoded_bytes().to_vec()));
    kelvin_engine::trace::mark("first picture: inputs");
    inputs.push(("looks".into(), looks.as_bytes().to_vec()));
    inputs.push(("board".into(), board));
    let borrowed: Vec<(&str, &[u8])> = inputs.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice())).collect();
    Some(kpic::key(&borrowed))
}

fn find(path: &Path, looks: String) -> Option<Found> {
    let cache = Cache::open()?;
    let project = std::path::absolute(open::project_file(path).ok()?).ok()?;
    let key = key(&project, &looks)?;
    kelvin_engine::trace::mark("first picture: key");
    let picture = kpic::load(&cache, &key).ok();
    kelvin_engine::trace::mark("first picture: read");
    Some((Entry { cache, key, project, looks }, picture))
}

impl Lookup {
    pub fn start(path: &Path, look: &Look, waker: Waker) -> Lookup {
        let (send, receive) = channel();
        let (path, looks) = (path.to_path_buf(), looks(look));
        let spawned = std::thread::Builder::new().name("kelvin-first-picture".into()).spawn(move || {
            if let Some(found) = find(&path, looks) {
                if send.send(found).is_ok() {
                    waker();
                }
            }
        });
        Lookup { found: spawned.ok().map(|_| receive), ..Lookup::default() }
    }

    pub fn poll(&mut self) -> bool {
        let Some((entry, picture)) = self.found.as_ref().and_then(|found| found.try_recv().ok()) else { return false };
        self.found = None;
        self.entry = Some((entry, picture.as_ref().map(Held::of)));
        let Some(picture) = picture else { return false };
        self.shown = Some(Shown::new(picture));
        kelvin_engine::trace::mark("first picture: found");
        true
    }

    pub fn capture(&mut self, adapter: u64) -> Option<Capture> {
        self.poll();
        let (known, waiting) = (self.entry.take(), self.found.take());
        if known.is_none() && waiting.is_none() {
            return None;
        }
        let held = known.as_ref().and_then(|(_, held)| *held).filter(|held| held.adapter == adapter).map(|held| (held.size, held.points));
        let wanted = Wanted { known, waiting, adapter };
        let mut capture = Capture::new(move |size, points, rgba| wanted.keep(size, points, rgba));
        capture.held = held;
        capture.presses = self.presses;
        Some(capture)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use kelvin_engine::cache::{Cache, finish_writes, kpic};

    use super::{Entry, Wanted, key};

    fn project(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let dir = crate::test_ref::scratch(&format!("first-picture-{name}"));
        for file in ["p.kicad_pcb", "p.kicad_pro"] {
            std::fs::write(dir.join(file), "{}").expect("the file is written");
        }
        (dir.join("p.kicad_pro"), dir)
    }

    #[test]
    fn a_capture_whose_key_comes_late_is_kept_and_one_whose_key_never_comes_stores_nothing() {
        let (project, dir) = project("late");
        let cache = Cache::at(dir.join("cache"));
        let wanted = key(&project, "light").expect("a key");
        let entry = || Entry { cache: cache.clone(), key: wanted, project: project.clone(), looks: "light".into() };

        let (send, waiting) = channel::<super::Found>();
        drop(send);
        Wanted { known: None, waiting: Some(waiting), adapter: 9 }.keep([1, 1], [1, 1], vec![1; 4]);
        finish_writes();
        assert!(kpic::load(&cache, &wanted).is_err(), "nothing is stored without a key");

        let (send, waiting) = channel();
        let late = (entry(), None);
        let sender = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            send.send(late).expect("the capture waits");
        });
        Wanted { known: None, waiting: Some(waiting), adapter: 9 }.keep([1, 1], [1, 1], vec![2; 4]);
        sender.join().expect("the sender ends");
        finish_writes();
        assert_eq!(kpic::load(&cache, &wanted).map(|picture| (picture.adapter, picture.rgba)), Ok((9, vec![2; 4])));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_picture_key_moves_with_the_board_every_side_file_and_the_looks_and_with_nothing_else() {
        let dir = crate::test_ref::scratch("first-picture");
        let project = dir.join("p.kicad_pro");
        let files = ["p.kicad_pcb", "p.kicad_pro", "p.kicad_prl", "p.kicad_dru", "sheet.kicad_wks"];
        for name in files {
            std::fs::write(dir.join(name), "{}").expect("the file is written");
        }
        let base = key(&project, "light").expect("a key");
        assert_eq!(key(&project, "light"), Some(base));
        assert_ne!(key(&project, "dark"), Some(base), "looks");
        for name in files {
            std::fs::write(dir.join(name), "{ }").expect("the file is changed");
            assert_ne!(key(&project, "light"), Some(base), "{name}");
            std::fs::write(dir.join(name), "{}").expect("the file is restored");
        }
        std::fs::write(dir.join("notes.txt"), "x").expect("an unread file");
        assert_eq!(key(&project, "light"), Some(base));
        std::fs::remove_file(dir.join("p.kicad_pcb")).expect("the board goes");
        assert_eq!(key(&project, "light"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
