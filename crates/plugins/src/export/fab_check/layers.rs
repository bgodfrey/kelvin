use super::*;

fn copper_layer_of(board: &Board, function: &FileFunction) -> Option<PcbLayerId> {
    if !function.is_copper() {
        return None;
    }
    copper_stack(board).into_iter().enumerate().find_map(|(index, layer)| {
        let wanted = format!("L{}", index + 1);
        (function.layer_id().eq_ignore_ascii_case(&wanted) || function.layer_id() == layer.standard_name() || function.layer_id().eq_ignore_ascii_case(&layer.name())).then_some(layer)
    })
}

fn board_has_items(board: &Board, layer: PcbLayerId) -> bool {
    board.tracks.iter().any(|track| match track {
        BoardTrack::Track(segment) => segment.layer == layer,
        BoardTrack::Via(via) => via.is_on_layer(layer, board),
    }) || board.zones.iter().any(|zone| zone.layers.contains(layer)) || board.footprints.iter().any(|footprint| {
        footprint.pads.iter().any(|pad| pad.is_on_layer(layer) && !(layer.is_copper() && is_npth_with_no_copper(pad)))
            || footprint.drawings.iter().any(|drawing| drawing.layer() == layer)
            || footprint.fields.iter().any(|field| field.text.base.visible && field.text.layer == layer)
    }) || (!layer.is_copper() && board.drawings.iter().any(|drawing| drawing.layer() == layer))
}

fn gerber_layer(board: &Board, read: &ReadFile) -> Option<PcbLayerId> {
    let Some(function) = read.image.as_ref()?.file_function.as_ref() else {
        return read.name.contains("Edge_Cuts").then_some(EDGE_CUTS);
    };
    if function.file_type().eq_ignore_ascii_case("Profile") {
        return Some(EDGE_CUTS);
    }
    copper_layer_of(board, function).or_else(|| technical_layer_of(function))
}

fn copper_side_conflict(layer: PcbLayerId, read: &ReadFile) -> Option<String> {
    let function = read.image.as_ref()?.file_function.as_ref()?;
    if !function.is_copper() {
        return None;
    }
    let side = function.brd_layer_side();
    let matches = match side.to_ascii_lowercase().as_str() {
        "top" => layer.is_front(),
        "bot" | "bottom" => layer.is_back(),
        "inr" | "inner" => !layer.is_front() && !layer.is_back(),
        _ => return None,
    };
    (!matches).then(|| format!("{} declares {side} for {}, which is {}", read.name, function.layer_id(), layer.standard_name()))
}

fn outline_differs(file_box: [f64; 4], board_box: [f64; 4]) -> bool {
    file_box.iter().zip(&board_box).any(|(file, board)| (file - board).abs() > OUTLINE_TOLERANCE_MM)
}

