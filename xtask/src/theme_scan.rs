use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use crate::source_tree::{report, worktree_root};

const FONTS: &[&[u8]] = &[
    include_bytes!("../../crates/app/assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../../crates/app/assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../../crates/app/assets/fonts/Inter-SemiBold.ttf"),
];

const GRID_BUDGET: &str = include_str!("../../crates/app/src/theme/grid_budget.txt");
const FRAME_TOUCH_BUDGET: &str = include_str!("../../crates/app/src/theme/frame_touch_budget.txt");
const HAND_BUILT_DIALOG_FRAMES: usize = 2;
const AD_HOC_DECIMALS: &str = include_str!("../checks/ad-hoc-decimals.txt");
const PATH_TEXT_BUDGET: usize = 4;

pub fn run() -> ExitCode {
    let root = worktree_root().join("crates/app/src");
    let mut app = Vec::new();
    read_sources(&root, &root, &mut app);
    let files: Vec<&Source> = app.iter().filter(|file| file.is_checked()).collect();
    let mut problems: Vec<String> = Vec::new();
    zero_faults(&files, literals, "use a token of crate::theme", &mut problems);
    for (check, most, fix) in [
        (hand_built_colours as fn(&str) -> Vec<&'static str>, 21, "use a token of crate::theme, or crate::theme::srgb for a design's own colour"),
        (pure_colours, 2, "use a token of crate::theme"),
        (spacing_literals, 2349, "use a token of crate::theme::space"),
    ] {
        let found = faults(&files, check, fix);
        if found.len() > most {
            problems.push(format!("{} now, {most} allowed; the last ones:\n{}", found.len(), found.iter().rev().take(5).cloned().collect::<Vec<_>>().join("\n")));
        }
    }
    zero_faults(&files, button_faults, "use shell::chrome::Weight", &mut problems);
    zero_faults(&files, ellipsis_faults, "write the ellipsis character", &mut problems);
    zero_faults(&files, dialog_faults, "use space::DIALOG_HEADER_H or space::DIALOG_FOOTER_H", &mut problems);
    dialog_frame_faults(&files, &mut problems);
    zero_faults(&files, disabled_opacity_faults, "use shell::chrome::disabled_with: the ink at 45 percent, with no fill", &mut problems);
    muted_value_faults(&files, &mut problems);
    bare_truncate_faults(&files, &mut problems);
    path_text_faults(&files, &mut problems);
    listed_faults(&files, ad_hoc_decimal, AD_HOC_DECIMALS, "ad_hoc_decimals", "format a length or angle with shell::model field_length, length_text or angle_text", &mut problems);
    listed_faults(&files, raw_net_display, "", "raw_net_display", "show a net name with shell::net_name::display_net", &mut problems);
    glyph_faults(&files, &mut problems);
    zero_faults(&files, motion_faults, "use a token of crate::theme::motion", &mut problems);
    motion_literal_faults(&app, &mut problems);
    hover_faults(&files, &mut problems);
    text_input_faults(&files, &mut problems);
    tab_faults(&files, &mut problems);
    scroll_no_fade_faults(&files, &mut problems);
    grid_budget_faults(&files, &mut problems);
    frame_touch_faults(&files, &mut problems);
    report("theme-check", &problems, "")
}

fn zero_faults(files: &[&Source], check: fn(&str) -> Vec<&'static str>, fix: &str, problems: &mut Vec<String>) {
    problems.extend(faults(files, check, fix));
}

struct Source {
    name: String,
    text: String,
    code: String,
}

impl Source {
    fn is_checked(&self) -> bool {
        let (folder, file) = self.name.rsplit_once('/').unwrap_or(("", &self.name));
        !folder.split('/').any(|part| matches!(part, "theme" | "tests" | "bin")) && file != "tests.rs" && !file.ends_with("_tests.rs")
    }

    fn place(&self, at: usize) -> String {
        format!("{}:{}", self.name, self.code[..at].matches('\n').count() + 1)
    }
}

fn read_sources(root: &Path, dir: &Path, out: &mut Vec<Source>) {
    for entry in std::fs::read_dir(dir).expect("the source folder reads") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            read_sources(root, &path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let name = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            let text = std::fs::read_to_string(&path).expect("a source file reads");
            out.push(Source { name, code: code_outside_tests(&text), text });
        }
    }
}

