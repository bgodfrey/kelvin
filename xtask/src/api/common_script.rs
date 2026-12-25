use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{env, fs};

use kelvin_api::kiapi::board::commands as bc;
use kelvin_api::kiapi::board::{BoardEdgeConnectorType, BoardLayerClass, BoardLayerGraphicsDefaults, BoardStackupLayerType, GraphicsDefaults};
use kelvin_api::kiapi::common::commands as cmd;
use kelvin_api::kiapi::common::project as cp;
use kelvin_api::kiapi::common::types as ct;
use kelvin_api::kiapi::common::ApiStatusCode;
use kelvin_api::nng::RequestClient;
use kelvin_api::server::ApiServer;
use kelvin_engine::core::Engine;

use super::{error, layer_id, ok, request, Snapshot, Tally};

const SET_VARIABLES_BOARD_LIMIT: u64 = 300_000;
const VARIABLES_EXPANDED: usize = 5;

pub fn scratch(name: &str) -> PathBuf {
    let base = env::var("TMP").unwrap_or_else(|_| env::temp_dir().to_string_lossy().into_owned());
    PathBuf::from(base).join(format!("{name}-{}", std::process::id()))
}

pub fn config_home() -> PathBuf {
    scratch("ipc-api-config")
}

fn project_document() -> ct::DocumentSpecifier {
    ct::DocumentSpecifier { r#type: ct::DocumentType::DoctypeProject as i32, project: None, identifier: None }
}

pub(super) fn other_board(document: &ct::DocumentSpecifier) -> ct::DocumentSpecifier {
    ct::DocumentSpecifier { identifier: Some(ct::document_specifier::Identifier::BoardFilename("other.kicad_pcb".to_string())), ..document.clone() }
}

pub(super) fn pcb_document(snapshot: &Snapshot) -> ct::DocumentSpecifier {
    let name = snapshot.path.file_name().expect("a board file").to_string_lossy().into_owned();
    ct::DocumentSpecifier {
        r#type: ct::DocumentType::DoctypePcb as i32,
        project: None,
        identifier: Some(ct::document_specifier::Identifier::BoardFilename(name)),
    }
}

fn saved_variables(project_file: &Path) -> Option<BTreeMap<String, String>> {
    let text = fs::read_to_string(project_file).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    let members = json.get("text_variables").and_then(|value| value.as_object());
    Some(members.map_or_else(BTreeMap::new, |members| {
        members.iter().filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_string()))).collect()
    }))
}

fn unhandled(token: &str, request_name: &str) -> kelvin_api::kiapi::common::ApiResponse {
    error(token, ApiStatusCode::AsUnhandled, &format!("no handler available for request of type kiapi.common.commands.{request_name}"))
}

