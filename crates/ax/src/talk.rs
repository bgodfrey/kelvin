use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Talk {
    New,
    #[default]
    Some,
    Expert,
}

const NEW: &str = "The person is new to electronics and quick to learn. Talk as a good engineer talks to a smart friend. Keep the real numbers and names, and say in the same sentence what they mean for the thing being built. Settle routine details yourself and say what you settled. Ask when the answer changes how they use it, what it can do, its size, cost or safety. Do not ask what they cannot judge or what their words already settle.";
const SOME: &str = "The person has built a few boards. Use common terms and explain a rarer one in half a sentence. Settle routine details yourself. Ask when a choice changes what the board does, costs or needs from them.";
const EXPERT: &str = "The person designs electronics. Raise architecture, interfaces, margins and trade-offs before you settle them, with numbers, conditions and sources. Skip the basics.";
const ALL: &str = "Ask one question at a time. Say why it matters, give each choice its effect and mark the one you advise. If their words show they know more or less than this, follow their words. This changes how you talk and what you ask, never how carefully you design and check.";

impl Talk {
    pub fn prompt(self) -> String {
        let level = match self {
            Talk::New => NEW,
            Talk::Some => SOME,
            Talk::Expert => EXPERT,
        };
        format!("{level} {ALL}")
    }
}
