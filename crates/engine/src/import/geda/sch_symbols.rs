// Port of KiCad 10.0.8 eeschema/sch_io/geda/sch_io_geda.cpp: the symbol library scan, the symbol file reader, the pin and
// graphic builders of a library symbol, and the lookup of a symbol by its basename.

use std::path::{Path, PathBuf};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::common::Stroke;
use crate::sch::format::ki_round;
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, PinOrientation, PinType};
use crate::sch::shape::{Shape, ShapeKind};

use super::sch::{
    find_attr, maybe_parse_attributes, read_longs, to_fill, to_kicad_dist, to_line_style, Attr, SchIoGeda, SymEntry,
    DEFAULT_SYMBOL_SIZE_MILS,
};
use super::sch_builtin_a::SYMBOLS as BUILTIN_A;
use super::sch_builtin_b::SYMBOLS as BUILTIN_B;
use super::wx::{make_absolute, next_lines, skip_block, to_long, trim_both, trim_left, trim_right, TextFile, Tokenizer};

pub fn builtin_symbols() -> impl Iterator<Item = (&'static str, &'static str)> {
    BUILTIN_A.iter().chain(BUILTIN_B.iter()).copied()
}

pub fn find_builtin(basename: &str) -> Option<&'static str> {
    builtin_symbols().find(|(name, _)| *name == basename).map(|(_, text)| text)
}

fn sym_point(x: i64, y: i64) -> V2 {
    V2::new(to_kicad_dist(x as i32), -to_kicad_dist(y as i32))
}

pub fn parse_symbol_pin(symbol: &mut LibSymbol, line: &str, file: &TextFile, line_idx: &mut usize) {
    let mut tok = Tokenizer::new(line);
    tok.skip();
    let [x1, y1, x2, y2, _color, _pin_type, which_end] = read_longs::<7>(&mut tok);
    let attrs = maybe_parse_attributes(file, line_idx);
    add_symbol_pin(symbol, x1 as i32, y1 as i32, x2 as i32, y2 as i32, which_end as i32, &attrs);
}

pub fn add_symbol_pin(symbol: &mut LibSymbol, x1: i32, y1: i32, x2: i32, y2: i32, which_end: i32, attrs: &[Attr]) {
    let (conn_x, conn_y, other_x, other_y) = if which_end == 0 { (x1, y1, x2, y2) } else { (x2, y2, x1, y1) };
    let conn_pt = V2::new(to_kicad_dist(conn_x), -to_kicad_dist(conn_y));
    let dx = other_x - conn_x;
    let dy = other_y - conn_y;
    let length = to_kicad_dist(ki_round(f64::from(dx).hypot(f64::from(dy))));
    let orientation = if dx > 0 {
        PinOrientation::Right
    } else if dx < 0 {
        PinOrientation::Left
    } else if dy > 0 {
        PinOrientation::Up
    } else if dy < 0 {
        PinOrientation::Down
    } else {
        PinOrientation::Right
    };
    let mut pin_number = find_attr(attrs, "pinnumber");
    let mut pin_label = find_attr(attrs, "pinlabel");
    let pin_type = find_attr(attrs, "pintype");
    if pin_number.is_empty() {
        pin_number = "?".to_string();
    }
    if pin_label.is_empty() {
        pin_label = pin_number.clone();
    }
    let kind = match pin_type.as_str() {
        "in" => PinType::Input,
        "out" => PinType::Output,
        "io" => PinType::Bidi,
        "oc" => PinType::OpenCollector,
        "oe" => PinType::OpenEmitter,
        "pas" => PinType::Passive,
        "tp" | "tri" => PinType::TriState,
        "clk" => PinType::Input,
        "pwr" => PinType::PowerIn,
        _ => PinType::Passive,
    };
    let mut pin = Pin::new();
    pin.position = conn_pt;
    pin.length = length;
    pin.orientation = orientation;
    pin.set_number(&pin_number);
    pin.set_name(&pin_label);
    pin.kind = kind;
    symbol.items.push(LibItem::Pin(pin));
}

