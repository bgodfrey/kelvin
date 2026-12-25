use std::path::Path;

const BASE_TIME: i64 = 1_700_000_000;
const GITIGNORE: &str = ".history/\n*-backups/\n_autosave-*\nfp-info-cache\n~*.lck\n*.kicad_prl\n";

fn project_stem(design: &Path) -> Result<String, String> {
    let file = super::run::project_file(design).ok_or("the design copy holds no .kicad_pro")?;
    Ok(file
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default())
}

fn commit_at(dir: &Path, message: &str, minute: i64) -> Result<(), String> {
    crate::vcs::git(dir, &["add", "-A"])?;
    crate::vcs::git_with(dir, &["commit", "-q", "-m", message], Some(BASE_TIME + minute * 60)).map(drop)
}

fn block_end(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    let mut at = start;
    while at < bytes.len() {
        let byte = bytes[at];
        if quoted {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                quoted = false;
            }
        } else {
            match byte {
                b'"' => quoted = true,
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(at + 1);
                    }
                }
                _ => {}
            }
        }
        at += 1;
    }
    None
}

fn blocks(text: &str, head: &str) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut from = 0usize;
    while let Some(at) = text[from..].find(head) {
        let start = from + at;
        let after = text[start + head.len()..].chars().next();
        let boundary = after.is_none_or(|next| next.is_whitespace() || next == '"' || next == '(');
        match block_end(text, start) {
            Some(end) if boundary => {
                found.push((start, end));
                from = end;
            }
            Some(end) => from = end,
            None => break,
        }
    }
    found
}

fn shift_at(text: &mut String, within: (usize, usize), dx: f64, dy: f64) -> Result<(), String> {
    let head = text[within.0..within.1]
        .find("(at ")
        .map(|at| within.0 + at)
        .ok_or("no (at ...) in the block")?;
    let mut cursor = head + 4;
    let mut seen = [0.0f64; 2];
    let mut spans = [(0usize, 0usize); 2];
    for slot in 0..2 {
        while cursor < text.len() && text.as_bytes()[cursor] == b' ' {
            cursor += 1;
        }
        let begin = cursor;
        while cursor < text.len() && text.as_bytes()[cursor] != b' ' && text.as_bytes()[cursor] != b')' {
            cursor += 1;
        }
        if begin == cursor {
            return Err("the (at ...) holds no coordinate".to_string());
        }
        seen[slot] = text[begin..cursor]
            .trim()
            .parse()
            .map_err(|_| "the (at ...) coordinate is not a number")?;
        spans[slot] = (begin, cursor);
    }
    let shifted = [format!("{}", seen[0] + dx), format!("{}", seen[1] + dy)];
    text.replace_range(spans[1].0..spans[1].1, &shifted[1]);
    text.replace_range(spans[0].0..spans[0].1, &shifted[0]);
    Ok(())
}

fn move_footprint(text: &mut String, nth: usize, dx: f64) -> Result<(), String> {
    let found = blocks(text, "(footprint");
    let (start, end) = found
        .get(nth)
        .copied()
        .ok_or_else(|| format!("footprint {nth} is missing"))?;
    shift_at(text, (start, end), dx, 0.0)
}

fn move_reference_text(text: &mut String, dx: f64) -> Result<(), String> {
    let found = blocks(text, "(fp_text");
    let (start, end) = found
        .first()
        .copied()
        .ok_or("no footprint text on the board")?;
    shift_at(text, (start, end), dx, 0.0)
}

fn delete_segment(text: &mut String, prefer_inner: bool) -> Result<(), String> {
    let found = blocks(text, "(segment");
    if found.is_empty() {
        return Err("the board holds no track segment".to_string());
    }
    let pick = if prefer_inner {
        found
            .iter()
            .find(|(start, end)| {
                let block = &text[*start..*end];
                block.contains("\"In") || block.contains(".In")
            })
            .copied()
            .unwrap_or(found[0])
    } else {
        found[0]
    };
    let (start, end) = pick;
    let mut end = end;
    if text[end..].starts_with('\n') {
        end += 1;
    }
    text.replace_range(start..end, "");
    Ok(())
}

fn add_via(text: &mut String, dx: f64, dy: f64) -> Result<(), String> {
    let found = blocks(text, "(via");
    let (start, end) = found.first().copied().ok_or("the board holds no via")?;
    let mut copy = text[start..end].to_string();
    if let Some(uuid) = copy.find("(uuid ") {
        let to = block_end(&copy, uuid).ok_or("the via uuid is unbalanced")?;
        copy.replace_range(uuid..to, "");
    }
    let span = (0, copy.len());
    shift_at(&mut copy, span, dx, dy)?;
    text.insert_str(end, &format!("\n{copy}"));
    Ok(())
}