fn starts_number(rest: &str) -> bool {
    rest.trim_start().starts_with(|c: char| c.is_ascii_digit() || c == '.' || c == '-')
}

fn literals(line: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    for (call, kind) in [(".press_scale(", "press scale"), (".radius(", "radius"), ("oklch(", "colour"), ("oklcha(", "colour"), ("Color::rgb(", "colour"), ("Color::rgba(", "colour"), ("Color::from_rgb(", "colour")] {
        let mut from = 0;
        while let Some(at) = line[from..].find(call) {
            let end = from + at + call.len();
            if starts_number(&line[end..]) {
                found.push(kind);
            }
            from = end;
        }
    }
    if line.contains("TextStyle::new(") || line.contains("TextStyle {") {
        found.push("type size");
    }
    found
}

fn button_faults(line: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = line[from..].find("ButtonVariant::") {
        let end = from + at + "ButtonVariant::".len();
        let name: String = line[end..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        if !matches!(name.as_str(), "Submit" | "Neutral" | "Ghost" | "Danger" | "Loading") {
            found.push("button variant outside the three weights");
        }
        from = end;
    }
    if line.contains("ControlSize::Small") || line.contains("ControlSize::Mini") {
        found.push("control under 24 px");
    }
    found
}

fn dialog_faults(line: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    for name in ["const HEADER_H: f32 = ", "const FOOTER_H: f32 = "] {
        if line.trim_start().starts_with(name) && !line.contains("space::DIALOG_") {
            found.push("dialog bar height");
        }
    }
    found
}

fn dialog_frame_faults(files: &[&Source], problems: &mut Vec<String>) {
    let found: Vec<String> = files
        .iter()
        .filter(|file| file.name != "shell/dialog_shell.rs")
        .filter(|file| {
            let has = |call: &str| outside_tests(&file.text).any(|(_, line)| line.contains(call));
            has(".fill(c.scrim)") && has(".modal_tx(")
        })
        .map(|file| file.name.clone())
        .collect();
    if found.len() > HAND_BUILT_DIALOG_FRAMES {
        problems.push(format!("{} hand-built dialog frames, {HAND_BUILT_DIALOG_FRAMES} allowed: draw a new dialog with shell::dialog_shell::dialog\n{}", found.len(), found.join("\n")));
    } else if found.len() < HAND_BUILT_DIALOG_FRAMES {
        problems.push(format!("{} hand-built dialog frames, {HAND_BUILT_DIALOG_FRAMES} in the budget: lower it", found.len()));
    }
}

fn bare_truncate_faults(files: &[&Source], problems: &mut Vec<String>) {
    let mut found = Vec::new();
    for file in files {
        for (no, line) in outside_tests(&file.text) {
            if file.name == "shell/chrome.rs" && line.trim_start().starts_with("Cut::") && line.contains("=> label.") {
                continue;
            }
            for call in [".truncate()", ".truncate_middle()", ".truncate_head()"] {
                for (at, _) in line.match_indices(call) {
                    let rest = &line[at + call.len()..];
                    if !rest.starts_with(".help_when_truncated(") && !rest.starts_with(".a11y_hidden()") {
                        found.push(format!("{}:{no}: a truncate with no tooltip; use shell::chrome::cut", file.name));
                    }
                }
            }
        }
    }
    println!("bare_truncate: {}", found.len());
    problems.extend(found);
}

fn ad_hoc_decimal(line: &str) -> bool {
    line.match_indices(":.").any(|(at, _)| {
        line[at + 2..].starts_with(|c: char| c.is_ascii_digit())
            && line[..at].rsplit_once('{').is_some_and(|(_, field)| !field.contains('}'))
    })
}

fn raw_net_display(line: &str) -> bool {
    const NAMES: &[&str] = &["net", "net_name", "net.name", "net.net_name", "row_of.net", "failure.net", "sel.reference", "highlight.net", "sheet_net", "facts.net"];
    ["text(", "cell("].iter().any(|call| line.match_indices(*call).any(|(at, _)| {
        if line[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
            return false;
        }
        let arg = line[at + call.len()..].trim_start().trim_start_matches('&');
        let name = arg.split([')', ',', ' ']).next().unwrap_or_default();
        let name = name.split_once('(').map_or(name, |(method, _)| method.rsplit_once('.').map_or(method, |(receiver, _)| receiver));
        NAMES.contains(&name) || (arg.starts_with("format!(") && !arg.contains("display_net(")
            && (arg.contains("{net}") || arg.contains("{net_name}") || NAMES[2..].iter().any(|name| arg.contains(*name))))
    }))
}

fn listed_faults(files: &[&Source], check: fn(&str) -> bool, list: &str, label: &str, fix: &str, problems: &mut Vec<String>) {
    let allowed: std::collections::BTreeSet<&str> = list.lines().filter(|line| !line.is_empty()).collect();
    let mut found: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for file in files {
        for (_, line) in outside_tests(&file.text) {
            if check(line) {
                found.insert(format!("{}|{}", file.name, line.trim()));
            }
        }
    }
    println!("{label}: {} now, {} in the list", found.len(), allowed.len());
    let new: Vec<&String> = found.iter().filter(|entry| !allowed.contains(entry.as_str())).collect();
    if !new.is_empty() {
        problems.push(format!("{} places {label} allows no new one; {fix}:\n{}", new.len(), new.iter().map(|entry| entry.to_string()).collect::<Vec<_>>().join("\n")));
    }
    let stale: Vec<&&str> = allowed.iter().filter(|entry| !found.contains(**entry)).collect();
    if !stale.is_empty() {
        problems.push(format!("{} stale {label} entries; remove them from xtask/checks:\n{}", stale.len(), stale.iter().map(|entry| entry.to_string()).collect::<Vec<_>>().join("\n")));
    }
}

fn path_texts(line: &str) -> Vec<&'static str> {
    if line.contains("shown(") || !(line.contains(".display()") || line.contains(".to_string_lossy()")) {
        return Vec::new();
    }
    let mut from = 0;
    while let Some(at) = line[from..].find("text(") {
        let start = from + at;
        let before = line.as_bytes().get(start.wrapping_sub(1)).copied();
        if start == 0 || before.is_some_and(|byte| !byte.is_ascii_alphanumeric() && byte != b'_') {
            return vec!["a path in a text label"];
        }
        from = start + "text(".len();
    }
    Vec::new()
}

