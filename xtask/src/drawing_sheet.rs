use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;
use std::{env, fs};

use kelvin_engine::drawing_sheet::{build_draw_items, Clock, DrawItem, PageInfo, PageSizeType, ProjectVars, SheetContext, TitleBlock};
use kelvin_engine::project::drawing_sheet::{CornerAnchor, DrawingSheet, DsBitmap, DsItem, DsItemKind, PointCoord, Xy, DEFAULT_DRAWING_SHEET};
use kelvin_engine::project::env_vars::stock_data_dir;

use crate::fs_util::oracle_dir;

const SCHEMATIC_DEFAULT_PEN_WIDTH: i32 = 1524;
const TEST_VARIABLE: (&str, &str) = ("DS_TEST", "hello");
const KICAD_VERSION: &str = "10.0.8";

#[derive(Clone)]
struct PageSpec {
    kind: &'static str,
    portrait: bool,
    user_mm: Option<(f64, f64)>,
}

fn page_specs() -> Vec<PageSpec> {
    let kinds = ["A5", "A4", "A3", "A2", "A1", "A0", "A", "B", "C", "D", "E", "USLetter", "USLegal", "USLedger", "GERBER"];
    let mut specs: Vec<PageSpec> = kinds.iter().flat_map(|kind| [false, true].map(|portrait| PageSpec { kind, portrait, user_mm: None })).collect();
    specs.push(PageSpec { kind: "User", portrait: false, user_mm: Some((300.0, 200.0)) });
    specs.push(PageSpec { kind: "User", portrait: true, user_mm: Some((200.0, 300.0)) });
    specs
}

fn page_info(spec: &PageSpec) -> PageInfo {
    let kind = PageSizeType::from_name(spec.kind).expect("page kinds are standard names");
    let user_mils = spec.user_mm.map_or((0.0, 0.0), |(w, h)| (w * 1000.0 / 25.4, h * 1000.0 / 25.4));
    PageInfo::new(kind, spec.portrait && spec.user_mm.is_none(), user_mils)
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))
}

fn title_block_for(index: usize, spec: &PageSpec) -> TitleBlock {
    let mut block = TitleBlock {
        title: format!("Title of page {index} ({})", spec.kind),
        date: "2026-11-17".into(),
        revision: format!("R{index}"),
        company: "Company Name Ltd".into(),
        ..TitleBlock::default()
    };
    let words = ["one", "two", "three", "four", "five", "six"];
    for (i, word) in words.iter().enumerate() {
        block.comments[i] = format!("Comment {word} of page {index}");
    }
    block.comments[6] = format!("Seven ${{{}}} ~{{bar}}", TEST_VARIABLE.0);
    block.comments[7] = "Eight ${TITLE} ${REVISION}".into();
    block.comments[8] = "Nine\nsecond line".into();
    block
}

fn schematic_text(spec: &PageSpec, block: &TitleBlock, uuid: &str, sheets: &[(String, String, String)]) -> String {
    let paper = match spec.user_mm {
        Some((w, h)) => format!("(paper \"User\" {w} {h})"),
        None => format!("(paper \"{}\"{})", spec.kind, if spec.portrait { " portrait" } else { "" }),
    };
    let mut text = format!("(kicad_sch\n\t(version 20260306)\n\t(generator \"eeschema\")\n\t(generator_version \"10.0\")\n\t(uuid \"{uuid}\")\n\t{paper}\n\t(title_block\n");
    text += &format!("\t\t(title {})\n\t\t(date {})\n\t\t(rev {})\n\t\t(company {})\n", quoted(&block.title), quoted(&block.date), quoted(&block.revision), quoted(&block.company));
    for (i, comment) in block.comments.iter().enumerate() {
        text += &format!("\t\t(comment {} {})\n", i + 1, quoted(comment));
    }
    text += "\t)\n\t(lib_symbols)\n";
    for (index, (name, file, instance_uuid)) in sheets.iter().enumerate() {
        let (x, y) = (20.0 + (index % 4) as f64 * 60.0, 20.0 + (index / 4) as f64 * 15.0);
        text += &format!(
            "\t(sheet (at {x} {y}) (size 40 10) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) (stroke (width 0) (type solid)) (fill (color 0 0 0 0))\n\t\t(uuid \"{instance_uuid}\")\n\t\t(property \"Sheetname\" {} (at {x} {y} 0) (effects (font (size 1.27 1.27)) (justify left bottom)))\n\t\t(property \"Sheetfile\" {} (at {x} {y} 0) (effects (font (size 1.27 1.27)) (justify left top)))\n\t\t(instances (project \"root\" (path \"/{uuid}\" (page \"{}\"))))\n\t)\n",
            quoted(name),
            quoted(file),
            index + 2
        );
    }
    text += "\t(sheet_instances (path \"/\" (page \"1\")))\n\t(embedded_fonts no)\n)\n";
    text
}