pub(super) fn check(engine: &Engine, board_path: &Path, board: &Board, reads: &[ReadFile], bare_board: bool, findings: &mut Findings) -> Vec<String> {
    let mut drawn_layers = Vec::new();
    let mut layers = BTreeMap::<PcbLayerId, Vec<&ReadFile>>::new();
    for read in reads.iter().filter(|read| read.kind == "gerber") {
        if let Some(layer) = gerber_layer(board, read) {
            layers.entry(layer).or_default().push(read);
        } else if let Some(function) = read.image.as_ref().and_then(|image| image.file_function.as_ref()).filter(|f| f.is_copper()) {
            let id: String = function.layer_id().chars().take(60).collect();
            findings.add("copper_layer_unexpected", &format!("{} declares copper layer {id:?} outside the board's {}-layer stack", read.name, board.copper_layer_count), [read.name.as_str()]);
        }
    }
    for (&layer, files) in &layers {
        if files.iter().any(|read| read.image.as_ref().is_some_and(|image| !image.items.is_empty())) {
            drawn_layers.push(layer.standard_name());
        }
        if files.len() > 1 {
            let check = if layer.is_copper() { "copper_layer_duplicate" } else { "layer_duplicate" };
            findings.add(check, &format!("{} Gerbers claim layer {}", files.len(), layer.standard_name()), files.iter().map(|read| read.name.as_str()));
        }
    }
    let stem = board_path.file_stem().unwrap_or_default().to_string_lossy();
    let filename = |layer, protel| {
        let ext = if protel { gerber_protel_extension(layer) } else { "gbr".into() };
        build_plot_file_name(&stem, Path::new(""), &board.layer_name(layer), &ext)
    };
    let style = [true, false].map(|protel| layers.iter().any(|(&layer, files)| {
        gerber_protel_extension(layer) != "gbr" && files.iter().any(|f| Path::new(&f.name).file_name() == filename(layer, protel).file_name())
    }));
    let missing = |layer| match style {
        [true, false] | [false, true] => format!(" (expected {} by sibling naming)", filename(layer, style[0]).display()),
        _ => String::new(),
    };
    for layer in copper_stack(board) {
        if !layers.contains_key(&layer) {
            findings.add("copper_layer_missing", &format!("no Gerber holds copper layer {}{}", layer.standard_name(), missing(layer)), []);
        }
    }
    let outlines = layers.get(&EDGE_CUTS).map_or(&[][..], Vec::as_slice);
    for read in outlines {
        if let Some(detail) = read.image.as_ref().and_then(profile::open_ends) {
            findings.add("outline_open", &format!("{} has {detail}", read.name), [read.name.as_str()]);
        }
    }
    if let Some(outline) = engine.ax().outline()
        && let [read] = outlines
        && let Some(file_box) = read.image.as_ref().and_then(bbox_mm)
    {
        let board_box = [
            kelvin_engine::ax::mm(i64::from(outline.left())),
            kelvin_engine::ax::mm(i64::from(outline.top())),
            kelvin_engine::ax::mm(i64::from(outline.right())),
            kelvin_engine::ax::mm(i64::from(outline.bottom())),
        ];
        if outline_differs(file_box, board_box) {
            findings.add("outline_differs", &format!("{} spans {file_box:?} mm, the board outline is {board_box:?} mm (more than {OUTLINE_TOLERANCE_MM} mm apart)", read.name), [read.name.as_str()]);
        }
    }
    if outlines.iter().all(|read| read.image.as_ref().is_none_or(|image| image.items.is_empty())) {
        let fix = format!("check that Edge.Cuts holds the outline, then {}", findings.fix);
        findings.add_with_fix("outline_missing", "no Gerber draws the board outline", &fix, outlines.iter().map(|read| read.name.as_str()));
    }
    let no_paste = !layers.contains_key(&F_PASTE) && !layers.contains_key(&B_PASTE);
    for layer in TECHNICAL_LAYERS {
        if layers.contains_key(&layer) {
            continue;
        }
        if !board.enabled_layers.contains(layer) {
            let mut drawings = board.drawings.iter().chain(board.footprints.iter().flat_map(|fp| &fp.drawings));
            if drawings.any(|drawing| drawing.layer() == layer)
                || board.footprints.iter().any(|fp| fp.pads.iter().any(|pad| pad.is_on_layer(layer))) {
                let id = layer.name();
                let fix = format!("enable {id} with kelvin.setup({{board_layers:{{enable:[{id:?}]}}}}), save, then {}", findings.fix);
                findings.add_with_fix("layer_disabled", &format!("pads or drawings use {id} but it is disabled and has no Gerber"), &fix, []);
            }
        } else if board_has_items(board, layer) {
            let stencil = no_paste && matches!(layer, F_PASTE | B_PASTE);
            if stencil && bare_board {
                continue;
            }
            let fix = if stencil {
                format!("{}. For a bare board order that deliberately excludes all paste layers, use bare_board:true or --bare-board", findings.fix)
            } else {
                findings.fix.clone()
            };
            findings.add_with_fix("layer_missing", &format!("no Gerber holds layer {}, but the board has items on it{}", layer.standard_name(), missing(layer)), &fix, []);
        }
    }
    drills::check(board, reads, findings);
    for (&layer, files) in &layers {
        for read in files {
            if let Some(detail) = copper_side_conflict(layer, read) {
                findings.add("copper_side_differs", &detail, [read.name.as_str()]);
            }
            if layer != EDGE_CUTS && read.image.as_ref().is_some_and(|image| image.items.is_empty()) && board_has_items(board, layer) {
                findings.add("layer_empty", &format!("{} holds nothing, but the board has items on {}", read.name, layer.standard_name()), [read.name.as_str()]);
            }
        }
    }
    for found in identity_mismatches(reads, &findings.flags, copper_stack(board).len()) {
        findings.add(found.check, &found.detail, found.files.iter().map(String::as_str));
    }
    drawn_layers
}