pub fn run_read_only(tally: &mut Tally, client: &mut RequestClient, name: &str, snapshot: &Snapshot, token: &str) {
    let project_file = snapshot.path.with_extension("kicad_pro");
    let variables = saved_variables(&project_file);
    let mut send = |label: &str, bytes: Vec<u8>, expected| {
        let got = client.request(&bytes).unwrap_or_else(|e| panic!("{name}: {label}: {e}"));
        tally.response(name, label, &got, &expected);
    };

    let get = cmd::GetTextVariables { document: Some(project_document()) };
    match &variables {
        Some(variables) => {
            let expected = cp::TextVariables { variables: variables.clone().into_iter().collect() };
            send("GetTextVariables", request(token, &get), ok(token, &expected));
        }
        None => send("GetTextVariables (no project)", request(token, &get), error(token, ApiStatusCode::AsNotReady, "no valid project is loaded, cannot get text variables")),
    }
    let get_pcb = cmd::GetTextVariables { document: Some(pcb_document(snapshot)) };
    send("GetTextVariables (board)", request(token, &get_pcb), unhandled(token, "GetTextVariables"));

    let project_name = if variables.is_some() { snapshot.project_name.clone() } else { String::new() };
    let plain_variables: Vec<(&String, &String)> = variables
        .iter()
        .flatten()
        .filter(|(name, value)| !value.contains("${") && !value.contains("@{") && !value.contains('\\') && !name.contains(['$', '{', '}', '@']))
        .take(VARIABLES_EXPANDED)
        .collect();
    let mut text = vec!["${PROJECTNAME}".to_string(), "$(PROJECTNAME)".to_string(), "${NO_SUCH_VARIABLE_FOR_THE_GATE}".to_string(), "no variable".to_string()];
    let mut text_expanded = vec![project_name.clone(), "$(PROJECTNAME)".to_string(), "${NO_SUCH_VARIABLE_FOR_THE_GATE}".to_string(), "no variable".to_string()];
    let mut text_with_environment = text_expanded.clone();
    text_with_environment[1] = project_name.clone();
    for (variable, value) in &plain_variables {
        text.push(format!("a${{{variable}}}b"));
        text_expanded.push(format!("a{value}b"));
        text_with_environment.push(format!("a{value}b"));
    }
    for (expand_env_vars, expected_text, label) in [(false, text_expanded, "ExpandTextVariables"), (true, text_with_environment, "ExpandTextVariables (environment)")] {
        let expand = cmd::ExpandTextVariables { document: Some(project_document()), text: text.clone(), expand_env_vars };
        send(label, request(token, &expand), ok(token, &cmd::ExpandTextVariablesResponse { text: expected_text }));
    }
    let file_name = snapshot.path.file_name().expect("a board file").to_string_lossy().into_owned();
    let board_project_name = snapshot.path.file_stem().expect("a board file").to_string_lossy().into_owned();
    let board_text = vec!["${FILENAME}|${PROJECTNAME}|${VARIANT}".to_string(), "${NO_SUCH_VARIABLE_FOR_THE_GATE}".to_string(), "$(PROJECTNAME)".to_string()];
    for (expand_env_vars, last, label) in [(false, "$(PROJECTNAME)".to_string(), "ExpandTextVariables (board)"), (true, board_project_name.clone(), "ExpandTextVariables (board, environment)")] {
        let expand = cmd::ExpandTextVariables { document: Some(pcb_document(snapshot)), text: board_text.clone(), expand_env_vars };
        let expected = vec![format!("{file_name}|{board_project_name}|"), "${NO_SUCH_VARIABLE_FOR_THE_GATE}".to_string(), last];
        send(label, request(token, &expand), ok(token, &cmd::ExpandTextVariablesResponse { text: expected }));
    }
    let other = ct::DocumentSpecifier {
        r#type: ct::DocumentType::DoctypePcb as i32,
        project: None,
        identifier: Some(ct::document_specifier::Identifier::BoardFilename("other.kicad_pcb".to_string())),
    };
    let expand_other = cmd::ExpandTextVariables { document: Some(other), text: vec!["x".to_string()], expand_env_vars: false };
    send("ExpandTextVariables (other board)", request(token, &expand_other), error(token, ApiStatusCode::AsBadRequest, "the requested document other.kicad_pcb is not open"));

    for (identifier, message) in [
        ("", "plugin identifier is missing"),
        ("plugin", "plugin identifier is invalid"),
        ("com.plugin", "plugin identifier is invalid"),
        ("c.example.plugin", "plugin identifier is invalid"),
        ("com.-example.plugin", "plugin identifier is invalid"),
        ("com.example.plugin-", "plugin identifier is invalid"),
        ("com.exa mple.plugin", "plugin identifier is invalid"),
        ("com.example.plugin.", "plugin identifier is invalid"),
    ] {
        let path = cmd::GetPluginSettingsPath { identifier: identifier.to_string() };
        send(&format!("GetPluginSettingsPath {identifier:?}"), request(token, &path), error(token, ApiStatusCode::AsBadRequest, message));
    }
    for identifier in ["com.example.plugin", "org.kicad.a-b.c1", "io.github.user.tool-2.x"] {
        let expected = config_home().join("10.0").join("plugins").join(identifier);
        let path = cmd::GetPluginSettingsPath { identifier: identifier.to_string() };
        let response = cmd::StringResponse { response: expected.to_string_lossy().into_owned() };
        send(&format!("GetPluginSettingsPath {identifier:?}"), request(token, &path), ok(token, &response));
    }
}