fn path_text_faults(files: &[&Source], problems: &mut Vec<String>) {
    let found = faults(files, path_texts, "use shell::home::shown");
    println!("path_text: {} now, {PATH_TEXT_BUDGET} in the budget", found.len());
    if found.len() > PATH_TEXT_BUDGET {
        problems.push(format!("{} paths in text labels, {PATH_TEXT_BUDGET} allowed; the last ones:\n{}", found.len(), found.iter().rev().take(5).cloned().collect::<Vec<_>>().join("\n")));
    } else if found.len() < PATH_TEXT_BUDGET {
        problems.push(format!("{} paths in text labels, {PATH_TEXT_BUDGET} in the budget: lower it", found.len()));
    }
}

fn code_outside_tests(text: &str) -> String {
    let mut lines = vec![""; text.lines().count()];
    for (no, line) in outside_tests(text) {
        lines[no] = line;
    }
    lines.join("\n")
}

fn outside_tests(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut lines = text.lines().enumerate().peekable();
    std::iter::from_fn(move || loop {
        let (no, line) = lines.next()?;
        let opens = line.trim_start().starts_with("#[cfg(test)]") && lines.peek().is_some_and(|(_, next)| next.trim_end().ends_with('{'));
        if !opens {
            return Some((no, line));
        }
        let close = format!("{}}}", &line[..line.len() - line.trim_start().len()]);
        lines.find(|(_, line)| *line == close);
    })
}