struct SheetSource {
    label: String,
    text: Option<String>,
}

const OUTLINE_SHEET: &str = r#"(kicad_wks (version 20231118) (generator "pl_editor") (generator_version "10.0")
(setup (textsize 1.5 1.5)(linewidth 0.15)(textlinewidth 0.2)
(left_margin 12)(right_margin 8)(top_margin 10)(bottom_margin 14))
(tbtext "Arial Regular 0123" (name "") (pos 20 20 ltcorner) (font (face "Arial") (size 5 5)))
(tbtext "Arial Bold" (name "") (pos 20 40 ltcorner) (font (face "Arial") (size 4 4) bold))
(tbtext "Times Italic" (name "") (pos 20 60 ltcorner) (font (face "Times New Roman") (size 4 6) italic))
(tbtext "Centered Verdana" (name "") (pos 100 80 ltcorner) (font (face "Verdana") (size 3 3)) (justify center))
(tbtext "Right Bottom Segoe" (name "") (pos 200 100 ltcorner) (font (face "Segoe UI") (size 3.5 3.5)) (justify right bottom))
(tbtext "Rotated Arial" (name "") (pos 150 120 ltcorner) (font (face "Arial") (size 3 3)) (rotate 90))
(tbtext "Bounded outline text for the box" (name "") (pos 20 140 ltcorner) (font (face "Arial") (size 4 4)) (maxlen 40))
)
"#;

const FEATURES_SHEET: &str = r#"(kicad_wks (version 20231118) (generator "pl_editor") (generator_version "10.0")
(setup (textsize 1.5 1.5)(linewidth 0.15)(textlinewidth 0.2)
(left_margin 12)(right_margin 8)(top_margin 10)(bottom_margin 14))
(rect (name "") (start 0 0 ltcorner) (end 0 0 rbcorner) (linewidth 0.4))
(rect (name "") (start 5 5 rtcorner) (end 20 15 rtcorner))
(rect (name "") (start 5 5 lbcorner) (end 20 15 lbcorner) (linewidth 0.5))
(line (name "") (start 30 20 ltcorner) (end 60 40 rtcorner) (repeat 6) (incrx 11) (incry 7))
(line (name "") (start 3 3) (end 3 30) (repeat 12) (incrx 40) (linewidth 0.05))
(tbtext "Bounded text that is far too long for its box" (name "") (pos 20 20 ltcorner) (font (size 3 3)) (maxlen 30))
(tbtext "Tall bounded" (name "") (pos 20 30 ltcorner) (font (size 6 6)) (maxlen 40) (maxheight 3))
(tbtext "Line one\nLine two\nLine three" (name "") (pos 60 60 ltcorner) (justify center))
(tbtext "Bold italic rotated" (name "") (pos 100 70 ltcorner) (font (size 3 3) bold italic) (rotate 30) (justify right bottom))
(tbtext "Up" (name "") (pos 150 100 ltcorner) (rotate 90) (justify left top))
(tbtext "Down" (name "") (pos 160 100 ltcorner) (rotate 180) (font (size 2 4)))
(tbtext "Left" (name "") (pos 170 100 ltcorner) (rotate 270) (font (size 4 2) (linewidth 0.6)))
(tbtext "A9" (name "") (pos 20 90 ltcorner) (repeat 7) (incrx 25) (incrlabel 3))
(tbtext "Zz" (name "") (pos 20 100 ltcorner) (repeat 4) (incrx 25) (incrlabel 1))
(tbtext "R${#}-${##} ${SHEETPATH} ${FILENAME} ${PAPER} ${TITLE} ${REVISION} ${COMMENT7} ${COMMENT8} ${COMMENT9} ${DS_TEST} ${NOPE}" (name "") (pos 20 110 ltcorner))
(tbtext "~{over} x^{sup} y_{sub} \n done" (name "") (pos 20 120 ltcorner) (font (size 2.5 2.5) italic))
(tbtext "First page only ${#}" (name "") (pos 20 130 ltcorner) (option page1only))
(tbtext "Not on page 1 ${#}" (name "") (pos 20 135 ltcorner) (option notonpage1))
(tbtext "Corner text" (name "") (pos 5 5 rbcorner) (justify right bottom))
(tbtext "Margin edge" (name "") (pos 0 0 lbcorner) (justify left bottom) (font (size 1 1) bold))
(polygon (name "") (pos 40 150 ltcorner) (rotate 45) (linewidth 0.3) (repeat 5) (incrx 20) (incry 5)
  (pts (xy 0 0) (xy 10 0) (xy 10 5.5) (xy 5 5.5) (xy 5 10.25) (xy 0 10.25) (xy 0 0))
  (pts (xy 2 2) (xy 3 2) (xy 3 3)))
)
"#;

