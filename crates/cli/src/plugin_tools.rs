use kelvin_ax::ax;
use kelvin_ax::codemode::{self, EXECUTE, PLUGIN};
use serde_json::Value;

use crate::mcp::{Hints, Tool, ToolOutput};
use crate::session::Session;

pub fn tools() -> Vec<Tool<Session>> {
    vec![
        Tool { name: "execute".to_owned(), title: "Execute", description: EXECUTE.to_owned(), input_schema: codemode::execute_schema(), hints: Hints::unspecified(), call: execute },
        Tool { name: "plugin".to_owned(), title: "Plugin", description: PLUGIN.to_owned(), input_schema: codemode::plugin_schema(), hints: Hints::unspecified(), call: plugin },
    ]
}

fn output(reply: ax::Reply) -> ToolOutput {
    ToolOutput { text: reply.text, png_base64: reply.images.iter().map(|png| ax::base64(png)).collect() }
}

fn execute(session: &mut Session, _: &str, args: Value) -> Result<ToolOutput, String> {
    if args["preview"] != true {
        session.recovery.before_write()?;
    }
    let reply = codemode::execute(&mut session.plugins, session.engine.as_mut(), args, session.access.level()).map(output)?;
    let Some(project) = session.plugins.imported.take() else { return Ok(reply) };
    let syntax = session.syntax;
    session.open_claimed(Some(project.clone()), || kelvin_ax::ax::open(serde_json::json!({ "path": project }), syntax))?;
    Ok(reply)
}

fn plugin(session: &mut Session, _: &str, args: Value) -> Result<ToolOutput, String> {
    if args["preview"] != true {
        session.recovery.before_write()?;
    }
    codemode::plugin(&mut session.plugins, session.engine.as_mut(), args, session.access.level()).map(output)
}
