use std::path::PathBuf;

use kelvin_api::nng::Callback;
use kelvin_engine::kiid::Kiid;
use rune::{Tx, Waker};

use crate::shell::State;

pub fn arguments() -> Vec<String> {
    std::env::args().collect()
}

pub fn on() -> bool {
    false
}

pub fn token() -> String {
    Kiid::random().to_string()
}

pub fn socket() -> Option<PathBuf> {
    None
}

pub fn start() {}

pub fn serving(_: &str) {}

pub fn not_serving(_: &std::io::Error) {}

pub fn wakes(_: Option<&Waker>) -> bool {
    false
}

pub fn answer_first(api: Box<Callback>) -> Box<Callback> {
    api
}

pub fn dress(_: &mut State) {}

pub fn reload(_: &mut State) -> bool {
    false
}

pub fn drawn(_: &State) {}

pub fn poll(_: &mut State, _: f64, _: &mut Tx) -> bool {
    false
}
