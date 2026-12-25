// Port of KiCad 10.0.8 pcbnew/pcb_io/pads/pads_parser.cpp: the section *LINES*.

use super::parser::Parser;
use super::parser_types::*;
use super::stream::Iss;

const M_PI: f64 = std::f64::consts::PI;

pub(super) fn corner_points(line: &str, xloc: f64, yloc: f64) -> Vec<ArcPoint> {
    let mut ciss = Iss::new(line);
    let (mut dx, mut dy) = (0.0, 0.0);
    ciss.f64(&mut dx);
    ciss.f64(&mut dy);
    let (mut start_angle_tenths, mut delta_angle_tenths) = (0, 0);
    let mut bbox = [0.0; 4];
    ciss.i32(&mut start_angle_tenths);
    ciss.i32(&mut delta_angle_tenths);
    for value in &mut bbox {
        ciss.f64(value);
    }
    if ciss.fail() {
        return vec![ArcPoint::new(xloc + dx, yloc + dy)];
    }
    bbox_arc_points(xloc, yloc, start_angle_tenths, delta_angle_tenths, bbox).to_vec()
}

pub(super) fn bbox_arc_points(xloc: f64, yloc: f64, start_angle_tenths: i32, delta_angle_tenths: i32, bbox: [f64; 4]) -> [ArcPoint; 2] {
    let [bbox_min_x, bbox_min_y, bbox_max_x, bbox_max_y] = bbox;
    let cx = (bbox_min_x + bbox_max_x) / 2.0;
    let cy = (bbox_min_y + bbox_max_y) / 2.0;
    let radius = (bbox_max_x - bbox_min_x) / 2.0;
    let start_angle = f64::from(start_angle_tenths) / 10.0;
    let delta_angle = f64::from(delta_angle_tenths) / 10.0;
    let start_angle_rad = start_angle * M_PI / 180.0;
    let start_x = cx + radius * start_angle_rad.cos();
    let start_y = cy + radius * start_angle_rad.sin();
    let end_angle_rad = (start_angle + delta_angle) * M_PI / 180.0;
    let end_x = cx + radius * end_angle_rad.cos();
    let end_y = cy + radius * end_angle_rad.sin();
    let arc = Arc { cx: xloc + cx, cy: yloc + cy, radius, start_angle, delta_angle };
    [ArcPoint::new(xloc + start_x, yloc + start_y), ArcPoint::with_arc(xloc + end_x, yloc + end_y, arc)]
}

struct Piece {
    shape_type: String,
    corners: i32,
    width: f64,
    level: i32,
    restrictions: String,
}

impl Piece {
    fn parse(line: &str) -> Piece {
        let mut iss = Iss::new(line);
        let mut piece = Piece { shape_type: String::new(), corners: 0, width: 0.0, level: 0, restrictions: String::new() };
        let mut flags = 0;
        iss.word(&mut piece.shape_type);
        iss.i32(&mut piece.corners);
        iss.f64(&mut piece.width);
        iss.i32(&mut flags);
        iss.i32(&mut piece.level);
        iss.word(&mut piece.restrictions);
        piece
    }
}

impl Parser {
    fn read_circle_piece(&mut self, corners: i32, xloc: f64, yloc: f64) -> ArcPoint {
        let (mut x1, mut y1, mut x2, mut y2) = (0.0, 0.0, 0.0, 0.0);
        if let Some(line) = self.read_line() {
            let mut c1 = Iss::new(&line);
            c1.f64(&mut x1);
            c1.f64(&mut y1);
        }
        if corners >= 2 && let Some(line) = self.read_line() {
            let mut c2 = Iss::new(&line);
            c2.f64(&mut x2);
            c2.f64(&mut y2);
        }
        let cx = xloc + (x1 + x2) / 2.0;
        let cy = yloc + (y1 + y2) / 2.0;
        let radius = ((x2 - x1) * (x2 - x1) + (y2 - y1) * (y2 - y1)).sqrt() / 2.0;
        ArcPoint::with_arc(cx + radius, cy, Arc { cx, cy, radius, start_angle: 0.0, delta_angle: 360.0 })
    }