fn rev_value(old: &str, nth: usize) -> String {
    if old == "10k" {
        "12k".to_string()
    } else {
        format!("{old} rev{}", nth + 1)
    }
}

fn change_value(text: &mut String, nth: usize) -> Result<(), String> {
    let head = "(property \"Value\" \"";
    let after = match text.find("(lib_symbols") {
        Some(at) => block_end(text, at).ok_or("lib_symbols is unbalanced")?,
        None => 0,
    };
    let mut from = after;
    let mut count = 0usize;
    while let Some(found) = text[from..].find(head) {
        let at = from + found;
        let value_at = at + head.len();
        let mut closing = None;
        let mut escaped = false;
        for (index, byte) in text[value_at..].bytes().enumerate() {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                closing = Some(index);
                break;
            }
        }
        let closing = closing.ok_or("the symbol value string is unbalanced")?;
        if count == nth {
            let old = &text[value_at..value_at + closing];
            let new = rev_value(&old, nth);
            text.replace_range(value_at..value_at + closing, &new);
            return Ok(());
        }
        count += 1;
        from = value_at + closing + 1;
    }
    Err("no placed symbol value to change".to_string())
}

fn routed_board(text: &str) -> Result<String, String> {
    let mut text = text.to_string();
    move_footprint(&mut text, 0, 3.0)?;
    delete_segment(&mut text, false)?;
    add_via(&mut text, 2.0, 2.0)?;
    Ok(text)
}

fn silkscreen_board(text: &str) -> Result<String, String> {
    let mut text = text.to_string();
    move_reference_text(&mut text, 1.0)?;
    Ok(text)
}

fn dirty_board(text: &str) -> Result<String, String> {
    let mut text = text.to_string();
    move_footprint(&mut text, 1, 2.0)?;
    delete_segment(&mut text, true)?;
    add_via(&mut text, 3.0, 1.0)?;
    Ok(text)
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|error| format!("{}: {error}", path.display()))
}

pub fn apply(design: &Path, scratch: &Path, scene: &str) -> Result<(), String> {
    let stem = project_stem(design)?;
    let board_path = design.join(format!("{stem}.kicad_pcb"));
    let schematic_path = design.join(format!("{stem}.kicad_sch"));
    let board = read(&board_path)?;
    let schematic = read(&schematic_path)?;
    crate::vcs::git(design, &["init", "-q", "-b", "main"])?;
    for (key, value) in [
        ("core.autocrlf", "false"),
        ("user.name", "Scene"),
        ("user.email", "scene@example.com"),
    ] {
        crate::vcs::git(design, &["config", key, value])?;
    }
    let ignore = design.join(".gitignore");
    if !ignore.is_file() {
        write(&ignore, GITIGNORE)?;
    }
    commit_at(design, "Initial design", 0)?;
    let mut routed_schematic = schematic;
    change_value(&mut routed_schematic, 0)?;
    write(&board_path, &routed_board(&board)?)?;
    write(&schematic_path, &routed_schematic)?;
    commit_at(design, "Route the programming header", 60)?;
    let routed = read(&board_path)?;
    write(&board_path, &silkscreen_board(&routed)?)?;
    commit_at(design, "Move the silkscreen", 120)?;
    crate::vcs::git(design, &["branch", "experiment", "HEAD~1"])?;
    let remote = scratch.join("remote.git");
    let remote_text = crate::vcs::path_text(&remote);
    crate::vcs::git(design, &["init", "-q", "--bare", "-b", "main", &remote_text])?;
    let origin = format!("file:///{remote_text}");
    crate::vcs::git(design, &["remote", "add", "origin", &origin])?;
    crate::vcs::git(design, &["push", "-q", "-u", "origin", "main"])?;
    crate::vcs::git(design, &["push", "-q", "origin", "experiment"])?;
    if scene == "vcs-error" {
        let dead = crate::vcs::path_text(&scratch.join("no-such-remote.git"));
        crate::vcs::git(design, &["remote", "set-url", "origin", &dead])?;
    }
    let committed = read(&board_path)?;
    let mut dirty_schematic = read(&schematic_path)?;
    change_value(&mut dirty_schematic, 1)?;
    write(&board_path, &dirty_board(&committed)?)?;
    write(&schematic_path, &dirty_schematic)?;
    Ok(())
}