fn bitmap_sheet() -> Option<String> {
    let png = fs::read(PathBuf::from(env::var("KELVIN_REF").ok()?).join("kicad/resources/bitmaps_png/png/about_32.png")).ok()?;
    let mut sheet = DrawingSheet::default();
    for (x, y, scale, repeat) in [(60.0, 60.0, 1.0, 1), (100.0, 60.0, 2.5, 1), (150.0, 100.0, 0.7, 3)] {
        let mut item = DsItem::new(DsItemKind::Bitmap(DsBitmap { scale, image: png.clone(), from_pngdata: false }));
        item.pos = PointCoord { pos: Xy { x, y }, anchor: CornerAnchor::LtCorner };
        item.repeat_count = repeat;
        item.increment = Xy { x: 30.0, y: 12.0 };
        sheet.items.push(item);
    }
    Some(sheet.write())
}

fn sheet_sources() -> Vec<SheetSource> {
    let mut sources = vec![SheetSource { label: "built-in default".into(), text: None }];
    let mut paths = crate::corpus(&["kicad_wks"]);
    if let Some(stock) = stock_data_dir() {
        let templates = stock.join("template");
        paths.extend(fs::read_dir(&templates).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|e| e == "kicad_wks")));
    }
    paths.sort();
    sources.extend(paths.into_iter().map(|path| SheetSource { label: format!("{}/{}", path.parent().and_then(Path::file_name).map_or_else(String::new, |d| d.to_string_lossy().into_owned()), path.file_name().expect("a file has a name").to_string_lossy()), text: Some(fs::read_to_string(&path).expect("read drawing sheet")) }));
    sources.push(SheetSource { label: "synthetic features".into(), text: Some(FEATURES_SHEET.into()) });
    sources.push(SheetSource { label: "synthetic outline fonts".into(), text: Some(OUTLINE_SHEET.into()) });
    sources.extend(bitmap_sheet().map(|text| SheetSource { label: "synthetic bitmaps".into(), text: Some(text) }));
    sources
}

#[derive(Debug)]
struct SvgPoly {
    points: Vec<(i64, i64)>,
    width: i64,
}

#[derive(Default)]
struct SvgContent {
    polys: Vec<SvgPoly>,
    texts: Vec<String>,
    images: Vec<[i64; 4]>,
    outline_groups: Vec<Vec<(i64, i64)>>,
}

fn attribute<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let rest = text.split(&format!("{name}=\"")).nth(1)?;
    rest.split('"').next()
}