fn faults(files: &[&Source], check: fn(&str) -> Vec<&'static str>, fix: &str) -> Vec<String> {
    let mut found = Vec::new();
    for file in files {
        for (no, line) in outside_tests(&file.text) {
            for kind in check(line) {
                found.push(format!("{}:{}: {kind}; {fix}", file.name, no + 1));
            }
        }
    }
    found
}

fn hand_built_colours(line: &str) -> Vec<&'static str> {
    line.match_indices("Color { r").map(|_| "hand-built colour").collect()
}

fn pure_colours(line: &str) -> Vec<&'static str> {
    ["Color::WHITE", "Color::BLACK"].iter().flat_map(|name| line.match_indices(name)).map(|_| "pure white or black").collect()
}

fn spacing_literals(line: &str) -> Vec<&'static str> {
    [".px(", ".py(", ".pt(", ".pb(", ".pl(", ".pr(", ".gap(", ".m(", ".mx(", ".my(", ".mt(", ".mb(", ".ml(", ".mr(", ".padding("]
        .iter()
        .flat_map(|call| line.match_indices(call).filter(|(at, call)| starts_number(&line[at + call.len()..])))
        .map(|_| "spacing literal")
        .collect()
}

fn ellipsis_faults(line: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    for call in ["Button::new(\"", "Button { label: \"", "button(\""] {
        if let Some(at) = line.find(call) {
            let rest = &line[at + call.len()..];
            if rest.split('"').next().is_some_and(|label| label.contains("...")) {
                found.push("three dots in a button label");
            }
        }
    }
    found
}

fn be16(b: &[u8], at: usize) -> u32 {
    u32::from(u16::from_be_bytes([b[at], b[at + 1]]))
}

fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn covers(font: &[u8], ch: char) -> bool {
    let code = ch as u32;
    let tables = be16(font, 4) as usize;
    let Some(cmap) = (0..tables).map(|i| 12 + 16 * i).find(|&r| &font[r..r + 4] == b"cmap").map(|r| be32(font, r + 8) as usize) else { return false };
    let mut best = None;
    for i in 0..be16(font, cmap + 2) as usize {
        let r = cmap + 4 + 8 * i;
        let at = cmap + be32(font, r + 4) as usize;
        match (be16(font, r), be16(font, r + 2), be16(font, at)) {
            (3, 10, 12) | (0, 4, 12) => best = Some(at),
            (3, 1, 4) | (0, 3, 4) if best.is_none() => best = Some(at),
            _ => {}
        }
    }
    let Some(sub) = best else { return false };
    if be16(font, sub) == 12 {
        return (0..be32(font, sub + 12) as usize).map(|g| sub + 16 + 12 * g).any(|g| be32(font, g) <= code && code <= be32(font, g + 4) && (be32(font, g + 8) + code - be32(font, g)) != 0);
    }
    let segs = be16(font, sub + 6) as usize / 2;
    let (ends, starts, deltas, ranges) = (sub + 14, sub + 16 + 2 * segs, sub + 16 + 4 * segs, sub + 16 + 6 * segs);
    (0..segs).any(|i| {
        let (start, end) = (be16(font, starts + 2 * i), be16(font, ends + 2 * i));
        if code < start || code > end || end == 0xFFFF && code == 0xFFFF {
            return false;
        }
        let offset = be16(font, ranges + 2 * i) as usize;
        let glyph = if offset == 0 { code + be16(font, deltas + 2 * i) } else { be16(font, ranges + 2 * i + offset + 2 * (code - start) as usize) };
        glyph & 0xFFFF != 0
    })
}