fn push_shape(symbol: &mut LibSymbol, shape: Shape) {
    symbol.items.push(LibItem::Shape(shape));
}

fn set_fill(shape: &mut Shape, fill_type: i64) {
    let fill = to_fill(fill_type);
    if fill.kind != crate::sch::common::FillType::None {
        shape.fill = fill;
    }
}

pub(super) fn path_tokens(file: &TextFile, line_idx: &mut usize, num_lines: i64) -> String {
    next_lines(file, line_idx, num_lines).into_iter().map(trim_right).collect::<Vec<_>>().join(" ")
}

pub(super) fn take_numbers<const N: usize>(tok: &mut Tokenizer) -> Option<[i64; N]> {
    let mut values = [0i64; N];
    for value in &mut values {
        if !tok.has_more_tokens() {
            return None;
        }
        *value = to_long(&tok.next_token())?;
    }
    Some(values)
}

pub fn add_symbol_graphic(symbol: &mut LibSymbol, line: &str, file: &TextFile, line_idx: &mut usize, kind: char) {
    let mut tok = Tokenizer::new(line);
    tok.skip();
    match kind {
        'L' => {
            let [x1, y1, x2, y2, _color, width, _cap, dash, _length, _space] = read_longs::<10>(&mut tok);
            let mut shape = Shape::new(ShapeKind::Poly, Kiid::NIL);
            shape.points.push(sym_point(x1, y1));
            shape.points.push(sym_point(x2, y2));
            shape.stroke = Stroke::new(to_kicad_dist(width as i32), to_line_style(dash));
            push_shape(symbol, shape);
        }
        'B' => {
            let [x, y, w, h, _color, line_width, _cap, dash, _length, _space, fill_type] = read_longs::<11>(&mut tok);
            let mut rect = Shape::new(ShapeKind::Rectangle, Kiid::NIL);
            rect.start = sym_point(x, y + h);
            rect.end = sym_point(x + w, y);
            rect.stroke = Stroke::new(to_kicad_dist(line_width as i32), to_line_style(dash));
            set_fill(&mut rect, fill_type);
            push_shape(symbol, rect);
        }
        'V' => {
            let [cx, cy, r, _color, line_width, _cap, dash, _length, _space, fill_type] = read_longs::<10>(&mut tok);
            let center = sym_point(cx, cy);
            let mut circle = Shape::new(ShapeKind::Circle, Kiid::NIL);
            circle.start = center;
            circle.end = V2::new(center.x + to_kicad_dist(r as i32), center.y);
            circle.stroke = Stroke::new(to_kicad_dist(line_width as i32), to_line_style(dash));
            set_fill(&mut circle, fill_type);
            push_shape(symbol, circle);
        }
        'A' => {
            let [cx, cy, r, sa, da, _color, line_width] = read_longs::<7>(&mut tok);
            let center = sym_point(cx, cy);
            let radius = to_kicad_dist(r as i32);
            let start_rad = (sa as f64).to_radians();
            let end_rad = ((sa + da) as f64).to_radians();
            let arc_start = V2::new(
                center.x + ki_round(f64::from(radius) * start_rad.cos()),
                center.y - ki_round(f64::from(radius) * start_rad.sin()),
            );
            let arc_end = V2::new(
                center.x + ki_round(f64::from(radius) * end_rad.cos()),
                center.y - ki_round(f64::from(radius) * end_rad.sin()),
            );
            let mut arc = Shape::new(ShapeKind::Arc, Kiid::NIL);
            arc.arc_center = center;
            arc.start = arc_end;
            arc.end = arc_start;
            arc.stroke = Stroke::new(to_kicad_dist(line_width as i32), crate::sch::common::LineStyle::Default);
            push_shape(symbol, arc);
        }
        'H' => add_symbol_path(symbol, &mut tok, file, line_idx),
        _ => {}
    }
    maybe_parse_attributes(file, line_idx);
}

