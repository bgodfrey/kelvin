use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use kelvin_engine::core::Engine;
use kelvin_engine::project::backup::sha256_hex;
use serde_json::{Value, json};

use super::copper;
use super::input::{make_dir, read, write};
use super::picture::{Frame, Painter};
use super::table;

const LETTERS: [&str; 4] = ["A", "B", "C", "D"];
const WORTH_A_LOOK: f64 = 0.85;
const QUESTIONS: &str = "# Which board would you sign?

Each folder holds the same board, routed by different hands. A, B, C and D change places from board to board.
Look at every layer and both close-ups before you answer. For each board write one line:

board 01: best B, worst A, why: ...

Name what you see and where: track style, vias, planes cut apart, pairs, entries into pads, crowding, detours, and connections that are missing.
";

struct Contender {
    name: String,
    board: PathBuf,
}

fn seed() -> Result<String, String> {
    let mut bytes = [0; 16];
    fs::File::open("/dev/urandom").and_then(|mut file| file.read_exact(&mut bytes)).map_err(|e| format!("draw a random order: {e}"))?;
    Ok(sha256_hex(&bytes))
}

fn prepared(cache: &Path, record: &Value) -> Result<PathBuf, String> {
    let wanted = record["input"]["input_sha256"].as_str().ok_or("the record names no input")?;
    let found = fs::read_dir(cache).map_err(|e| format!("read {}: {e}", cache.display()))?.flatten().map(|entry| entry.path()).find(|dir| {
        read(&dir.join("about.json")).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).is_some_and(|about| about["input_sha256"] == wanted)
    });
    found.map(|dir| dir.join("original.kicad_pcb")).ok_or_else(|| "the original is not in the cache any more".to_string())
}

fn paint(painter: &mut Painter, contenders: &[Contender], dir: &Path, seed: &str) -> Result<Value, String> {
    let engine = Engine::open(&contenders[0].board).map_err(|e| format!("open {}: {e}", contenders[0].board.display()))?;
    let whole = Frame::of(engine.design().pcb()).ok_or("the board draws nothing")?;
    let frames: Vec<(&str, Frame)> = whole.close_ups(engine.design().pcb()).into_iter().zip(["close1", "close2"]).map(|(frame, name)| (name, frame)).chain([("whole", whole)]).collect();
    drop(engine);
    let mut order: Vec<&Contender> = contenders.iter().collect();
    order.sort_by_key(|contender| sha256_hex(format!("{seed} {} {}", dir.display(), contender.name).as_bytes()));
    let mut key = json!({});
    for (letter, contender) in LETTERS.iter().zip(order) {
        let to = dir.join(letter);
        make_dir(&to)?;
        let scratch = to.join("board.kicad_pcb");
        write(&scratch, &copper::without_signs_of_origin(&read(&contender.board)?))?;
        fs::copy(contender.board.with_extension("kicad_pro"), scratch.with_extension("kicad_pro")).map_err(|e| format!("copy the project: {e}"))?;
        painter.copper(&scratch, &frames, &to)?;
        for file in fs::read_dir(&to).map_err(|e| e.to_string())?.flatten().map(|entry| entry.path()).filter(|file| file.extension().is_none_or(|extension| extension != "png")) {
            fs::remove_file(&file).map_err(|e| format!("remove {}: {e}", file.display()))?;
        }
        key[*letter] = json!(contender.name);
    }
    Ok(key)
}

fn page(out: &Path, boards: usize) -> Result<String, String> {
    let mut html = String::from("<!doctype html><meta charset=utf-8><title>Which board would you sign?</title><style>body{font:16px system-ui;margin:24px;background:#fff;color:#111}section{margin-bottom:64px}.row{display:grid;grid-auto-flow:column;grid-auto-columns:1fr;gap:16px;margin:8px 0 24px}img{width:100%;border:1px solid #ccc}figure{margin:0}</style><h1>Which board would you sign?</h1>\n");
    for number in 1..=boards {
        let folder = format!("board{number:02}");
        html += &format!("<section><h2>Board {number:02}</h2>\n");
        let letters: Vec<&str> = LETTERS.into_iter().filter(|letter| out.join(&folder).join(letter).is_dir()).collect();
        let mut views: Vec<String> = fs::read_dir(out.join(&folder).join(letters[0])).map_err(|e| e.to_string())?.flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
        views.sort();
        for view in views {
            html += &format!("<h3>{}</h3><div class=row>", view.trim_end_matches(".png").replace('-', ", "));
            for letter in &letters {
                html += &format!("<figure><a href=\"{folder}/{letter}/{view}\"><img loading=lazy alt=\"{letter}, {view}\" src=\"{folder}/{letter}/{view}\"></a><figcaption>{letter}</figcaption></figure>");
            }
            html += "</div>\n";
        }
        html += "</section>\n";
    }
    Ok(html)
}

pub(super) fn run(out: &str, runs: &[&str], cache: &Path) -> Result<bool, String> {
    if runs.is_empty() || runs.len() >= LETTERS.len() {
        return Err("name one to three runs".to_string());
    }
    let (out, seed) = (PathBuf::from(out), seed()?);
    if out.exists() {
        return Err(format!("{} exists already", out.display()));
    }
    let all: Vec<(&str, Vec<Value>)> = runs.iter().map(|run| Ok((*run, super::records(run)?))).collect::<Result<_, String>>()?;
    let mut names: Vec<String> = all[0].1.iter().map(table::name).filter(|name| all.iter().all(|(_, records)| records.iter().any(|record| table::name(record) == *name && record["completion"].as_f64().is_some_and(|done| done >= WORTH_A_LOOK) && record["shapes_lost"].as_object().is_none_or(|lost| lost.is_empty())))).collect();
    names.sort_by_key(|name| sha256_hex(format!("{seed} {name}").as_bytes()));
    let mut painter = Painter::new()?;
    let mut key = Vec::new();
    for (at, name) in names.iter().enumerate() {
        let mut contenders = Vec::new();
        for (run, records) in &all {
            let record = records.iter().find(|record| table::name(record) == *name).ok_or("a record is gone")?;
            if contenders.is_empty() {
                contenders.push(Contender { name: "original".to_string(), board: prepared(cache, record)? });
            }
            let board = record["identity"]["board"].as_str().ok_or("the record names no board")?;
            contenders.push(Contender { name: format!("{} of {run}", record["identity"]["router"].as_str().unwrap_or("?")), board: Path::new(run).join(board).join("judged/judged.kicad_pcb") });
        }
        let folder = format!("board{:02}", at + 1);
        key.push(json!({ "folder": folder, "board": name, "letters": paint(&mut painter, &contenders, &out.join(&folder), &seed)? }));
    }
    write(&out.join("index.html"), &page(&out, names.len())?)?;
    write(&out.join("questions.md"), QUESTIONS)?;
    let secret = out.with_extension("key.json");
    write(&secret, &json!({ "seed": seed, "boards": key }).to_string())?;
    println!("{} boards in {}, key in {}", names.len(), out.display(), secret.display());
    Ok(true)
}
