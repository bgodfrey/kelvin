use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use kelvin_ax::attach::TOKEN_VAR;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::grade::Kicad;
use super::prng::Rng;
use super::spec::{Draft, Expect, Job};
use super::{change, review};
use crate::bench_ax::Verdict;

pub(super) mod drive;
mod host;
#[cfg(test)]
mod transport;
use host::{Endpoint, Host};

#[derive(Serialize, Deserialize)]
pub enum Kind {
    Change(change::Wanted),
    Review(review::Wanted),
}

#[derive(Serialize, Deserialize)]
pub struct Wanted {
    pub kind: Kind,
}

pub fn is_review(rng: &mut Rng) -> bool {
    rng.flip()
}

pub fn generate(rng: &mut Rng, source: Option<&Path>) -> Result<Draft, String> {
    if is_review(rng) {
        let draft = review::generate(rng, true)?;
        let Expect::Review(wanted) = draft.expect else { return Err("the review job gave no review expectation".to_string()) };
        Ok(Draft { name: draft.name, prompt: draft.prompt, expect: Expect::App(Wanted { kind: Kind::Review(wanted) }), seeding: draft.seeding })
    } else {
        let from = source.ok_or("an app change job needs --from <the run folder of a finished design job>")?;
        let draft = change::generate(from)?;
        let Expect::Change(wanted) = draft.expect else { return Err("the change job gave no change expectation".to_string()) };
        Ok(Draft { name: draft.name, prompt: draft.prompt, expect: Expect::App(Wanted { kind: Kind::Change(wanted) }), seeding: draft.seeding })
    }
}

pub fn save_review(work: &Path, answer: &Value) -> Result<(), String> {
    let Ok(reply) = serde_json::from_str::<Value>(answer.as_str().unwrap_or_default()) else { return Ok(()) };
    let (Some(report), Some(findings)) = (reply["review"].as_str(), reply["findings"].as_array()) else { return Ok(()) };
    fs::write(work.join("review.md"), report).map_err(|e| format!("save app review: {e}"))?;
    crate::bench_ax::write_json(&work.join("findings.json"), &json!(findings))
}

fn budget_text(budget_usd: f64) -> String {
    if budget_usd.fract() == 0.0 { format!("{}", budget_usd as i64) } else { format!("{budget_usd}") }
}

pub(super) fn launch(run_dir: &Path, kelvin: Option<&Path>, model: &str, budget_usd: f64) -> Result<(Host, Command), String> {
    let run = std::path::absolute(run_dir).map_err(|e| e.to_string())?;
    let kelvin = std::path::absolute(kelvin.ok_or("the app family needs --kelvin BIN")?).map_err(|e| e.to_string())?;
    if !kelvin.is_file() {
        return Err(format!("the app family needs the Kelvin CLI at {}", kelvin.display()));
    }
    let (host, endpoint) = Host::start(&run, &kelvin)?;
    let command = launch_command(&run, &kelvin, model, budget_usd, endpoint)?;
    Ok((host, command))
}

fn launch_command(run_dir: &Path, kelvin: &Path, model: &str, budget_usd: f64, endpoint: Endpoint) -> Result<Command, String> {
    let work = run_dir.join("work");
    let config = run_dir.join("mcp.json");
    let run = format!("bench-{}", endpoint.port);
    let env = json!({"KELVIN_AGENT_NAME": "Claude", "KELVIN_AGENT_RUN": run, "KELVIN_OFFLINE": "1"});
    let servers = json!({"mcpServers": {"kelvin": {"type": "stdio", "command": kelvin, "args": ["mcp", "--attach", endpoint.port.to_string()], "env": env}}});
    crate::bench_ax::write_json(&config, &servers)?;
    let program = std::env::var_os("BENCH_AX_CLAUDE").map_or_else(|| PathBuf::from("claude"), PathBuf::from);
    let mut command = Command::new(program);
    command
        .current_dir(&work)
        .env(TOKEN_VAR, endpoint.token)
        .env("KELVIN_AGENT_NAME", "Claude")
        .env("KELVIN_AGENT_RUN", run)
        .env_remove("KELVIN_MCP_TOOLS")
        .env_remove("KELVIN_MCP_INSTRUCTIONS")
        .env_remove("KELVIN_ATTACH_PORT")
        .args(["-p", "--model", model, "--output-format", "stream-json", "--verbose", "--setting-sources", "user", "--mcp-config"])
        .arg(&config)
        .args(["--strict-mcp-config", "--no-session-persistence", "--max-budget-usd", &budget_text(budget_usd), "--tools", "", "--allowedTools", "mcp__kelvin", "--append-system-prompt", kelvin_ax::attach::BRIEF])
        .env("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1");
    Ok(command)
}

pub fn grade(kicad: &Kicad, work: &Path, seed: &Path, job: &Job, wanted: &Wanted) -> Result<(Vec<Verdict>, Value), String> {
    match &wanted.kind {
        Kind::Change(wanted) => Ok((super::grade::change_checks(kicad, work, &job.name, wanted)?, Value::Null)),
        Kind::Review(wanted) => super::grade::review_checks(kicad, job, seed, work, wanted),
    }
}