fn characters(text: &str) -> Vec<char> {
    let mut found: Vec<char> = text.chars().filter(|c| !c.is_ascii()).collect();
    let mut from = 0;
    while let Some(at) = text[from..].find("\\u{") {
        let start = from + at + 3;
        let end = text[start..].find('}').map_or(start, |e| start + e);
        found.extend(u32::from_str_radix(&text[start..end], 16).ok().and_then(char::from_u32));
        from = end;
    }
    found
}

fn glyph_faults(files: &[&Source], problems: &mut Vec<String>) {
    if !(covers(FONTS[0], 'Ω') && !covers(FONTS[0], '\u{25be}')) {
        problems.push("the cmap reader finds a present glyph and misses an absent one".to_string());
    }
    let mut found = Vec::new();
    for file in files {
        for ch in characters(&file.text) {
            if !ch.is_control() && !FONTS.iter().all(|font| covers(font, ch)) {
                found.push(format!("{}: U+{:04X} {ch} has no glyph in Inter", file.name, ch as u32));
            }
        }
    }
    found.dedup();
    problems.extend(found);
}

fn motion_faults(line: &str) -> Vec<&'static str> {
    ["Spring::new(", "Spring::smooth(", "Spring::snappy(", "Curve::tween(", "Easing::"].iter().filter(|call| line.contains(**call)).map(|_| "motion literal").collect()
}

const MOTION_LITERAL_BUDGET: usize = 0;

fn motion_literal_faults(files: &[Source], problems: &mut Vec<String>) {
    let mut hits: Vec<String> = Vec::new();
    let mut total = 0usize;
    for file in files {
        if file.name == "theme/motion.rs" {
            continue;
        }
        let n = file.text.matches("Spring::new(").count() + file.text.matches("Curve::tween(").count();
        if n > 0 {
            total += n;
            hits.push(format!("{}: {n}", file.name));
        }
    }
    if total > MOTION_LITERAL_BUDGET {
        problems.push(format!("{total} motion literals, {MOTION_LITERAL_BUDGET} allowed; use a token of crate::theme::motion:\n{}", hits.join("\n")));
    }
}

fn chain_around(text: &str, at: usize) -> &str {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    let mut start = at;
    while start > 0 {
        match bytes[start - 1] {
            b')' | b']' | b'}' => depth += 1,
            b'(' | b'[' | b'{' => {
                depth -= 1;
                if depth < 0 {
                    break;
                }
            }
            b';' | b',' if depth == 0 => break,
            _ => {}
        }
        start -= 1;
    }
    depth = 0;
    let mut end = at;
    while end < bytes.len() {
        match bytes[end] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth < 0 {
                    break;
                }
            }
            b';' | b',' if depth == 0 => break,
            _ => {}
        }
        end += 1;
    }
    &text[start..end]
}

fn presses_at_top_level(chain: &str) -> bool {
    let mut depth = 0i32;
    for (i, ch) in chain.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '.' if depth == 0 && chain[i..].starts_with(".press(") => return true,
            _ => {}
        }
    }
    false
}

fn disabled_opacity_faults(line: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = line[from..].find(".opacity(") {
        let rest = line[from + at + ".opacity(".len()..].trim_start();
        let number: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        if number.parse::<f32>().is_ok_and(|value| value < 0.6) {
            found.push("a control dimmed by a literal opacity under 0.6");
        }
        from += at + ".opacity(".len();
    }
    found
}

const MUTED_VALUE_BUDGET: usize = 38;

fn text_shows_a_number(chain: &str) -> bool {
    let Some(at) = chain.find("text(") else { return false };
    let rest = &chain[at..];
    let mut depth = 0i32;
    for (i, ch) in rest.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return rest[..i].contains(".to_string()");
                }
            }
            _ => {}
        }
    }
    false
}

