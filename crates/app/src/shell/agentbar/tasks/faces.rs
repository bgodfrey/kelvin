use rune::{El, Icon, icon};
use serde::{Deserialize, Serialize};

use crate::theme::marks;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::shell) enum Bot {
    #[default]
    Assistant,
    Projects,
    Schematic,
    Parts,
    Layout,
    Reviewer,
    Case,
    Firmware,
    Custom([u8; 16]),
}

macro_rules! face {
    ($id:ident, $name:literal, $board:literal, $silk:literal) => {
        static $id: (Icon, Icon) = (
            Icon { name: concat!("kelvin-bot-", $name), view: 32.0, body: concat!(r#"<g fill="currentColor">"#, $board, "</g>") },
            Icon { name: concat!("kelvin-bot-silk-", $name), view: 32.0, body: concat!(r#"<g fill="none" stroke="currentColor" stroke-width="2.15" stroke-linecap="round" stroke-linejoin="round">"#, $silk, "</g>") },
        );
    };
}

face!(PROJECTS, "projects",
    r#"<path d="M2 9Q2 3 8 3H19Q21 3 22.5 4.5L28.5 10.5Q30 12 30 14V23Q30 29 24 29H8Q2 29 2 23Z"/>"#,
    r#"<circle cx="10" cy="11" r="2.1"/><circle cx="22" cy="21" r="2.1"/><path d="M12 11H14.5L18 14.5V18L20.5 20M8 19V22H11"/>"#);
face!(SCHEMATIC, "schematic",
    r#"<circle cx="16" cy="16" r="14.5"/>"#,
    r#"<path d="M6 16H13M19 16H26M13 10V22M19 10V22"/>"#);
face!(PARTS, "parts",
    r#"<rect x="5" y="4.5" width="22" height="23" rx="4"/><path d="M3 9H29M3 16H29M3 23H29" stroke="currentColor" stroke-width="4" stroke-linecap="round"/>"#,
    r#"<rect x="10.5" y="10" width="11" height="12" rx="1.8"/><path d="M14 13.6H14.1"/>"#);
face!(LAYOUT, "layout",
    r#"<path d="M1.5 15.5Q1.5 13 3 11.5L11.5 3Q13 1.5 15.5 1.5H24Q30.5 1.5 30.5 8V16.5Q30.5 19 29 20.5L20.5 29Q19 30.5 16.5 30.5H8Q1.5 30.5 1.5 24Z"/>"#,
    r#"<circle cx="9" cy="21.5" r="2.2"/><circle cx="23" cy="10.5" r="2.2"/><path d="M11.2 21.5H14L18 17.5V12.5L20 10.5H20.8M7 15H10L15 10V7"/>"#);
face!(REVIEWER, "reviewer",
    r#"<path d="M12.5 2H19.5Q22 2 23.5 3.5L28.5 8.5Q30 10 30 12.5V19.5Q30 22 28.5 23.5L23.5 28.5Q22 30 19.5 30H12.5Q10 30 8.5 28.5L3.5 23.5Q2 22 2 19.5V12.5Q2 10 3.5 8.5L8.5 3.5Q10 2 12.5 2Z"/>"#,
    r#"<path d="M6 17H10L13 10L17 22L20 15H26"/>"#);
face!(CASE, "case",
    r#"<path d="M13.5 1.8Q16 .3 18.5 1.8L27 6.7Q29.5 8.1 29.5 11V21Q29.5 23.9 27 25.3L18.5 30.2Q16 31.7 13.5 30.2L5 25.3Q2.5 23.9 2.5 21V11Q2.5 8.1 5 6.7Z"/>"#,
    r#"<path d="M7.5 11.5L16 16.5L24.5 11.5M16 16.5V25M12 9L20.5 14"/>"#);
face!(FIRMWARE, "firmware",
    r#"<rect x="1" y="4" width="30" height="24" rx="8"/>"#,
    r#"<path d="M8 11.5L13 16L8 20.5M17 20.5H23"/>"#);

face!(CUSTOM, "custom",
    r#"<path d="M10 2H22L30 10V22L22 30H10L2 22V10Z"/>"#,
    r#"<circle cx="10.5" cy="11" r="2.5"/><circle cx="21.5" cy="21" r="2.5"/><path d="M13 11H17L21.5 15.5V18.5M10.5 16V21H15"/>"#);

impl Bot {
    pub(in crate::shell::agentbar) const STOCK: [Bot; 7] = [Self::Projects, Self::Schematic, Self::Parts, Self::Layout, Self::Reviewer, Self::Case, Self::Firmware];

    pub(in crate::shell::agentbar) fn name(self) -> &'static str {
        match self {
            Self::Assistant => "Kelvin",
            Self::Projects => "Projects",
            Self::Schematic => "Schematic",
            Self::Parts => "Parts",
            Self::Layout => "Layout",
            Self::Reviewer => "Reviewer",
            Self::Case => "Case",
            Self::Firmware => "Firmware",
            Self::Custom(_) => "Custom bot",
        }
    }

    pub(in crate::shell::agentbar) fn job(self) -> &'static str {
        match self {
            Self::Assistant => "Ask about the open design",
            Self::Projects => "Plan a board from an idea",
            Self::Schematic => "Draw and connect the circuit",
            Self::Parts => "Find parts, prices and stock",
            Self::Layout => "Place parts and route the board",
            Self::Reviewer => "Get a second opinion",
            Self::Case => "Design a case around the board",
            Self::Firmware => "Write the first hardware test",
            Self::Custom(_) => "Your own bot",
        }
    }

    pub(in crate::shell) fn face(self, size: f32) -> El {
        let (mark, index) = match self {
            Self::Projects | Self::Assistant => (&PROJECTS, 0),
            Self::Schematic => (&SCHEMATIC, 1),
            Self::Parts => (&PARTS, 2),
            Self::Layout => (&LAYOUT, 3),
            Self::Reviewer => (&REVIEWER, 4),
            Self::Case => (&CASE, 5),
            Self::Firmware => (&FIRMWARE, 6),
            Self::Custom(id) => (&CUSTOM, usize::from(id[0]) % 7),
        };
        rune::el().size(size, size).a11y_hidden()
            .child(icon(&mark.0, size).color(marks::bot(index)))
            .child(icon(&mark.1, size).color(marks::silkscreen()).absolute(0.0, 0.0))
    }
}
