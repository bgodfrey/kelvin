// Port of KiCad 10.0.8 common/api/api_handler_common.cpp, with FindKicadFile of common/gestfich.cpp.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kelvin_engine::core::{Call, Engine};
use kelvin_engine::drawing_sheet::{Clock, ProjectVars};
use kelvin_engine::font::strings::{expand_text_vars, ExpandFlags};
use kelvin_engine::jobs::expand_env_substitutions;
use kelvin_engine::project::{user_settings_dir, Project};
use kelvin_engine::text_eval::vcs;

use crate::editor::apply_as;
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::project as cp;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::{ApiRequest, ApiResponseStatus, ApiStatusCode};
use crate::server::{bad_request, run, status, unhandled, ApiResult};

pub const KICAD_VERSION: (u32, u32, u32) = (10, 0, 8);

pub struct CommonHandler;

impl CommonHandler {
    pub fn new() -> CommonHandler {
        CommonHandler
    }

    pub fn handle(&mut self, type_name: &str, request: &ApiRequest, engine: &mut Engine) -> Option<ApiResult> {
        Some(match type_name {
            "kiapi.common.commands.GetVersion" => run(request, |_, _: cmd::GetVersion| Ok(handle_get_version())),
            "kiapi.common.commands.GetKiCadBinaryPath" => run(request, |_, request: cmd::GetKiCadBinaryPath| Ok(handle_get_kicad_binary_path(&request))),
            "kiapi.common.commands.Ping" => run(request, |_, _: cmd::Ping| Ok(())),
            "kiapi.common.commands.ExpandTextVariables" => run(request, |_, request: cmd::ExpandTextVariables| handle_expand_text_variables(engine, &request)),
            "kiapi.common.commands.GetPluginSettingsPath" => run(request, |_, request: cmd::GetPluginSettingsPath| handle_get_plugin_settings_path(&request)),
            "kiapi.common.commands.GetNetClasses" => run(request, |_, request: cmd::GetNetClasses| {
                crate::backplane::check_project(engine, request.project.as_ref(), true)?;
                Ok(crate::net_classes::handle_get_net_classes(engine))
            }),
            "kiapi.common.commands.SetNetClasses" => run(request, |client, request: cmd::SetNetClasses| {
                crate::backplane::check_project(engine, request.project.as_ref(), true)?;
                crate::net_classes::handle_set_net_classes(engine, client, &request)
            }),
            "kiapi.common.commands.GetTextExtents" => run(request, |_, request: cmd::GetTextExtents| crate::text::handle_get_text_extents(&request)),
            "kiapi.common.commands.GetTextAsShapes" => run(request, |_, request: cmd::GetTextAsShapes| crate::text::handle_get_text_as_shapes(&request)),
            "kiapi.common.commands.GetTextVariables" => run(request, |_, request: cmd::GetTextVariables| handle_get_text_variables(engine, &request)),
            "kiapi.common.commands.SetTextVariables" => run(request, |client, request: cmd::SetTextVariables| handle_set_text_variables(engine, client, &request)),
            _ => return None,
        })
    }
}

fn handle_get_version() -> cmd::GetVersionResponse {
    if kelvin_engine::backplane::compatible() {
        let (major, minor, patch) = crate::backplane::VERSION;
        return cmd::GetVersionResponse { version: Some(ct::KiCadVersion { major, minor, patch, full_version: crate::backplane::FULL_VERSION.to_string() }) };
    }
    let (major, minor, patch) = KICAD_VERSION;
    cmd::GetVersionResponse { version: Some(ct::KiCadVersion { major, minor, patch, full_version: format!("{major}.{minor}.{patch}") }) }
}

pub(crate) fn beside_program(running: &Path, short_name: &str) -> Option<PathBuf> {
    let own = |name: &str| running.with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    let mut candidates = vec![running.with_file_name(short_name)];
    if own("kicad-cli") == running.with_file_name(short_name) {
        candidates.push(own("kelvin"));
    }
    candidates.into_iter().find(|path| path.is_file())
}

fn find_kicad_file(short_name: &str) -> String {
    if let Some(path) = std::env::current_exe().ok().and_then(|running| beside_program(&running, short_name)) {
        return path.to_string_lossy().into_owned();
    }
    if let Some(dir) = std::env::var_os("KICAD") {
        let path = PathBuf::from(format!("{}{short_name}", dir.to_string_lossy()));
        if path.is_file() {
            return path.to_string_lossy().into_owned();
        }
    }
    if cfg!(windows) {
        return short_name.to_string();
    }
    for dir in ["/usr/bin/", "/usr/local/bin/", "/usr/local/kicad/bin/"] {
        let path = Path::new(dir).join(short_name);
        if path.is_file() {
            return path.to_string_lossy().into_owned();
        }
    }
    short_name.to_string()
}

fn handle_get_kicad_binary_path(request: &cmd::GetKiCadBinaryPath) -> cmd::PathResponse {
    let name = if cfg!(windows) {
        let stem = request.binary_name.rsplit_once('.').map_or(request.binary_name.as_str(), |(stem, _)| stem);
        format!("{stem}.exe")
    } else {
        request.binary_name.clone()
    };
    cmd::PathResponse { path: find_kicad_file(&name) }
}