fn add_symbol_path(symbol: &mut LibSymbol, tok: &mut Tokenizer, file: &TextFile, line_idx: &mut usize) {
    let [_color, width, _cap, dash, _length, _space, fill_type, _fill_width, _a1, _p1, _a2, _p2, num_lines] =
        read_longs::<13>(tok);
    let path_data = path_tokens(file, line_idx, num_lines);
    let mut poly_pts: Vec<V2> = Vec::new();
    let mut start_pt = V2::ZERO;
    let mut current_pt = V2::ZERO;
    let stroke = Stroke::new(to_kicad_dist(width as i32), to_line_style(dash));
    let fill = to_fill(fill_type);
    let filled = fill.kind != crate::sch::common::FillType::None;

    let flush_poly = |symbol: &mut LibSymbol, poly_pts: &mut Vec<V2>| {
        if poly_pts.len() < 2 {
            return;
        }
        let mut poly = Shape::new(ShapeKind::Poly, Kiid::NIL);
        poly.points = std::mem::take(poly_pts);
        poly.stroke = stroke;
        if filled {
            poly.fill = fill;
        }
        push_shape(symbol, poly);
    };

    let mut path_tok = Tokenizer::with_delimiters(&path_data, " ,\t");
    while path_tok.has_more_tokens() {
        let token = path_tok.next_token();
        let is_relative = token.chars().next().is_some_and(|c| c.is_ascii_lowercase());
        let point = |current: V2, px: i64, py: i64| {
            if is_relative {
                current + sym_point(px, py)
            } else {
                sym_point(px, py)
            }
        };
        match token.as_str() {
            "M" | "m" => {
                if let Some([px, py]) = take_numbers::<2>(&mut path_tok) {
                    current_pt = point(current_pt, px, py);
                    start_pt = current_pt;
                    if poly_pts.is_empty() {
                        poly_pts.push(current_pt);
                    }
                }
            }
            "L" | "l" => {
                if let Some([px, py]) = take_numbers::<2>(&mut path_tok) {
                    current_pt = point(current_pt, px, py);
                    poly_pts.push(current_pt);
                }
            }
            "C" | "c" => {
                if let Some([cx1, cy1, cx2, cy2, px, py]) = take_numbers::<6>(&mut path_tok) {
                    flush_poly(symbol, &mut poly_pts);
                    let cp1 = point(current_pt, cx1, cy1);
                    let cp2 = point(current_pt, cx2, cy2);
                    let end_pt = point(current_pt, px, py);
                    let mut bezier = Shape::new(ShapeKind::Bezier, Kiid::NIL);
                    bezier.start = current_pt;
                    bezier.bezier_c1 = cp1;
                    bezier.bezier_c2 = cp2;
                    bezier.end = end_pt;
                    bezier.stroke = stroke;
                    if filled {
                        bezier.fill = fill;
                    }
                    push_shape(symbol, bezier);
                    current_pt = end_pt;
                    poly_pts.push(current_pt);
                }
            }
            "Z" | "z" => {
                if current_pt != start_pt {
                    poly_pts.push(start_pt);
                    current_pt = start_pt;
                }
            }
            _ => {}
        }
    }
    flush_poly(symbol, &mut poly_pts);
}

pub struct LoadedSymbolFile {
    pub symbol: LibSymbol,
    pub symversion: String,
    pub net_attr: String,
}