pub fn run_set_variables(tally: &mut Tally, name: &str, copy: &Path, scratch: &Path) {
    if fs::metadata(copy).map_or(u64::MAX, |meta| meta.len()) > SET_VARIABLES_BOARD_LIMIT {
        return;
    }
    let _ = fs::remove_dir_all(scratch);
    fs::create_dir_all(scratch).expect("the scratch directory is created");
    let board = scratch.join(copy.file_name().expect("a board file"));
    for extension in ["kicad_pcb", "kicad_pro"] {
        let source = copy.with_extension(extension);
        if source.exists() {
            fs::copy(&source, board.with_extension(extension)).expect("the board files are copied");
        }
    }
    let Ok(engine) = Engine::open(&board) else { return };
    let mut api = ApiServer::new(engine);
    let token = api.token().to_string();
    let project_file = board.with_extension("kicad_pro");
    let before = saved_variables(&project_file);
    let set = |variables: &[(&str, &str)], merge_mode: ct::MapMergeMode| cmd::SetTextVariables {
        document: Some(project_document()),
        variables: Some(cp::TextVariables { variables: variables.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect() }),
        merge_mode: merge_mode as i32,
    };
    let Some(before) = before else {
        let response = api.handle(1, &request(&token, &set(&[("A", "1")], ct::MapMergeMode::MmmMerge)));
        tally.response(name, "SetTextVariables (no project)", &response, &error(&token, ApiStatusCode::AsNotReady, "no valid project is loaded, cannot set text variables"));
        let _ = fs::remove_dir_all(scratch);
        return;
    };

    let merged: Vec<(&str, &str)> = vec![("GATE_A", "1"), ("GATE B", "two ${GATE_A}"), ("", "empty name")];
    let response = api.handle(1, &request(&token, &set(&merged, ct::MapMergeMode::MmmMerge)));
    tally.response(name, "SetTextVariables (merge)", &response, &ok(&token, &()));
    let mut expected = before.clone();
    expected.extend(merged.iter().map(|(name, value)| (name.to_string(), value.to_string())));
    let saved = saved_variables(&project_file);
    tally.check(name, "SetTextVariables (merge, saved file)", saved.as_ref() == Some(&expected), || format!("saved {saved:?}, expected {expected:?}"));
    let get = api.handle(1, &request(&token, &cmd::GetTextVariables { document: Some(project_document()) }));
    let expected_get = ok(&token, &cp::TextVariables { variables: expected.clone().into_iter().collect() });
    tally.response(name, "GetTextVariables (after merge)", &get, &expected_get);

    let replaced: Vec<(&str, &str)> = vec![("GATE_Z", "9")];
    let response = api.handle(1, &request(&token, &set(&replaced, ct::MapMergeMode::MmmReplace)));
    tally.response(name, "SetTextVariables (replace)", &response, &ok(&token, &()));
    let expected: BTreeMap<String, String> = [("GATE_Z".to_string(), "9".to_string())].into();
    let saved = saved_variables(&project_file);
    tally.check(name, "SetTextVariables (replace, saved file)", saved.as_ref() == Some(&expected), || format!("saved {saved:?}, expected {expected:?}"));
    let _ = fs::remove_dir_all(scratch);
}