    fn read_corners(&mut self, corners: i32, xloc: f64, yloc: f64) -> Vec<ArcPoint> {
        let mut points = Vec::new();
        for _ in 0..corners {
            let Some(line) = self.read_data_line() else { break };
            points.extend(corner_points(&line, xloc, yloc));
        }
        points
    }

    pub(super) fn parse_section_lines(&mut self) {
        while let Some(line) = self.read_data_line() {
            let mut iss = Iss::new(&line);
            let (mut name, mut kind) = (String::new(), String::new());
            let (mut xloc, mut yloc) = (0.0, 0.0);
            let (mut pieces, mut flags, mut text_count) = (0, 0, 0);
            let mut signame = String::new();
            iss.word(&mut name);
            iss.word(&mut kind);
            iss.f64(&mut xloc);
            iss.f64(&mut yloc);
            iss.i32(&mut pieces);
            iss.i32(&mut flags);

            iss.i32(&mut text_count);
            if !iss.fail() {
                iss.word(&mut signame);
            } else {
                iss.clear();
                iss.word(&mut signame);
            }

            let mut reuse_instance = String::new();
            if let Some(line) = self.read_line() {
                if line.contains(".REUSE.") {
                    let mut riss = Iss::new(&line);
                    let (mut reuse_keyword, mut reuse_signal) = (String::new(), String::new());
                    riss.word(&mut reuse_keyword);
                    riss.word(&mut reuse_instance);
                    riss.word(&mut reuse_signal);
                } else {
                    self.push_back_line(line);
                }
            }

            if kind == "BOARD" {
                for _ in 0..pieces {
                    let Some(line) = self.read_data_line() else { break };
                    let Piece { shape_type, corners, width, .. } = Piece::parse(&line);

                    if shape_type == "CLOSED" || shape_type == "OPEN" || shape_type == "BRDCLS" {
                        let polyline = Polyline { layer: 0, width, closed: shape_type == "CLOSED" || shape_type == "BRDCLS", points: self.read_corners(corners, xloc, yloc) };
                        if self.pushed_line.is_some() {
                            return;
                        }
                        if !polyline.points.is_empty() {
                            self.board_outlines.push(polyline);
                        }
                    } else if shape_type == "CIRCLE" || shape_type == "BRDCIR" {
                        let point = self.read_circle_piece(corners, xloc, yloc);
                        self.board_outlines.push(Polyline { layer: 0, width, closed: true, points: vec![point] });
                    } else {
                        for _ in 0..corners {
                            if self.read_data_line().is_none() {
                                break;
                            }
                        }
                    }
                }
            } else if name.starts_with("DIM") && kind == "LINES" {
                let mut dim = Dimension { name: name.clone(), x: xloc, y: yloc, ..Dimension::default() };
                let (mut baspnt1_x, mut baspnt1_y) = (0.0, 0.0);
                let (mut baspnt2_x, mut baspnt2_y) = (0.0, 0.0);
                let (mut arwln_x, mut arwln_y) = (0.0, 0.0);
                let mut baspnt_count = 0;
                let mut has_arwln = false;

                for _ in 0..pieces {
                    let Some(line) = self.read_data_line() else { break };
                    let Piece { shape_type, corners, level, .. } = Piece::parse(&line);
                    dim.layer = level;

                    for j in 0..corners {
                        let Some(line) = self.read_data_line() else { break };
                        let mut ciss = Iss::new(&line);
                        let (mut dx, mut dy) = (0.0, 0.0);
                        ciss.f64(&mut dx);
                        ciss.f64(&mut dy);
                        if shape_type == "BASPNT" && j == 0 {
                            if baspnt_count == 0 {
                                baspnt1_x = xloc + dx;
                                baspnt1_y = yloc + dy;
                            } else if baspnt_count == 1 {
                                baspnt2_x = xloc + dx;
                                baspnt2_y = yloc + dy;
                            }
                            baspnt_count += 1;
                        }
                        if shape_type == "ARWLN1" && j == 0 {
                            arwln_x = xloc + dx;
                            arwln_y = yloc + dy;
                            has_arwln = true;
                        }
                    }
                }

                if baspnt_count >= 2 {
                    let dx = (baspnt2_x - baspnt1_x).abs();
                    let dy = (baspnt2_y - baspnt1_y).abs();
                    let is_horizontal = dx > dy;
                    dim.is_horizontal = is_horizontal;
                    if has_arwln {
                        dim.crossbar_pos = if is_horizontal { arwln_y } else { arwln_x };
                    }
                    dim.points.push(Point { x: baspnt1_x, y: baspnt1_y });
                    dim.points.push(Point { x: baspnt2_x, y: baspnt2_y });
                }

                for t in 0..text_count {
                    let Some(line) = self.read_data_line() else { break };
                    let mut tiss = Iss::new(&line);
                    let (mut tx, mut ty) = (0.0, 0.0);
                    tiss.f64(&mut tx);
                    tiss.f64(&mut ty);
                    if tiss.fail() {
                        let skip_lines = if self.has_font_lines { 2 } else { 1 };
                        for _ in 0..skip_lines {
                            self.read_line();
                        }
                        continue;
                    }
                    let mut trot = 0.0;
                    let mut tlayer = 0;
                    let (mut theight, mut twidth) = (0.0, 0.0);
                    tiss.f64(&mut trot);
                    tiss.i32(&mut tlayer);
                    tiss.f64(&mut theight);
                    tiss.f64(&mut twidth);
                    if self.has_font_lines && self.read_line().is_none() {
                        break;
                    }
                    let Some(content) = self.read_line() else { break };
                    if t == 0 {
                        dim.text = content;
                        dim.text_height = theight;
                        dim.text_width = twidth;
                        dim.rotation = trot;
                    }
                }
                text_count = 0;

                if !dim.points.is_empty() {
                    self.dimensions.push(dim);
                }
            } else if matches!(kind.as_str(), "KEEPOUT" | "RESTRICTVIA" | "RESTRICTROUTE" | "RESTRICTAREA" | "PLACEMENT_KEEPOUT") {
                let (keepout_type, no_traces, no_vias, no_copper) = match kind.as_str() {
                    "KEEPOUT" | "RESTRICTAREA" => (KeepoutType::All, true, true, true),
                    "RESTRICTVIA" => (KeepoutType::Via, false, true, false),
                    "RESTRICTROUTE" => (KeepoutType::Route, true, false, false),
                    _ => (KeepoutType::Placement, false, false, false),
                };
                let no_components = kind == "PLACEMENT_KEEPOUT";
                let mut keepout = Keepout { keepout_type, no_traces, no_vias, no_copper, no_components, ..Keepout::default() };

                for _ in 0..pieces {
                    let Some(line) = self.read_data_line() else { break };
                    let Piece { shape_type, corners, width, level, restrictions } = Piece::parse(&line);

                    if level > 0 {
                        keepout.layers.push(level);
                    }

                    if !restrictions.is_empty() && restrictions.bytes().any(|c| c.is_ascii_alphabetic()) {
                        keepout.no_traces = false;
                        keepout.no_vias = false;
                        keepout.no_copper = false;
                        keepout.no_components = false;
                        keepout.height_restriction = false;
                        keepout.no_test_points = false;
                        keepout.no_accordion = false;
                        for c in restrictions.bytes() {
                            match c {
                                b'P' => keepout.no_components = true,
                                b'H' => {
                                    keepout.height_restriction = true;
                                    keepout.max_height = width;
                                }
                                b'R' => keepout.no_traces = true,
                                b'C' => keepout.no_copper = true,
                                b'V' => keepout.no_vias = true,
                                b'T' => keepout.no_test_points = true,
                                b'A' => keepout.no_accordion = true,
                                _ => {}
                            }
                        }
                    }

                    if shape_type == "KPTCIR" {
                        let point = self.read_circle_piece(corners, xloc, yloc);
                        keepout.outline.push(point);
                    } else {
                        keepout.outline.extend(self.read_corners(corners, xloc, yloc));
                    }
                }
                if !keepout.outline.is_empty() {
                    self.keepouts.push(keepout);
                }
            } else if kind == "COPPER" || kind == "COPCUT" {
                for _ in 0..pieces {
                    let Some(line) = self.read_data_line() else { break };
                    let Piece { shape_type, corners, width, level, .. } = Piece::parse(&line);

                    let mut copper = CopperShape {
                        name: name.clone(),
                        layer: level,
                        width,
                        net_name: signame.clone(),
                        filled: shape_type == "COPCLS" || shape_type == "COPCIR",
                        is_cutout: matches!(shape_type.as_str(), "COPCUT" | "COPCCO" | "CIRCUR") || kind == "COPCUT",
                        outline: Vec::new(),
                    };
                    if matches!(shape_type.as_str(), "COPCIR" | "COPCCO" | "CIRCUR") {
                        let point = self.read_circle_piece(corners, xloc, yloc);
                        copper.outline.push(point);
                    } else {
                        copper.outline = self.read_corners(corners, xloc, yloc);
                    }
                    if !copper.outline.is_empty() {
                        self.copper_shapes.push(copper);
                    }
                }
            } else if kind == "LINES" {
                for _ in 0..pieces {
                    let Some(line) = self.read_data_line() else { break };
                    let Piece { shape_type, corners, width, level, .. } = Piece::parse(&line);

                    let mut graphic = GraphicLine {
                        name: name.clone(),
                        layer: level,
                        width,
                        reuse_instance: reuse_instance.clone(),
                        closed: shape_type == "CLOSED" || shape_type == "CIRCLE",
                        ..GraphicLine::default()
                    };
                    if shape_type == "CIRCLE" {
                        let point = self.read_circle_piece(corners, xloc, yloc);
                        graphic.points.push(point);
                    } else {
                        graphic.points = self.read_corners(corners, xloc, yloc);
                    }
                    if !graphic.points.is_empty() {
                        self.graphic_lines.push(graphic);
                    }
                }
            } else {
                for _ in 0..pieces {
                    let Some(line) = self.read_data_line() else { break };
                    for _ in 0..Piece::parse(&line).corners {
                        if self.read_data_line().is_none() {
                            break;
                        }
                    }
                }
            }

            for _ in 0..text_count {
                let Some(line) = self.read_data_line() else { break };
                let mut tiss = Iss::new(&line);
                let mut text = Text::default();
                tiss.f64(&mut text.location.x);
                tiss.f64(&mut text.location.y);
                tiss.f64(&mut text.rotation);
                tiss.i32(&mut text.layer);
                tiss.f64(&mut text.height);
                tiss.f64(&mut text.width);
                if tiss.fail() {
                    let skip_lines = if self.has_font_lines { 2 } else { 1 };
                    for _ in 0..skip_lines {
                        self.read_line();
                    }
                    continue;
                }
                text.location.x += xloc;
                text.location.y += yloc;
                let mut mirrored = String::new();
                tiss.word(&mut mirrored);
                text.mirrored = mirrored == "M";
                tiss.word(&mut text.hjust);
                tiss.word(&mut text.vjust);

                if self.has_font_lines {
                    let Some(line) = self.read_data_line() else { break };
                    if let (Some(bracket_start), Some(bracket_end)) = (line.find('<'), line.find('>')) {
                        let face_end = if bracket_end > bracket_start { bracket_end } else { line.len() };
                        text.font_face = line[bracket_start + 1..face_end].to_string();
                    }
                    let mut fiss = Iss::new(&line);
                    let mut font_style_part = String::new();
                    fiss.word(&mut font_style_part);
                    text.font_style = match font_style_part.find(':') {
                        Some(colon_pos) => font_style_part[..colon_pos].to_string(),
                        None => font_style_part,
                    };
                }

                let Some(line) = self.read_data_line() else { break };
                text.content = line;
                self.texts.push(text);
            }
        }
    }
}