pub fn load_symbol_text(file: &TextFile, sym_name: &str) -> Option<LoadedSymbolFile> {
    if file.len() == 0 {
        return None;
    }
    if !trim_left(file.line(0)).starts_with("v ") {
        return None;
    }
    let mut symbol = LibSymbol::new(sym_name);
    symbol.show_pin_numbers = true;
    symbol.show_pin_names = true;
    let mut symversion = String::new();
    let mut net_attr = String::new();
    let mut line_idx = 1;
    while line_idx < file.len() {
        let line = file.line(line_idx).to_string();
        if line.is_empty() {
            line_idx += 1;
            continue;
        }
        let kind = line.chars().next().expect("a line that is not empty has a first character");
        line_idx += 1;
        match kind {
            'P' => parse_symbol_pin(&mut symbol, &line, file, &mut line_idx),
            'L' | 'B' | 'V' | 'A' | 'H' => add_symbol_graphic(&mut symbol, &line, file, &mut line_idx, kind),
            'T' => {
                let mut tok = Tokenizer::new(&line);
                tok.skip();
                let mut num_lines = 1i64;
                for i in 0..9 {
                    if !tok.has_more_tokens() {
                        break;
                    }
                    let field_value = tok.next_token();
                    if i == 8 && let Some(value) = to_long(&field_value) {
                        num_lines = value;
                    }
                }
                for text_line in next_lines(file, &mut line_idx, num_lines) {
                    if let Some(rest) = text_line.strip_prefix("symversion=") {
                        symversion = rest.to_string();
                    }
                    if let Some(rest) = text_line.strip_prefix("net=") {
                        net_attr = rest.to_string();
                    }
                }
                maybe_parse_attributes(file, &mut line_idx);
            }
            '{' => {
                skip_block(file, &mut line_idx);
            }
            _ => {}
        }
    }
    Some(LoadedSymbolFile { symbol, symversion, net_attr })
}