fn unescape_xml(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn parse_svg(svg: &str, svg_units_to_iu: f64) -> SvgContent {
    let scaled = |text: &str| (text.trim().parse::<f64>().expect("svg number") * svg_units_to_iu).round() as i64;
    let point = |text: &str| {
        let mut parts = text.split_whitespace();
        (scaled(parts.next().expect("x")), scaled(parts.next().expect("y")))
    };
    let comma_point = |text: &str| {
        let (x, y) = text.split_once(',').expect("a coordinate pair");
        (scaled(x), scaled(y))
    };
    let (mut content, mut width, mut current, mut in_text) = (SvgContent::default(), 0_i64, None::<Vec<(i64, i64)>>, false);
    let mut polygon: Option<Vec<(i64, i64)>> = None;
    let mut outline_style = false;
    let mut pending_image: Option<(i64, i64)> = None;
    for line in svg.lines() {
        outline_style |= line.contains("stroke:none");
        if let Some(rest) = line.split("stroke-width:").nth(1) {
            width = scaled(rest.split(';').next().expect("a width"));
        }
        if let Some(start) = line.split("d=\"M ").nth(1) {
            polygon = Some(vec![comma_point(start)]);
            continue;
        }
        if let Some(points) = polygon.as_mut() {
            let ends = line.starts_with('Z') || line.contains("/>");
            let body = line.trim_end().trim_end_matches("/>").trim_end().trim_end_matches('"');
            if body.contains(',') {
                points.push(comma_point(body));
            }
            if ends {
                let points = polygon.take().expect("inside a polygon");
                if std::mem::take(&mut outline_style) {
                    content.outline_groups.last_mut().expect("outline text follows a group start").extend(points);
                } else {
                    content.polys.push(SvgPoly { points, width });
                }
            }
            continue;
        }
        if let Some(start) = line.split("<path d=\"M").nth(1) {
            current = Some(vec![point(start)]);
        } else if let (Some(points), Some(next)) = (current.as_mut(), line.strip_prefix('L')) {
            points.push(point(next));
        } else if line.starts_with('"') || line.starts_with("Z") {
            if let Some(points) = current.take() {
                content.polys.push(SvgPoly { points, width });
            }
        }
        if line.contains("<g class=\"stroked-text\">") {
            in_text = true;
            content.outline_groups.push(Vec::new());
        }
        if in_text {
            if let Some(desc) = line.split("<desc>").nth(1).and_then(|rest| rest.split("</desc>").next()) {
                content.texts.push(unescape_xml(desc));
            }
        }
        if line.contains("</g>") {
            in_text = false;
        }
        if let Some(origin) = pending_image.filter(|_| line.contains("width=\"")) {
            let (w, h) = (attribute(line, "width").expect("image width"), attribute(line, "height").expect("image height"));
            content.images.push([origin.0, origin.1, scaled(w), scaled(h)]);
            pending_image = None;
        }
        if let Some(rest) = line.split("<image ").nth(1) {
            pending_image = Some((scaled(attribute(rest, "x").expect("image x")), scaled(attribute(rest, "y").expect("image y"))));
        }
    }
    content.outline_groups.retain(|group| !group.is_empty());
    content
}

struct Expected {
    polys: Vec<SvgPoly>,
    texts: Vec<String>,
    bitmaps: Vec<[i64; 4]>,
    outline_groups: Vec<Vec<(i64, i64)>>,
}

fn expected(items: &[DrawItem], default_pen_width: i32) -> Expected {
    let point = |p: kelvin_engine::geom::V2| (i64::from(p.x), i64::from(p.y));
    let mut out = Expected { polys: Vec::new(), texts: Vec::new(), bitmaps: Vec::new(), outline_groups: Vec::new() };
    for item in items {
        match item {
            DrawItem::Line(line) => out.polys.push(SvgPoly { points: vec![point(line.start), point(line.end)], width: i64::from(line.pen_width.max(default_pen_width)) }),
            DrawItem::Rect(rect) => {
                let (s, e) = (point(rect.start), point(rect.end));
                out.polys.push(SvgPoly { points: vec![s, (e.0, s.1), e, (s.0, e.1), s], width: i64::from(rect.pen_width.max(default_pen_width)) });
            }
            DrawItem::Polygons(polygons) => {
                for outline in &polygons.outlines {
                    let closed = outline.len() > 1 && outline.first() == outline.last();
                    let kept = &outline[..outline.len() - usize::from(closed)];
                    out.polys.push(SvgPoly { points: kept.iter().map(|p| point(*p)).collect(), width: i64::from(polygons.pen_width.max(default_pen_width)) });
                }
            }
            DrawItem::Text(text) => {
                let width = i64::from(text.plot_pen_width(default_pen_width));
                let shown = text.text_item().shown_text;
                if text.multiline {
                    out.texts.extend(shown.split('\n').filter(|line| !line.is_empty()).map(String::from));
                } else if !shown.is_empty() {
                    out.texts.push(shown);
                }
                let glyphs = text.plot_glyphs(default_pen_width);
                let outline: Vec<(i64, i64)> = glyphs
                    .iter()
                    .filter_map(|glyph| if let kelvin_engine::font::Glyph::Outline(outline) = glyph { Some(outline) } else { None })
                    .flat_map(|outline| outline.polygons.iter().flat_map(|polygon| polygon.outline.iter().chain(polygon.holes.iter().flatten())))
                    .map(|p| point(*p))
                    .collect();
                if !outline.is_empty() {
                    out.outline_groups.push(outline);
                }
                for glyph in glyphs {
                    for segment in glyph.stroke_segments() {
                        out.polys.push(SvgPoly { points: vec![point(segment.start), point(segment.end)], width });
                    }
                }
            }
            DrawItem::Bitmap(bitmap) => {
                let (width, height) = (bitmap.scaling_factor * f64::from(bitmap.pixel_width), bitmap.scaling_factor * f64::from(bitmap.pixel_height));
                let origin = (f64::from(bitmap.position.x) - width / 2.0, f64::from(bitmap.position.y) - height / 2.0);
                out.bitmaps.push([origin.0 as i64, origin.1 as i64, width.round() as i64, height.round() as i64]);
            }
        }
    }
    out
}

#[derive(Default)]
struct Tally {
    pages: usize,
    items: usize,
    polylines: usize,
    max_coordinate_difference: i64,
    max_width_difference: i64,
    texts: usize,
    bitmaps: usize,
    outline_groups: usize,
    max_outline_extent_difference: i64,
    failures: Vec<String>,
}

const OUTLINE_EXTENT_TOLERANCE: i64 = 300;

fn extent(points: &[(i64, i64)]) -> [i64; 4] {
    let xs = points.iter().map(|p| p.0);
    let ys = points.iter().map(|p| p.1);
    [xs.clone().min().unwrap_or(0), ys.clone().min().unwrap_or(0), xs.max().unwrap_or(0), ys.max().unwrap_or(0)]
}

fn compare_page(label: &str, ours: &Expected, theirs: &SvgContent, prefix_only: bool, tolerance: i64, tally: &mut Tally) {
    tally.pages += 1;
    if ours.bitmaps.len() != theirs.images.len() {
        tally.failures.push(format!("{label}: {} bitmaps, KiCad {} images", ours.bitmaps.len(), theirs.images.len()));
    } else {
        for (index, (a, b)) in ours.bitmaps.iter().zip(&theirs.images).enumerate() {
            let difference = a.iter().zip(b).map(|(p, q)| (p - q).abs()).max().unwrap_or(0);
            tally.bitmaps += 1;
            tally.max_coordinate_difference = tally.max_coordinate_difference.max(difference);
            if difference > tolerance {
                tally.failures.push(format!("{label}: bitmap {index}: ours {a:?}, KiCad {b:?}"));
            }
        }
    }
    let theirs_texts = if prefix_only { &theirs.texts[..theirs.texts.len().min(ours.texts.len())] } else { &theirs.texts[..] };
    if ours.texts != theirs_texts {
        let first = ours.texts.iter().zip(theirs_texts).position(|(a, b)| a != b).unwrap_or(ours.texts.len().min(theirs_texts.len()));
        tally.failures.push(format!("{label}: text strings differ at {first}: ours {:?}, KiCad {:?} ({} against {})", ours.texts.get(first), theirs_texts.get(first), ours.texts.len(), theirs_texts.len()));
    }
    tally.texts += ours.texts.len();
    if ours.outline_groups.len() != theirs.outline_groups.len() {
        tally.failures.push(format!("{label}: {} outline texts, KiCad {}", ours.outline_groups.len(), theirs.outline_groups.len()));
    } else {
        for (index, (a, b)) in ours.outline_groups.iter().zip(&theirs.outline_groups).enumerate() {
            tally.outline_groups += 1;
            let difference = extent(a).iter().zip(extent(b)).map(|(p, q)| (p - q).abs()).max().unwrap_or(0);
            tally.max_outline_extent_difference = tally.max_outline_extent_difference.max(difference);
            if difference > OUTLINE_EXTENT_TOLERANCE {
                tally.failures.push(format!("{label}: outline text {index}: extent difference {difference}: ours {:?}, KiCad {:?}", extent(a), extent(b)));
            }
        }
    }
    let count = if prefix_only { ours.polys.len().min(theirs.polys.len()) } else { ours.polys.len() };
    if ours.polys.len() != theirs.polys.len() && !(prefix_only && ours.polys.len() <= theirs.polys.len()) {
        let at = ours.polys.iter().zip(&theirs.polys).position(|(a, b)| a.points != b.points).unwrap_or(0);
        tally.failures.push(format!("{label}: {} polylines, KiCad {}; first difference at {at}: ours {:?}, KiCad {:?}", ours.polys.len(), theirs.polys.len(), ours.polys.get(at), theirs.polys.get(at)));
        return;
    }
    for (index, (a, b)) in ours.polys.iter().zip(&theirs.polys).take(count).enumerate() {
        tally.polylines += 1;
        if a.points.len() != b.points.len() {
            tally.failures.push(format!("{label}: polyline {index} has {} points, KiCad {}", a.points.len(), b.points.len()));
            continue;
        }
        let coordinate = a.points.iter().zip(&b.points).map(|(p, q)| (p.0 - q.0).abs().max((p.1 - q.1).abs())).max().unwrap_or(0);
        let width = (a.width - b.width).abs();
        tally.max_coordinate_difference = tally.max_coordinate_difference.max(coordinate);
        tally.max_width_difference = tally.max_width_difference.max(width);
        if coordinate > tolerance || width > tolerance {
            tally.failures.push(format!("{label}: polyline {index}: coordinate difference {coordinate}, width difference {width}: ours {:?}, KiCad {:?}", a, b));
        }
    }
}

const ORACLE_LIMIT: Duration = Duration::from_secs(1800);

fn export_schematics(work: &Path, source: &SheetSource, specs: &[PageSpec]) -> Result<(), String> {
    let svg_dir = work.join("svg");
    if crate::oracle_run::stored(&svg_dir.join("root.svg")) {
        return Ok(());
    }
    let _ = fs::remove_dir_all(work);
    fs::create_dir_all(work).expect("create work directory");
    let sheets: Vec<(String, String, String)> =
        (0..specs.len()).map(|i| (format!("s{i:02}"), format!("s{i:02}.kicad_sch"), format!("00000000-0000-0000-0001-{i:012}"))).collect();
    let root_uuid = "00000000-0000-0000-0000-000000000001";
    let root_spec = PageSpec { kind: "A4", portrait: false, user_mm: None };
    fs::write(work.join("root.kicad_sch"), schematic_text(&root_spec, &title_block_for(0, &root_spec), root_uuid, &sheets)).expect("write root");
    for (index, spec) in specs.iter().enumerate() {
        let uuid = format!("00000000-0000-0000-0002-{index:012}");
        fs::write(work.join(&sheets[index].1), schematic_text(spec, &title_block_for(index + 1, spec), &uuid, &[])).expect("write sheet");
    }
    let mut command = crate::kicad_cli::command();
    command.args(["sch", "export", "svg", "--no-background-color", "-D", &format!("{}={}", TEST_VARIABLE.0, TEST_VARIABLE.1)]);
    if let Some(text) = &source.text {
        let local = work.join("sheet.kicad_wks");
        fs::write(&local, text).expect("write drawing sheet");
        command.arg("--drawing-sheet").arg(&local);
    }
    command.arg("--output").arg(&svg_dir).arg(work.join("root.kicad_sch"));
    crate::oracle_run::produce(&mut command, ORACLE_LIMIT, &svg_dir.join("root.svg"))
}

fn context_for(index: usize, count: usize) -> SheetContext {
    let mut context = SheetContext::schematic();
    context.default_pen_width = SCHEMATIC_DEFAULT_PEN_WIDTH;
    context.page_number = (index + 1).to_string();
    context.sheet_count = count as i32;
    context.is_first_page = index == 0;
    context.kicad_version = Some(KICAD_VERSION.into());
    context.project = ProjectVars { name: "root".into(), text_vars: HashMap::from([(TEST_VARIABLE.0.to_string(), TEST_VARIABLE.1.to_string())]), ..ProjectVars::default() };
    context.clock = Clock::now();
    context
}

fn find_svg(svg_dir: &Path, stem: &str) -> Option<PathBuf> {
    let direct = svg_dir.join(format!("{stem}.svg"));
    if direct.exists() {
        return Some(direct);
    }
    fs::read_dir(svg_dir).ok()?.flatten().map(|entry| entry.path()).find(|path| path.file_stem().is_some_and(|name| name.to_string_lossy().ends_with(&format!("-{stem}"))))
}

pub fn compare() -> ExitCode {
    let specs = page_specs();
    let root = oracle_dir("drawing-sheet");
    let filter = env::var("DS_FILTER").ok();
    let mut failed = false;
    println!("{:<70} {:>6} {:>7} {:>9} {:>9} {:>6}", "drawing sheet", "pages", "items", "polylines", "max diff", "texts");
    for (number, source) in sheet_sources().iter().enumerate() {
        if filter.as_ref().is_some_and(|f| !source.label.contains(f.as_str())) {
            continue;
        }
        let work = root.join(format!("sch-{number:02}"));
        if let Err(error) = export_schematics(&work, source, &specs) {
            println!("{:<70} FAIL {error}", source.label);
            failed = true;
            continue;
        }
        let sheet = match &source.text {
            None => DrawingSheet::default_sheet(),
            Some(text) => match DrawingSheet::parse(text) {
                Ok(sheet) => sheet,
                Err(error) => {
                    println!("{:<70} cannot parse: {error:?}", source.label);
                    failed = true;
                    continue;
                }
            },
        };
        let mut tally = Tally::default();
        let count = specs.len() + 1;
        let svg_dir = work.join("svg");
        for index in 0..count {
            let (stem, spec, sheet_path, sheet_name, file) = if index == 0 {
                ("root".to_string(), PageSpec { kind: "A4", portrait: false, user_mm: None }, "/".to_string(), String::new(), "root.kicad_sch".to_string())
            } else {
                let name = format!("s{:02}", index - 1);
                (name.clone(), specs[index - 1].clone(), format!("/{name}/"), name.clone(), format!("{name}.kicad_sch"))
            };
            let label = format!("{} {stem} ({}{})", source.label, spec.kind, if spec.portrait { " portrait" } else { "" });
            let Some(svg_path) = find_svg(&svg_dir, &stem) else {
                tally.failures.push(format!("{label}: no SVG"));
                continue;
            };
            let theirs = parse_svg(&fs::read_to_string(&svg_path).expect("read svg"), 1e4);
            let mut context = context_for(index, count);
            context.sheet_path = sheet_path;
            context.sheet_name = sheet_name;
            context.file_name = work.join(file).to_string_lossy().into_owned();
            let block = if index == 0 { title_block_for(0, &spec) } else { title_block_for(index, &spec) };
            let items = build_draw_items(&sheet, &page_info(&spec), &block, &context);
            tally.items += items.len();
            compare_page(&label, &expected(&items, SCHEMATIC_DEFAULT_PEN_WIDTH), &theirs, index == 0, 0, &mut tally);
        }
        println!("{:<70} {:>6} {:>7} {:>9} {:>9} {:>6}", source.label, tally.pages, tally.items, tally.polylines, tally.max_coordinate_difference, tally.texts);
        if tally.bitmaps > 0 {
            println!("  bitmaps compared by position and size: {}", tally.bitmaps);
        }
        if tally.outline_groups > 0 {
            println!("  outline texts compared by extent: {}, largest extent difference {} (x100 nm)", tally.outline_groups, tally.max_outline_extent_difference);
        }
        for failure in tally.failures.iter().take(8) {
            println!("  FAIL {failure}");
        }
        failed |= !tally.failures.is_empty();
    }
    failed |= !compare_boards(&root);
    if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

const BOARD_DEFAULT_PEN_WIDTH: i32 = 21_200;
const BOARD_LAYERS: [&str; 2] = ["F.Cu", "Edge.Cuts"];

fn board_text(spec: &PageSpec, block: &TitleBlock) -> String {
    let paper = match spec.user_mm {
        Some((w, h)) => format!("(paper \"User\" {w} {h})"),
        None => format!("(paper \"{}\"{})", spec.kind, if spec.portrait { " portrait" } else { "" }),
    };
    let mut text = format!("(kicad_pcb
	(version 20260206)
	(generator \"pcbnew\")
	(generator_version \"10.0\")
	(general (thickness 1.6) (legacy_teardrops no))
	{paper}
	(title_block
");
    text += &format!("		(title {})
		(date {})
		(rev {})
		(company {})
", quoted(&block.title), quoted(&block.date), quoted(&block.revision), quoted(&block.company));
    for (i, comment) in block.comments.iter().enumerate() {
        text += &format!("		(comment {} {})
", i + 1, quoted(comment));
    }
    text += "	)
	(layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user \"F.Silkscreen\") (7 \"B.SilkS\" user \"B.Silkscreen\") (25 \"Edge.Cuts\" user))
	(setup (pad_to_mask_clearance 0))
	(net 0 \"\")
)
";
    text
}

fn board_sheet_variants() -> Vec<(&'static str, Option<String>)> {
    let with_layer_text = |sheet: &str| {
        let body = sheet.trim_end().trim_end_matches(')');
        format!("{body}(tbtext \"Layer ${{LAYER}} ${{SHEETNAME}} ${{FILENAME}} ${{PROJECTNAME}} ${{PAPER}}\" (name \"\") (pos 109 14.3))
)
")
    };
    let default = DEFAULT_DRAWING_SHEET;
    vec![
        ("built-in default", None),
        ("default plus layer text", Some(with_layer_text(default))),
        ("default pen widths plus layer text", Some(with_layer_text(&default.replace("(linewidth 0.15)(textlinewidth 0.15)", "(linewidth 0)(textlinewidth 0)")))),
    ]
}

fn compare_boards(root: &Path) -> bool {
    let specs = [
        PageSpec { kind: "A4", portrait: false, user_mm: None },
        PageSpec { kind: "A2", portrait: true, user_mm: None },
        PageSpec { kind: "User", portrait: false, user_mm: Some((250.0, 180.0)) },
    ];
    let mut ok = true;
    println!("
{:<70} {:>6} {:>7} {:>9} {:>9} {:>6}", "board plot (nm; SVG has 100 nm steps, so 50 nm is exact)", "pages", "items", "polylines", "max diff", "texts");
    for (variant, (name, wks)) in board_sheet_variants().into_iter().enumerate() {
        let sheet = match &wks {
            None => DrawingSheet::default_sheet(),
            Some(text) => DrawingSheet::parse(text).expect("the generated drawing sheet parses"),
        };
        let mut tally = Tally::default();
        for (number, spec) in specs.iter().enumerate() {
            let work = root.join(format!("pcb-{variant}-{number}"));
            let svg_dir = work.join("svg");
            let label = format!("{name} {}{}", spec.kind, if spec.portrait { " portrait" } else { "" });
            let block = title_block_for(number + 1, spec);
            if !crate::oracle_run::stored(&svg_dir.join("board-F_Cu.svg")) {
                let _ = fs::remove_dir_all(&work);
                fs::create_dir_all(&work).expect("create work directory");
                fs::write(work.join("board.kicad_pcb"), board_text(spec, &block)).expect("write board");
                let mut command = crate::kicad_cli::command();
                command.args(["pcb", "export", "svg", "--mode-multi", "--layers", &BOARD_LAYERS.join(",")]);
                if let Some(text) = &wks {
                    fs::write(work.join("sheet.kicad_wks"), text).expect("write drawing sheet");
                    command.arg("--drawing-sheet").arg(work.join("sheet.kicad_wks"));
                }
                command.arg("--output").arg(&svg_dir).arg(work.join("board.kicad_pcb"));
                if let Err(error) = crate::oracle_run::produce(&mut command, ORACLE_LIMIT, &svg_dir.join("board-F_Cu.svg")) {
                    tally.failures.push(format!("{label}: {error}"));
                    continue;
                }
            }
            for (layer_index, layer) in BOARD_LAYERS.iter().enumerate() {
                let layer_label = format!("{label} {layer}");
                let Ok(svg) = fs::read_to_string(svg_dir.join(format!("board-{}.svg", layer.replace('.', "_")))) else {
                    tally.failures.push(format!("{layer_label}: no SVG"));
                    continue;
                };
                let mut context = SheetContext::board();
                context.default_pen_width = BOARD_DEFAULT_PEN_WIDTH;
                context.page_number = (layer_index + 1).to_string();
                context.sheet_count = BOARD_LAYERS.len() as i32;
                context.sheet_name = (*layer).into();
                context.sheet_layer = (*layer).into();
                context.file_name = "board.kicad_pcb".into();
                context.kicad_version = Some(KICAD_VERSION.into());
                context.project = ProjectVars { name: "board".into(), ..ProjectVars::default() };
                context.clock = Clock::now();
                let items = build_draw_items(&sheet, &page_info(spec), &block, &context);
                tally.items += items.len();
                compare_page(&layer_label, &expected(&items, BOARD_DEFAULT_PEN_WIDTH), &parse_svg(&svg, 1e6), false, 50, &mut tally);
            }
        }
        println!("{:<70} {:>6} {:>7} {:>9} {:>9} {:>6}", name, tally.pages, tally.items, tally.polylines, tally.max_coordinate_difference, tally.texts);
        for failure in tally.failures.iter().take(8) {
            println!("  FAIL {failure}");
        }
        ok &= tally.failures.is_empty();
    }
    ok
}

