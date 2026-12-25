use std::path::Path;

use super::list::{self, Order};
use super::load::Loaded;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    TopPaste,
    TopSilkscreen,
    TopMask,
    TopCopper,
    InnerCopper,
    BottomCopper,
    BottomMask,
    BottomSilkscreen,
    BottomPaste,
    Outline,
    Drill,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    All,
    Front,
    Back,
}

impl Side {
    pub const ALL: [Side; 3] = [Side::All, Side::Front, Side::Back];

    pub fn name(self) -> &'static str {
        match self {
            Side::All => "All",
            Side::Front => "Front",
            Side::Back => "Back",
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Side::All => "Show every file",
            Side::Front => "Show the front side: silkscreen, solder mask and copper, with the board outline and the drills",
            Side::Back => "Show the back side from below: copper, solder mask and silkscreen, with the board outline and the drills",
        }
    }

    pub fn shows(self, place: Place) -> bool {
        match self {
            Side::All => true,
            Side::Front => matches!(place, Place::TopSilkscreen | Place::TopMask | Place::TopCopper | Place::Outline | Place::Drill),
            Side::Back => matches!(place, Place::BottomCopper | Place::BottomMask | Place::BottomSilkscreen | Place::Outline | Place::Drill),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Role {
    pub place: Place,
    pub layer: i32,
    pub name: String,
    pub extension: String,
}

fn base_name(name: &str) -> String {
    Path::new(name).file_name().map_or_else(|| name.to_owned(), |base| base.to_string_lossy().into_owned())
}

fn is_separator(c: char) -> bool {
    matches!(c, '-' | '_' | '.' | ' ')
}

fn shared_prefix(names: &[String]) -> usize {
    let [first, rest @ ..] = names else { return 0 };
    if rest.is_empty() {
        return 0;
    }
    let first: Vec<char> = first.chars().collect();
    let mut shared = first.len();
    for name in rest {
        shared = first.iter().zip(name.chars()).take(shared).take_while(|(a, b)| **a == *b).count();
    }
    let ends_a_word = names.iter().all(|name| name.chars().nth(shared).is_none_or(is_separator));
    if !ends_a_word {
        let within = &first[..shared];
        let cut = within.iter().rposition(|c| is_separator(*c) && *c != '_').or_else(|| within.iter().rposition(|c| *c == '_'));
        shared = cut.map_or(0, |at| at + 1);
    }
    shared
}

pub fn stems(names: &[String]) -> Vec<(String, String)> {
    let names: Vec<String> = names.iter().map(|name| base_name(name)).collect();
    let shared = shared_prefix(&names);
    names
        .iter()
        .map(|name| {
            let (whole, extension) = match name.rfind('.') {
                Some(dot) if dot > 0 => (&name[..dot], name[dot + 1..].to_owned()),
                _ => (name.as_str(), String::new()),
            };
            let stem: String = whole.chars().skip(shared).collect();
            let stem = stem.trim_start_matches(is_separator);
            (if stem.is_empty() { whole.to_owned() } else { stem.to_owned() }, extension)
        })
        .collect()
}

fn layer_number(id: &str) -> i32 {
    id.get(1..).and_then(|number| number.parse().ok()).unwrap_or(0)
}

fn from_extension(name: &str) -> Place {
    let (order, extension) = list::layer_from_filename(name);
    match order {
        Order::BoardOutline if extension != ".GBR" && extension != ".FAB" => Place::Outline,
        Order::Drill => Place::Drill,
        Order::TopPaste => Place::TopPaste,
        Order::TopSilkScreen => Place::TopSilkscreen,
        Order::TopSolderMask => Place::TopMask,
        Order::TopCopper => Place::TopCopper,
        Order::Inner => Place::InnerCopper,
        Order::BottomCopper => Place::BottomCopper,
        Order::BottomSolderMask => Place::BottomMask,
        Order::BottomSilkScreen => Place::BottomSilkscreen,
        Order::BottomPaste => Place::BottomPaste,
        _ => Place::Other,
    }
}

fn place_name(place: Place) -> Option<&'static str> {
    Some(match place {
        Place::TopPaste => "F.Paste",
        Place::TopSilkscreen => "F.Silkscreen",
        Place::TopMask => "F.Mask",
        Place::TopCopper => "F.Cu",
        Place::InnerCopper => "Inner copper",
        Place::BottomCopper => "B.Cu",
        Place::BottomMask => "B.Mask",
        Place::BottomSilkscreen => "B.Silkscreen",
        Place::BottomPaste => "B.Paste",
        Place::Outline => "Edge.Cuts",
        Place::Drill => "Drill",
        Place::Other => return None,
    })
}

pub fn role(file: &Loaded, stem: &str, extension: &str) -> Role {
    let role = |place: Place, layer: i32, name: String| Role { place, layer, name, extension: extension.to_ascii_lowercase() };
    let named = |place: Place| role(place, 0, place_name(place).map_or_else(|| stem.to_owned(), str::to_owned));
    let Some(function) = file.image.file_function.as_ref() else {
        return named(if file.excellon { Place::Drill } else { from_extension(&file.name) });
    };
    let back = function.brd_layer_side().eq_ignore_ascii_case("Bot");
    let sided = |front: Place, back_place: Place| if back { back_place } else { front };
    let other = |front: &str, back_name: &str| role(Place::Other, 0, if back { back_name } else { front }.to_owned());
    match function.file_type().to_ascii_lowercase().as_str() {
        "copper" if function.brd_layer_side().eq_ignore_ascii_case("Inr") => {
            let layer = layer_number(function.layer_id());
            role(Place::InnerCopper, layer, format!("In{}.Cu", layer - 1))
        }
        "copper" => named(sided(Place::TopCopper, Place::BottomCopper)),
        "soldermask" => named(sided(Place::TopMask, Place::BottomMask)),
        "legend" => named(sided(Place::TopSilkscreen, Place::BottomSilkscreen)),
        "paste" => named(sided(Place::TopPaste, Place::BottomPaste)),
        "profile" => named(Place::Outline),
        "plated" | "nonplated" | "mixedplating" => {
            let name = match function.lp_type().to_ascii_lowercase().as_str() {
                "pth" => "Drill PTH",
                "npth" => "Drill NPTH",
                "blind" => "Drill, blind",
                "buried" => "Drill, buried",
                _ if function.file_type().eq_ignore_ascii_case("nonplated") => "Drill NPTH",
                _ => "Drill",
            };
            role(Place::Drill, 0, name.to_owned())
        }
        "glue" => other("F.Adhesive", "B.Adhesive"),
        "assemblydrawing" => other("F.Fab", "B.Fab"),
        _ if file.excellon => named(Place::Drill),
        _ => named(Place::Other),
    }
}