fn muted_value_faults(files: &[&Source], problems: &mut Vec<String>) {
    let mut hits: Vec<String> = Vec::new();
    for file in files {
        let code = &file.code;
        for (at, _) in code.match_indices("ink_muted") {
            let Some(start) = code[..at].rfind(".color(") else { continue };
            if code[start..at].contains(';') {
                continue;
            }
            let mut depth = 0i32;
            let mut inside = false;
            for (i, ch) in code[start..].char_indices() {
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                if start + i == at {
                    inside = depth >= 1;
                }
            }
            if !inside {
                continue;
            }
            let chain = chain_around(code, start);
            if chain.contains("text(format!") || text_shows_a_number(chain) {
                hits.push(format!("{}: a value, count or result in ink_muted; values are full ink", file.place(at)));
            }
        }
    }
    if hits.len() > MUTED_VALUE_BUDGET {
        problems.push(format!("{} values in ink_muted, {MUTED_VALUE_BUDGET} allowed; the last ones:\n{}", hits.len(), hits.iter().rev().take(5).cloned().collect::<Vec<_>>().join("\n")));
    }
}

fn hover_faults(files: &[&Source], problems: &mut Vec<String>) {
    for file in files {
        let code = &file.code;
        for (at, _) in code.match_indices(".hover(") {
            if !presses_at_top_level(chain_around(code, at)) {
                problems.push(format!("{}: a hover overlay with no press overlay; add .press(c.pressed)", file.place(at)));
            }
        }
    }
}

fn text_input_faults(files: &[&Source], problems: &mut Vec<String>) {
    for file in files {
        let code = &file.code;
        for (at, _) in code.match_indices("text_input(&") {
            let statement = &code[at..code[at..].find(';').map_or(code.len(), |end| at + end)];
            if !statement.contains(".color(") {
                problems.push(format!("{}: a text input with no ink, which draws white; add .color(c.ink)", file.place(at)));
            }
        }
    }
}

fn tab_faults(files: &[&Source], problems: &mut Vec<String>) {
    for file in files {
        let code = &file.code;
        for (at, _) in code.match_indices(".role(\"tab\")") {
            if !chain_around(code, at).contains("tx.instant()") {
                problems.push(format!("{}: a tab whose page fades over the page before it; press with on_press_tx and tx.instant()", file.place(at)));
            }
        }
    }
}

fn off_grid_spacing(line: &str) -> Vec<&'static str> {
    [".px(", ".py(", ".pt(", ".pb(", ".pl(", ".pr(", ".gap(", ".m(", ".mx(", ".my(", ".mt(", ".mb(", ".ml(", ".mr(", ".padding("]
        .iter()
        .flat_map(|call| {
            line.match_indices(call).filter_map(move |(at, call)| {
                let number: String = line[at + call.len()..].trim_start().chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                number.parse::<f32>().ok().filter(|value| value % 4.0 != 0.0).map(|_| "spacing literal off the 4 px grid")
            })
        })
        .collect()
}

fn grid_budget_faults(files: &[&Source], problems: &mut Vec<String>) {
    let mut counted = BTreeMap::<String, usize>::new();
    for fault in faults(files, off_grid_spacing, "use a step of crate::theme::step") {
        let file = fault.split(':').next().unwrap_or_default().replace('\\', "/");
        *counted.entry(file).or_default() += 1;
    }
    let budget: BTreeMap<&str, usize> = GRID_BUDGET.lines().filter_map(|line| line.split_once('\t')).map(|(file, count)| (file, count.parse().expect("a count"))).collect();
    let table: String = counted.iter().map(|(file, count)| format!("{file}\t{count}\n")).collect();
    let mut found = Vec::new();
    for (file, count) in &counted {
        match budget.get(file.as_str()) {
            Some(allowed) if count == allowed => {}
            Some(allowed) if count < allowed => found.push(format!("{file}: {count} off the grid, {allowed} in the budget: lower it")),
            Some(allowed) => found.push(format!("{file}: {count} off the grid, only {allowed} allowed")),
            None => found.push(format!("{file}: {count} off the grid, none allowed")),
        }
    }
    for (file, allowed) in &budget {
        if !counted.contains_key(*file) {
            found.push(format!("{file}: none off the grid, {allowed} in the budget: remove its line"));
        }
    }
    if !found.is_empty() {
        problems.push(format!("{}\nthe budget as it stands now (theme/grid_budget.txt):\n{table}", found.join("\n")));
    }
}

