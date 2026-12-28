use rune::Icon;

macro_rules! glyph {
    ($id:ident, $name:literal, $body:literal) => {
        pub static $id: Icon = Icon {
            name: $name,
            view: 16.0,
            body: concat!(
                r#"<g fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round">"#,
                $body,
                "</g>"
            ),
        };
    };
}

glyph!(SEND, "kelvin-agent-send", r#"<path d="M8 12.5V3.75M4.5 7.25L8 3.75L11.5 7.25"/>"#);
glyph!(HISTORY, "kelvin-agent-history", r#"<circle cx="8" cy="8" r="5.5"/><path d="M8 5V8.25L10 9.5"/>"#);
glyph!(ACCESS, "kelvin-agent-access", r#"<path d="M8 2.5L12.5 4.2V7.6C12.5 10.2 10.7 12.2 8 13.5C5.3 12.2 3.5 10.2 3.5 7.6V4.2Z"/>"#);
glyph!(CHAT, "kelvin-agent-chat", r#"<rect x="1.5" y="2.5" width="13" height="11" rx="2"/><path d="M9 2.5v11"/>"#);
glyph!(FLOAT, "kelvin-agent-float", r#"<rect x="1.5" y="2.5" width="13" height="11" rx="2"/><path d="M5 10.5h6"/>"#);
glyph!(TASKS, "kelvin-agent-tasks", r#"<rect x="2" y="2.5" width="12" height="11" rx="2"/><path d="M5 2.5v4.8l3 3h6M14 5.5h-3.6L8 8"/><circle cx="5" cy="10.6" r=".8" fill="currentColor" stroke="none"/>"#);