struct ClassKeys {
    class: BoardLayerClass,
    line: (&'static str, f64),
    text: Option<(&'static str, f64, f64)>,
}

const CLASSES: [ClassKeys; 6] = [
    ClassKeys { class: BoardLayerClass::BlcSilkscreen, line: ("silk_line_width", 0.1), text: Some(("silk", 1.0, 0.1)) },
    ClassKeys { class: BoardLayerClass::BlcCopper, line: ("copper_line_width", 0.2), text: Some(("copper", 1.5, 0.3)) },
    ClassKeys { class: BoardLayerClass::BlcEdges, line: ("board_outline_line_width", 0.05), text: None },
    ClassKeys { class: BoardLayerClass::BlcCourtyard, line: ("courtyard_line_width", 0.05), text: None },
    ClassKeys { class: BoardLayerClass::BlcFabrication, line: ("fab_line_width", 0.1), text: Some(("fab", 1.0, 0.15)) },
    ClassKeys { class: BoardLayerClass::BlcOther, line: ("other_line_width", 0.1), text: Some(("other", 1.0, 0.15)) },
];

fn graphics_defaults_expected(project_file: &Path) -> GraphicsDefaults {
    let json: Option<serde_json::Value> = fs::read_to_string(project_file).ok().and_then(|text| serde_json::from_str(&text).ok());
    let defaults = json.as_ref().and_then(|json| json.pointer("/board/design_settings/defaults"));
    let number = |key: &str, default: f64| defaults.and_then(|defaults| defaults.get(key)).and_then(serde_json::Value::as_f64).unwrap_or(default);
    let flag = |key: &str, default: bool| defaults.and_then(|defaults| defaults.get(key)).and_then(serde_json::Value::as_bool).unwrap_or(default);
    let nanometres = |mm: f64| ct::Distance { value_nm: (mm * 1e6).round() as i64 };
    let layers = CLASSES
        .iter()
        .map(|keys| {
            let (size_h, size_v, thickness, italic, upright) = match keys.text {
                Some((prefix, size, thickness)) => (
                    number(&format!("{prefix}_text_size_h"), size),
                    number(&format!("{prefix}_text_size_v"), size),
                    number(&format!("{prefix}_text_thickness"), thickness),
                    flag(&format!("{prefix}_text_italic"), false),
                    flag(&format!("{prefix}_text_upright"), true),
                ),
                None => (1.0, 1.0, 0.15, false, false),
            };
            BoardLayerGraphicsDefaults {
                layer: keys.class as i32,
                line_thickness: Some(nanometres(number(keys.line.0, keys.line.1))),
                text: Some(ct::TextAttributes {
                    size: Some(ct::Vector2 { x_nm: nanometres(size_h).value_nm, y_nm: nanometres(size_v).value_nm }),
                    stroke_width: Some(nanometres(thickness)),
                    italic,
                    keep_upright: upright,
                    ..Default::default()
                }),
            }
        })
        .collect();
    GraphicsDefaults { layers }
}

pub fn run_board_settings(tally: &mut Tally, client: &mut RequestClient, name: &str, snapshot: &Snapshot, token: &str) {
    let mut send = |label: &str, bytes: Vec<u8>, expected| {
        let got = client.request(&bytes).unwrap_or_else(|e| panic!("{name}: {label}: {e}"));
        tally.response(name, label, &got, &expected);
    };
    let expected = graphics_defaults_expected(&snapshot.path.with_extension("kicad_pro"));
    let get = bc::GetGraphicsDefaults { board: Some(pcb_document(snapshot)) };
    send("GetGraphicsDefaults", request(token, &get), ok(token, &bc::GraphicsDefaultsResponse { defaults: Some(expected) }));
    let other = ct::DocumentSpecifier {
        r#type: ct::DocumentType::DoctypePcb as i32,
        project: None,
        identifier: Some(ct::document_specifier::Identifier::BoardFilename("other.kicad_pcb".to_string())),
    };
    let get_other = bc::GetGraphicsDefaults { board: Some(other) };
    send("GetGraphicsDefaults (other board)", request(token, &get_other), error(token, ApiStatusCode::AsBadRequest, "the requested document other.kicad_pcb is not open"));
}

struct ExpectedLayer {
    kind: BoardStackupLayerType,
    layer: i32,
    thickness: i64,
    user_name: String,
}

fn stackup_kind(kind: &str) -> BoardStackupLayerType {
    match kind {
        "copper" => BoardStackupLayerType::BsltCopper,
        "core" | "prepreg" => BoardStackupLayerType::BsltDielectric,
        "Top Solder Mask" | "Bottom Solder Mask" => BoardStackupLayerType::BsltSoldermask,
        "Top Silk Screen" | "Bottom Silk Screen" => BoardStackupLayerType::BsltSilkscreen,
        "Top Solder Paste" | "Bottom Solder Paste" => BoardStackupLayerType::BsltSolderpaste,
        _ => BoardStackupLayerType::BsltUnknown,
    }
}

pub fn run_stackup(tally: &mut Tally, client: &mut RequestClient, name: &str, snapshot: &Snapshot, token: &str) {
    let get = bc::GetBoardStackup { board: Some(pcb_document(snapshot)) };
    let bytes = client.request(&request(token, &get)).unwrap_or_else(|e| panic!("{name}: GetBoardStackup: {e}"));
    let Ok(text) = fs::read_to_string(&snapshot.path) else { return };
    let Ok(root) = kelvin_engine::sexpr::parse(&text) else { return };
    let top = if root.name().is_empty() { root.children().next().unwrap_or(&root) } else { &root };
    let stackup = top.child("setup").and_then(|setup| setup.child("stackup"));
    let decoded = prost::Message::decode(bytes.as_slice()).ok().and_then(|response: kelvin_api::kiapi::common::ApiResponse| response.message).and_then(|any| kelvin_api::utils::unpack_any::<bc::BoardStackupResponse>(&any));
    let Some(response) = decoded.and_then(|response| response.stackup) else {
        tally.check(name, "GetBoardStackup", false, || "no stackup in the response".to_string());
        return;
    };
    let Some(stackup) = stackup else {
        tally.check(name, "GetBoardStackup (default stackup has layers)", !response.layers.is_empty(), || "no layers".to_string());
        return;
    };
    let mut expected = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for layer in stackup.children().filter(|layer| layer.name() == "layer") {
        let layer_name = layer.atom(0).map(|atom| atom.text().into_owned()).unwrap_or_default();
        let kind_name = layer.child("type").and_then(|child| child.atom(0)).map(|atom| atom.text().into_owned()).unwrap_or_default();
        if !matches!(kind_name.as_str(), "core" | "prepreg") && !seen.insert(layer_name.clone()) {
            break;
        }
        let kind = layer.child("type").and_then(|child| child.atom(0)).map(|atom| atom.text().into_owned()).unwrap_or_default();
        let kind = stackup_kind(&kind);
        let thickness = layer.child("thickness").and_then(|child| child.atom(0)).and_then(|atom| atom.f64()).unwrap_or(0.0);
        let id = if kind == BoardStackupLayerType::BsltDielectric { kelvin_engine::pcb::layer::UNDEFINED_LAYER } else { layer_id(&snapshot.board, &layer_name) };
        let user_name = if kind == BoardStackupLayerType::BsltDielectric { String::new() } else { snapshot.board.layer_name(id) };
        expected.push(ExpectedLayer { kind, layer: kelvin_api::enums::layer_to_proto(id), thickness: (thickness * 1e6).round() as i64, user_name });
    }
    let got: Vec<(i32, i32, i64, String)> =
        response.layers.iter().map(|layer| (layer.r#type, layer.layer, layer.thickness.as_ref().map_or(0, |d| d.value_nm), layer.user_name.clone())).collect();
    let want: Vec<(i32, i32, i64, String)> = expected.iter().map(|layer| (layer.kind as i32, layer.layer, layer.thickness, layer.user_name.clone())).collect();
    tally.check(name, "GetBoardStackup (layers)", got == want, || format!("got {got:?}, expected {want:?}"));
    let finish = stackup.child("copper_finish").and_then(|child| child.atom(0)).map(|atom| atom.text().into_owned()).unwrap_or_else(|| "None".to_string());
    let finish_got = response.finish.as_ref().map(|finish| finish.type_name.clone()).unwrap_or_default();
    tally.check(name, "GetBoardStackup (finish)", finish_got == finish, || format!("got {finish_got:?}, expected {finish:?}"));
    let controlled = stackup.child("dielectric_constraints").and_then(|child| child.atom(0)).is_some_and(|atom| atom.raw == "yes");
    let controlled_got = response.impedance.as_ref().is_some_and(|impedance| impedance.is_controlled);
    tally.check(name, "GetBoardStackup (impedance)", controlled_got == controlled, || format!("got {controlled_got}, expected {controlled}"));
    let connector = match stackup.child("edge_connector").and_then(|child| child.atom(0)).map(|atom| atom.raw) {
        Some("yes") => BoardEdgeConnectorType::BectPlain,
        Some("bevelled") => BoardEdgeConnectorType::BectBeveled,
        _ => BoardEdgeConnectorType::BectNone,
    };
    let connector_got = response.edge.as_ref().and_then(|edge| edge.connector.as_ref()).map_or(0, |connector| connector.r#type);
    tally.check(name, "GetBoardStackup (edge connector)", connector_got == connector as i32, || format!("got {connector_got}, expected {}", connector as i32));
}