fn edit_distance(a: &str, b: &str) -> i32 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<i32> = (0..=b.len() as i32).collect();
    let mut curr = vec![0i32; b.len() + 1];
    for i in 1..=a.len() {
        curr[0] = i as i32;
        for j in 1..=b.len() {
            let cost = i32::from(a[i - 1] != b[j - 1]);
            curr[j] = (prev[j] + 1).min(curr[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn home_dir() -> String {
    env_var("HOME").or_else(|| env_var("USERPROFILE")).unwrap_or_default()
}

fn sorted_entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = match std::fs::read_dir(dir) {
        Ok(entries) => entries.filter_map(|entry| entry.ok()).map(|entry| entry.file_name().to_string_lossy().into_owned()).collect(),
        Err(_) => Vec::new(),
    };
    names.sort();
    names
}

impl SchIoGeda {
    pub fn init_symbol_library(&mut self) {
        if self.sym_library_initialized {
            return;
        }
        self.sym_library_initialized = true;

        if let Some(geda_data) = env_var("GEDADATA").filter(|value| !value.is_empty()) {
            let sym_dir = Path::new(&geda_data).join("sym");
            if sym_dir.is_dir() {
                self.scan_symbol_dir(&sym_dir, 0);
            }
        }

        for dir in [
            "/usr/share/gEDA/sym",
            "/usr/share/geda-symbols",
            "/usr/local/share/gEDA/sym",
            "/usr/local/share/geda-symbols",
            "/usr/share/lepton-eda/sym",
            "/usr/local/share/lepton-eda/sym",
        ] {
            if Path::new(dir).is_dir() {
                self.scan_symbol_dir(Path::new(dir), 0);
            }
        }

        if let Some(xdg_data_dirs) = env_var("XDG_DATA_DIRS").filter(|value| !value.is_empty()) {
            let mut tok = Tokenizer::with_delimiters(&xdg_data_dirs, ":");
            while tok.has_more_tokens() {
                let data_dir = tok.next_token();
                if data_dir.is_empty() {
                    continue;
                }
                let lepton_sym_dir = Path::new(&data_dir).join("lepton-eda").join("sym");
                if lepton_sym_dir.is_dir() {
                    self.scan_symbol_dir(&lepton_sym_dir, 0);
                }
                let geda_sym_dir = Path::new(&data_dir).join("gEDA").join("sym");
                if geda_sym_dir.is_dir() {
                    self.scan_symbol_dir(&geda_sym_dir, 0);
                }
            }
        }

        let sch_dir: Option<PathBuf> = self.file.parent().map(Path::to_path_buf).filter(|dir| !dir.as_os_str().is_empty());
        let home = home_dir();
        if !home.is_empty() {
            let user_geda_dir = Path::new(&home).join(".gEDA");
            self.parse_rc_file_for_libraries(&user_geda_dir.join("gafrc"), &user_geda_dir);
            self.parse_rc_file_for_libraries(&user_geda_dir.join("gschemrc"), &user_geda_dir);
            let lepton_dir = match env_var("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
                Some(config_home) => Path::new(&config_home).join("lepton-eda"),
                None => Path::new(&home).join(".config").join("lepton-eda"),
            };
            self.parse_rc_file_for_libraries(&lepton_dir.join("gafrc"), &lepton_dir);
        }

        if let Some(sch_dir) = sch_dir {
            self.parse_rc_file_for_libraries(&sch_dir.join("gafrc"), &sch_dir);
            self.parse_rc_file_for_libraries(&sch_dir.join("gschemrc"), &sch_dir);
            self.scan_config_libraries(&sch_dir);
            self.scan_symbol_dir(&sch_dir, 0);
            let sym_dir = sch_dir.join("sym");
            if sym_dir.is_dir() {
                self.scan_symbol_dir(&sym_dir, 0);
            }
            let parent_dir = sch_dir.parent().map(Path::to_path_buf).unwrap_or_else(|| sch_dir.clone());
            let parent_sym_dir = parent_dir.join("sym");
            if parent_sym_dir.is_dir() {
                self.scan_symbol_dir(&parent_sym_dir, 0);
            }
        }

        if let Some(paths) = self.properties.get("sym_search_paths").cloned() {
            let mut tok = Tokenizer::with_delimiters(&paths, "\n;");
            while tok.has_more_tokens() {
                let token = tok.next_token();
                let dir = trim_both(&token);
                if !dir.is_empty() && Path::new(dir).is_dir() {
                    self.scan_symbol_dir(Path::new(dir), 0);
                }
            }
        }
    }

    fn scan_config_libraries(&mut self, sch_dir: &Path) {
        for config_name in ["lepton.conf", "geda.conf"] {
            let conf_path = sch_dir.join(config_name);
            if !conf_path.is_file() {
                continue;
            }
            let Some(conf_file) = TextFile::open(&conf_path) else { continue };
            let mut in_libs_section = false;
            for index in 0..conf_file.len() {
                let line = trim_both(conf_file.line(index));
                if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                    continue;
                }
                if line.starts_with('[') {
                    in_libs_section = line.eq_ignore_ascii_case("[libs]");
                    continue;
                }
                if !in_libs_section {
                    continue;
                }
                if line.starts_with("component-library") {
                    let Some(eq_pos) = line.find('=') else { continue };
                    let lib_path = trim_both(&line[eq_pos + 1..]);
                    let lib_dir = make_absolute(Path::new(lib_path), sch_dir);
                    if lib_dir.is_dir() {
                        self.scan_symbol_dir(&lib_dir, 0);
                    }
                }
            }
            break;
        }
    }

    pub fn scan_symbol_dir(&mut self, dir: &Path, depth: i32) {
        if depth > 20 || !dir.is_dir() {
            return;
        }
        for filename in sorted_entries(dir) {
            let full_path = dir.join(&filename);
            if full_path.is_dir() {
                self.scan_symbol_dir(&full_path, depth + 1);
            } else if filename.ends_with(".sym") {
                self.sym_library.insert(filename, SymEntry { path: full_path, ..SymEntry::default() });
            }
        }
    }

    fn parse_rc_file_for_libraries(&mut self, path: &Path, base_dir: &Path) {
        if !path.is_file() {
            return;
        }
        let Some(rc_file) = TextFile::open(path) else { return };
        for index in 0..rc_file.len() {
            let line = trim_both(rc_file.line(index));
            if !line.starts_with("(component-library-search ") && !line.starts_with("(component-library ") {
                continue;
            }
            let Some(first_quote) = line.find('"') else { continue };
            let Some(second_quote) = line[first_quote + 1..].find('"').map(|index| index + first_quote + 1) else { continue };
            if second_quote <= first_quote {
                continue;
            }
            let lib_path = &line[first_quote + 1..second_quote];
            let lib_dir = make_absolute(Path::new(lib_path), base_dir);
            if lib_dir.is_dir() {
                self.scan_symbol_dir(&lib_dir, 0);
            }
        }
    }

    fn load_symbol_file(&self, path: &Path) -> Option<LoadedSymbolFile> {
        let file = TextFile::open(path)?;
        let name = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        load_symbol_text(&file, &name)
    }

    fn load_builtin_symbol(&mut self, basename: &str) -> Option<LibSymbol> {
        let text = find_builtin(basename)?;
        let loaded = load_symbol_text(&TextFile::from_text(text), "")?;
        let mut symbol = loaded.symbol;
        let name = basename.strip_suffix(".sym").unwrap_or(basename);
        symbol.name = name.to_string();
        symbol.lib_id.item_name = name.to_string();
        if !loaded.net_attr.is_empty() {
            self.sym_library.entry(basename.to_string()).or_default().net_attr = loaded.net_attr;
        }
        Some(symbol)
    }

    pub fn get_or_load_symbol(&mut self, basename: &str) -> LibSymbol {
        if let Some(found) = self.lib_symbols.get(basename) {
            return found.clone();
        }
        self.init_symbol_library();

        if let Some(path) = self.sym_library.get(basename).map(|entry| entry.path.clone()) {
            let needs_load = self.sym_library.get(basename).is_some_and(|entry| entry.symbol.is_none());
            if needs_load {
                let loaded = self.load_symbol_file(&path);
                let entry = self.sym_library.get_mut(basename).expect("the entry exists");
                if let Some(loaded) = loaded {
                    entry.symbol = Some(loaded.symbol);
                    entry.symversion = loaded.symversion;
                    entry.net_attr = loaded.net_attr;
                } else {
                    entry.symbol = None;
                }
                if entry.symbol.is_some() && entry.net_attr.is_empty() {
                    if let Some(source) = find_builtin(basename) && let Some(pos) = source.find("\nnet=") {
                        let rest = &source[pos + 5..];
                        entry.net_attr = match rest.find('\n') {
                            Some(eol) => trim_right(&rest[..eol]).to_string(),
                            None => trim_right(rest).to_string(),
                        };
                    }
                }
            }
            if let Some(symbol) = self.sym_library.get(basename).and_then(|entry| entry.symbol.clone()) {
                self.lib_symbols.insert(basename.to_string(), symbol.clone());
                return symbol;
            }
        }

        if let Some(builtin) = self.load_builtin_symbol(basename) {
            self.lib_symbols.insert(basename.to_string(), builtin.clone());
            return builtin;
        }

        let fallback = create_fallback_symbol(basename);
        self.lib_symbols.insert(basename.to_string(), fallback.clone());

        let mut suggestion = String::new();
        let mut best_dist = i32::MAX;
        for name in self.sym_library.keys().map(String::as_str).chain(builtin_symbols().map(|(name, _)| name)) {
            let dist = edit_distance(basename, name);
            if dist < best_dist && dist <= 3 {
                best_dist = dist;
                suggestion = name.to_string();
            }
        }
        let mut message = format!("Symbol '{basename}' not found in gEDA libraries.");
        if !suggestion.is_empty() {
            message.push_str(&format!(" Did you mean '{suggestion}'?"));
        }
        self.reports.push(message);
        fallback
    }
}

pub fn create_fallback_symbol(basename: &str) -> LibSymbol {
    let name = basename.strip_suffix(".sym").unwrap_or(basename);
    let mut symbol = LibSymbol::new(name);
    symbol.show_pin_numbers = true;
    symbol.show_pin_names = true;
    let half_size = to_kicad_dist(DEFAULT_SYMBOL_SIZE_MILS) / 2;
    let mut rect = Shape::new(ShapeKind::Rectangle, Kiid::NIL);
    rect.start = V2::new(-half_size, -half_size);
    rect.end = V2::new(half_size, half_size);
    rect.stroke = Stroke::new(0, crate::sch::common::LineStyle::Default);
    push_shape(&mut symbol, rect);
    symbol
}