fn frame_touches(line: &str) -> Vec<&'static str> {
    const KINDS: [(&str, &[&str]); 5] = [
        ("file", &["std::fs::", "File::open(", "File::create(", "atomic_file::"]),
        ("process", &["Command::new("]),
        ("wait", &[".join()", ".recv()", ".lock()"]),
        ("settings", &["HistoryConfig::load(", "AutoBackup::load(", "load_from_file("]),
        ("whole design", &["engine_apply(", "engine_apply_all(", ".apply_batch(", ".query("]),
    ];
    KINDS.iter().flat_map(|(kind, patterns)| patterns.iter().flat_map(move |pattern| line.match_indices(pattern).map(move |_| *kind))).collect()
}

fn frame_touch_faults(files: &[&Source], problems: &mut Vec<String>) {
    let mut counted = BTreeMap::<(String, &str), usize>::new();
    for fault in faults(files, frame_touches, "") {
        let (place, rest) = fault.split_once(": ").unwrap_or_default();
        let kind = rest.trim_end_matches("; ");
        let kind = ["file", "process", "wait", "settings", "whole design"].into_iter().find(|known| *known == kind).expect("a known kind");
        *counted.entry((place.split(':').next().unwrap_or_default().replace('\\', "/"), kind)).or_default() += 1;
    }
    let budget: BTreeMap<(&str, &str), usize> = FRAME_TOUCH_BUDGET
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            Some(((parts.next()?, parts.next()?), parts.next()?.parse().expect("a count")))
        })
        .collect();
    let table: String = counted.iter().map(|((file, kind), count)| format!("{file}\t{kind}\t{count}\n")).collect();
    let mut found = Vec::new();
    for ((file, kind), count) in &counted {
        match budget.get(&(file.as_str(), *kind)) {
            Some(allowed) if count == allowed => {}
            Some(allowed) if count < allowed => found.push(format!("{file}: {count} places of kind '{kind}', {allowed} in the budget: lower it")),
            Some(allowed) => found.push(format!("{file}: {count} places of kind '{kind}', only {allowed} allowed: a new one must run off the frame thread; if it does, raise the budget")),
            None => found.push(format!("{file}: {count} places of kind '{kind}', none allowed: run it off the frame thread; if it already does, add it to the budget")),
        }
    }
    for (file, kind) in budget.keys() {
        if !counted.contains_key(&(file.to_string(), *kind)) {
            found.push(format!("{file}: no place of kind '{kind}' left: remove its line from the budget"));
        }
    }
    if !found.is_empty() {
        problems.push(format!("{}\nthe budget as it stands now (theme/frame_touch_budget.txt):\n{table}", found.join("\n")));
    }
}

fn scroll_no_fade_faults(files: &[&Source], problems: &mut Vec<String>) {
    for file in files {
        if file.name == "shell/chrome.rs" {
            continue;
        }
        let code = &file.code;
        for (at, _) in code.match_indices(".scroll(").chain(code.match_indices(".scroll_x(")).chain(code.match_indices(".scroll_xy(")) {
            if !chain_around(code, at).contains(".scroll_edge_fade(") {
                problems.push(format!("{}: a scroll region with no edge fade; wrap it with shell::chrome::scrolled", file.place(at)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_after_a_test_module_is_still_checked() {
        let source = "a\n#[cfg(test)]\nmod tests {\n    b\n}\nc\nmod m {\n    #[cfg(test)]\n    fn t() {\n        d\n    }\n    e\n}";
        let seen: Vec<&str> = outside_tests(source).map(|(_, line)| line.trim()).collect();
        assert_eq!(seen, ["a", "c", "mod m {", "e", "}"]);
    }
}