fn is_project_document(document: Option<&ct::DocumentSpecifier>) -> bool {
    document.is_some_and(|document| document.r#type() == ct::DocumentType::DoctypeProject)
}

fn loaded_project<'a>(engine: &'a Engine, what: &str) -> Result<&'a Project, ApiResponseStatus> {
    engine.project.as_ref().ok_or_else(|| status(ApiStatusCode::AsNotReady, format!("no valid project is loaded, cannot {what} text variables")))
}

fn project_vars(project: &Project) -> ProjectVars {
    ProjectVars {
        name: project.name.clone(),
        text_vars: project.text_variables().into_iter().collect(),
        vcs_hash: vcs::current_hash(&project.path, false),
        vcs_short_hash: vcs::current_hash(&project.path, true),
    }
}

fn handle_expand_text_variables(engine: &Engine, request: &cmd::ExpandTextVariables) -> Result<cmd::ExpandTextVariablesResponse, ApiResponseStatus> {
    if !is_project_document(request.document.as_ref()) {
        return Err(unhandled());
    }
    let vars = engine.project.as_ref().map(project_vars).unwrap_or_default();
    let clock = Clock::now();
    let text = request
        .text
        .iter()
        .map(|source| {
            let expanded = expand_text_vars(source, Some(&|token| vars.text_var_resolver(token, &clock)), ExpandFlags::default(), 0);
            if request.expand_env_vars { expand_environment(&expanded, &vars, &clock) } else { expanded }
        })
        .collect();
    Ok(cmd::ExpandTextVariablesResponse { text })
}

pub(crate) fn expand_environment(text: &str, vars: &ProjectVars, clock: &Clock) -> String {
    let mut environment: BTreeMap<String, String> = vars.text_vars.iter().map(|(name, value)| (name.clone(), value.clone())).collect();
    for name in ["PROJECTNAME", "CURRENT_DATE", "CURRENT_TIME_HH_MM_SS", "CURRENT_TIME_LOCALE", "VCSHASH", "VCSSHORTHASH"] {
        let mut token = name.to_string();
        if vars.text_var_resolver(&mut token, clock) {
            environment.insert(name.to_string(), token);
        }
    }
    expand_env_substitutions(text, &environment)
}

fn is_valid_plugin_identifier(identifier: &str) -> bool {
    let mut parts = identifier.split('.');
    let top_level = parts.next().unwrap_or_default();
    if top_level.len() < 2 || !top_level.chars().all(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    let namespaces: Vec<&str> = parts.collect();
    let namespace = |part: &&str| {
        !part.is_empty()
            && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && !part.starts_with('-')
            && !part.ends_with('-')
    };
    namespaces.len() >= 2 && namespaces.iter().all(namespace)
}

fn handle_get_plugin_settings_path(request: &cmd::GetPluginSettingsPath) -> Result<cmd::StringResponse, ApiResponseStatus> {
    if request.identifier.is_empty() {
        return Err(bad_request("plugin identifier is missing"));
    }
    if !is_valid_plugin_identifier(&request.identifier) {
        return Err(bad_request("plugin identifier is invalid"));
    }
    let Some(settings) = user_settings_dir() else {
        return Err(bad_request("the user settings path is not available"));
    };
    let plugins = settings.join("plugins");
    std::fs::create_dir_all(&plugins).map_err(|error| bad_request(format!("could not create {}: {error}", plugins.display())))?;
    Ok(cmd::StringResponse { response: plugins.join(&request.identifier).to_string_lossy().into_owned() })
}

fn handle_get_text_variables(engine: &Engine, request: &cmd::GetTextVariables) -> Result<cp::TextVariables, ApiResponseStatus> {
    if !is_project_document(request.document.as_ref()) {
        return Err(unhandled());
    }
    let project = loaded_project(engine, "get")?;
    Ok(cp::TextVariables { variables: project.text_variables().into_iter().collect() })
}

fn handle_set_text_variables(engine: &mut Engine, client: &str, request: &cmd::SetTextVariables) -> Result<(), ApiResponseStatus> {
    if !is_project_document(request.document.as_ref()) {
        return Err(unhandled());
    }
    let mut variables = if request.merge_mode() == ct::MapMergeMode::MmmReplace {
        BTreeMap::new()
    } else {
        loaded_project(engine, "set")?.text_variables()
    };
    loaded_project(engine, "set")?;
    if let Some(given) = &request.variables {
        variables.extend(given.variables.iter().map(|(name, value)| (name.clone(), value.clone())));
    }
    let call = Call { command: "text_variables.set".to_string(), args: serde_json::json!({ "variables": variables, "validate": false }) };
    apply_as(engine, client, &[call]).map_err(|error| bad_request(error.to_string()))?;
    engine.save_project().map_err(|error| bad_request(error.to_string()))?;
    Ok(())
}
