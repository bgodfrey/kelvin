use kelvin_ax::attach::tool_name;
use kelvin_engine::core::{COMMANDS, FileArg, PROJECT_OPS, QUERIES, ROUTE_STEPS, VCS_COMMANDS, VCS_QUERIES};
use serde_json::{Value, json};

use super::{Tool, list_entry};

const SHORT_LIST: usize = 12;
const SUGGESTIONS: usize = 5;
const ECHO_CHARS: usize = 32;
const NAME_BYTES: usize = 128;
pub(crate) const PAGE_KEY: &str = "dev.trykelvin/tools";
const PAGE_LIMIT: u64 = 100;
const PAGE_LIMIT_MAX: u64 = 500;

enum Surface {
    Do,
    Legacy,
    Full,
    Other,
}

enum Operation {
    Command(&'static str),
    Query(&'static str),
    Else(&'static str),
}

fn surface<S>(tools: &[Tool<S>]) -> Surface {
    let has = |name: &str| tools.iter().any(|tool| tool.name == name);
    if has("do") {
        Surface::Do
    } else if has("apply_batch") {
        Surface::Full
    } else if has("edit") {
        Surface::Legacy
    } else {
        Surface::Other
    }
}

fn normalized(name: &str) -> Option<String> {
    if name.len() > NAME_BYTES {
        return None;
    }
    let lower = name.trim().to_ascii_lowercase();
    let bare = ["mcp__kelvin__", "kelvin.", "kelvin:", "kelvin/"].iter().find_map(|prefix| lower.strip_prefix(prefix)).unwrap_or(&lower);
    Some(bare.replace(['.', '-', ' ', '/'], "_"))
}

fn echo(name: &str) -> String {
    match name.char_indices().nth(ECHO_CHARS) {
        Some((cut, _)) => format!("{}…", &name[..cut]),
        None => name.to_owned(),
    }
}

fn names<S>(tools: &[Tool<S>]) -> String {
    tools.iter().map(|tool| tool.name.as_str()).collect::<Vec<_>>().join(", ")
}

fn words(name: &str) -> Vec<&str> {
    let mut words: Vec<&str> = name.split('_').collect();
    words.sort_unstable();
    words
}

fn same<'a, S>(tools: &'a [Tool<S>], wanted: &str) -> Option<&'a str> {
    let exact = tools.iter().find(|tool| tool.name.eq_ignore_ascii_case(wanted));
    exact.or_else(|| tools.iter().find(|tool| words(&tool.name) == words(wanted))).map(|tool| tool.name.as_str())
}

fn operation(wanted: &str) -> Option<Operation> {
    let matches = |name: &&'static str| tool_name(name) == wanted;
    COMMANDS
        .iter()
        .map(|def| def.name)
        .find(matches)
        .map(Operation::Command)
        .or_else(|| QUERIES.iter().map(|def| def.name).find(matches).map(Operation::Query))
        .or_else(|| {
            let rest = VCS_QUERIES.iter().map(|def| def.name).chain(VCS_COMMANDS.iter().map(|def| def.name));
            rest.chain(PROJECT_OPS.iter().map(|def| def.name)).chain(ROUTE_STEPS.iter().map(|def| def.name)).find(matches).map(Operation::Else)
        })
}

fn elsewhere<S>(tools: &[Tool<S>], wanted: &str) -> Option<String> {
    let surface = surface(tools);
    let word = match (&surface, wanted) {
        (Surface::Do, "save") => Some("To save, call `do` with {\"save\":true}"),
        (Surface::Do, "undo") => Some("To undo, call `do` with {\"undo\":\"undo\"}"),
        (Surface::Do, "redo") => Some("To redo, call `do` with {\"undo\":\"redo\"}"),
        (Surface::Do, "edit" | "apply_batch") => Some("To change the design, call `do` with {\"plan\":[{\"command\":…,\"args\":{…}}]}"),
        (Surface::Do, "preview" | "preview_batch") => Some("To preview, call `do` with {\"plan\":[…],\"preview\":true}"),
        (Surface::Do, "execute") => Some("To run JavaScript, call `do` with {\"code\":…}"),
        (Surface::Do, "plugin") => Some("For plugins, call `do` with {\"plugin\":{\"action\":\"list\"}}"),
        (Surface::Do, "check") => Some("To check the design, call `open` with check: true"),
        (Surface::Do, "summary") => Some("For the design summary, call `open`"),
        (Surface::Full, "do") => Some("This session has no `do`: `apply_batch` runs commands and `execute` runs JavaScript"),
        (Surface::Full, "edit") => Some("To change the design, call `apply_batch` with {\"calls\":[{\"command\":…,\"args\":{…}}]}"),
        (Surface::Legacy, "do") => Some("This session has no `do`: `edit` runs commands and `execute` runs JavaScript"),
        (Surface::Legacy, "apply_batch") => Some("To change the design, call `edit` with {\"calls\":[{\"command\":…,\"args\":{…}}]}"),
        _ => None,
    };
    if let Some(word) = word {
        return Some(word.to_owned());
    }
    let operation = operation(wanted)?;
    if let Operation::Query(name) = &operation
        && QUERIES.iter().any(|op| op.name == *name && kelvin_engine::ax::needs_plan(op.name, op.effects, op.args))
    {
        return match surface {
            Surface::Do => Some(format!("Run `{name}` as a step in `do` with plan: [{{command: {name:?}, args: {{…}}}}]")),
            Surface::Legacy => Some(format!("Use `{name}` in a default MCP `do` plan. The legacy script cannot run it")),
            _ => None,
        };
    }
    match (surface, operation) {
        (Surface::Do, Operation::Command(name)) => Some(format!("`{name}` is an edit command, not a tool: call `do` with {{\"plan\":[{{\"command\":\"{name}\",\"args\":{{…}}}}]}}")),
        (Surface::Legacy, Operation::Command(name)) => Some(format!("`{name}` is an edit command, not a tool: call `edit` with {{\"calls\":[{{\"command\":\"{name}\",\"args\":{{…}}}}]}}")),
        (Surface::Do, Operation::Query(name)) => Some(format!("`{name}` is a query, not a tool: call `do` with {{\"code\":\"return kelvin.query('{name}', {{}})\"}}")),
        (Surface::Legacy, Operation::Query(name)) => Some(format!("`{name}` is a query, not a tool: call `execute` with {{\"code\":\"return kelvin.query('{name}', {{}})\"}}")),
        (Surface::Do | Surface::Legacy, Operation::Else(name)) => Some(format!("`{name}` is not a tool here: `search` with {{\"query\":\"{name}\"}} says how to call it")),
        (Surface::Full | Surface::Other, _) => None,
    }
}

fn distance(one: &[u8], other: &[u8]) -> usize {
    let width = other.len() + 1;
    let mut table = vec![0; (one.len() + 1) * width];
    for row in 0..=one.len() {
        for column in 0..width {
            table[row * width + column] = if row == 0 || column == 0 {
                row + column
            } else {
                let changed = usize::from(one[row - 1] != other[column - 1]);
                let mut best = (table[(row - 1) * width + column] + 1).min(table[row * width + column - 1] + 1).min(table[(row - 1) * width + column - 1] + changed);
                if row > 1 && column > 1 && one[row - 1] == other[column - 2] && one[row - 2] == other[column - 1] {
                    best = best.min(table[(row - 2) * width + column - 2] + 1);
                }
                best
            };
        }
    }
    table[table.len() - 1]
}

fn close<'a, S>(tools: &'a [Tool<S>], wanted: &str) -> Vec<&'a str> {
    let reach = (wanted.len() / 4).clamp(1, 3);
    let mut found: Vec<(usize, usize, &str)> = tools
        .iter()
        .filter_map(|tool| {
            let name = tool.name.as_str();
            let longer = name.len().abs_diff(wanted.len());
            let typed = (longer <= reach).then(|| distance(wanted.as_bytes(), name.as_bytes())).filter(|typed| *typed <= reach);
            let part = wanted.len() >= 4 && name.len() >= 4 && (name.contains(wanted) || wanted.contains(name));
            Some((typed.or(part.then_some(reach + 1))?, longer, name))
        })
        .collect();
    found.sort_unstable();
    found.into_iter().take(SUGGESTIONS).map(|(_, _, name)| name).collect()
}

fn suggestion<S>(tools: &[Tool<S>], name: &str) -> Option<String> {
    let wanted = normalized(name)?;
    if let Some(found) = same(tools, &wanted) {
        return Some(format!("Did you mean `{found}`?"));
    }
    if let Some(route) = elsewhere(tools, &wanted) {
        return Some(format!("{route}."));
    }
    let close = close(tools, &wanted);
    (!close.is_empty()).then(|| format!("Did you mean `{}`?", close.join("`, `")))
}

pub(super) fn unknown<S>(tools: &[Tool<S>], name: &str) -> String {
    let hint = suggestion(tools, name);
    let name = echo(name);
    if tools.len() <= SHORT_LIST {
        let hint = hint.map(|hint| format!("{hint} ")).unwrap_or_default();
        return format!("unknown tool: {name}. {hint}The tools of this session are: {}. Call one of those", names(tools));
    }
    let hint = hint.unwrap_or_else(|| {
        let starts: Vec<&str> = ["open", "save", "apply_batch", "execute"].into_iter().filter(|start| tools.iter().any(|tool| tool.name == *start)).collect();
        format!("No name is close. Common starting points: {}.", starts.join(", "))
    });
    format!("unknown tool: {name}. {hint} Nothing was run. See tools/list for all {} tools of this session", tools.len())
}

pub(super) fn unnamed<S>(tools: &[Tool<S>], params: &Value) -> String {
    let misplaced = [("params.tool", &params["tool"]), ("params.toolName", &params["toolName"]), ("params.arguments.name", &params["arguments"]["name"])]
        .into_iter()
        .find_map(|(place, given)| same(tools, &normalized(given.as_str()?)?).map(|found| format!(" `{found}` was sent as {place}; send it as params.name.")));
    let listed = if tools.len() <= SHORT_LIST { format!("The tools of this session are: {}", names(tools)) } else { format!("See tools/list for all {} tools of this session", tools.len()) };
    format!("tools/call needs params.name, a string.{} {listed}", misplaced.unwrap_or_default())
}

fn reads_only(name: &str) -> bool {
    QUERIES.iter().any(|def| def.effects.is_empty() && def.args.iter().all(|arg| arg.file != Some(FileArg::Target)) && tool_name(def.name) == name)
}

fn entry<S>(tool: &Tool<S>, full: bool) -> Value {
    let mut entry = list_entry(tool);
    if full && reads_only(&tool.name) {
        entry["annotations"] = json!({ "readOnlyHint": true, "openWorldHint": false });
    }
    entry
}

struct Page {
    prefix: String,
    offset: usize,
    limit: usize,
}

fn page(params: &Value) -> Result<Option<Page>, String> {
    let cursor = &params["cursor"];
    if !cursor.is_null() {
        let parsed = cursor.as_str().and_then(|text| {
            let mut parts = text.splitn(3, ':');
            let offset = parts.next()?.parse::<usize>().ok()?;
            let limit = parts.next()?.parse::<usize>().ok().filter(|limit| (1..=PAGE_LIMIT_MAX).contains(&(*limit as u64)))?;
            Some(Page { prefix: parts.next()?.to_owned(), offset, limit })
        });
        return parsed.map(Some).ok_or_else(|| "tools/list: invalid cursor; send back nextCursor unchanged".to_owned());
    }
    let asked = &params["_meta"][PAGE_KEY];
    if asked.is_null() {
        return Ok(None);
    }
    let fields = asked.as_object().filter(|fields| fields.keys().all(|key| key == "prefix" || key == "limit"));
    let prefix = fields.and_then(|fields| fields.get("prefix").map_or(Some(""), Value::as_str));
    let limit = fields.and_then(|fields| fields.get("limit").map_or(Some(PAGE_LIMIT), Value::as_u64)).filter(|limit| (1..=PAGE_LIMIT_MAX).contains(limit));
    match (prefix, limit) {
        (Some(prefix), Some(limit)) => Ok(Some(Page { prefix: prefix.to_owned(), offset: 0, limit: limit as usize })),
        _ => Err(format!("tools/list: _meta[\"{PAGE_KEY}\"] takes {{prefix?: string, limit?: 1 to {PAGE_LIMIT_MAX}}}")),
    }
}

pub(super) fn listed<S>(tools: &[Tool<S>], params: &Value) -> Result<Value, String> {
    let full = matches!(surface(tools), Surface::Full);
    let Page { prefix, offset, limit } = page(params)?.unwrap_or_else(|| Page {
        prefix: String::new(),
        offset: 0,
        limit: if full { 32 } else { tools.len() },
    });
    let mut matched = tools.iter().filter(|tool| tool.name.starts_with(&prefix)).skip(offset).peekable();
    let entries: Vec<Value> = matched.by_ref().take(limit).map(|tool| entry(tool, full)).collect();
    let mut reply = json!({ "tools": entries });
    if matched.peek().is_some() {
        reply["nextCursor"] = json!(format!("{}:{limit}:{prefix}", offset + limit));
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{listed, unknown};
    use crate::mcp::{Tool, serve};
    use crate::session::Session;

    #[test]
    fn an_unknown_name_never_grows_the_reply_or_runs_the_near_tool() {
        fn counts(session: &mut i64, _: &str, _: Value) -> Result<crate::mcp::ToolOutput, String> {
            *session += 1;
            Ok(crate::mcp::ToolOutput::default())
        }
        let huge = "x".repeat(1 << 20);
        assert!(unknown(&crate::session::tools(), &huge).len() <= 600);
        assert!(unknown(&crate::surface::tools(), &huge).len() <= 600);
        let tools = [Tool { name: "item_delete".to_owned(), title: "", description: String::new(), input_schema: json!({ "type": "object" }), hints: crate::mcp::Hints::unspecified(), call: counts }];
        let input = [r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"item.delete"}}"#, r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"tool":"item_delete"}}"#].join("\n");
        let (mut calls, mut output) = (0, Vec::new());
        serve(&mut calls, &tools, "", input.as_bytes(), &mut output).unwrap();
        let replies: Vec<Value> = String::from_utf8(output).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert_eq!(calls, 0);
        assert_eq!(replies[0]["result"]["isError"], true);
        assert!(replies[0]["result"]["content"][0]["text"].as_str().unwrap().contains("Did you mean `item_delete`"), "{replies:?}");
        assert_eq!(replies[1]["error"]["code"], -32602);
        assert!(replies[1]["error"]["message"].as_str().unwrap().contains("`item_delete` was sent as params.tool"), "{replies:?}");
    }

    fn all_entries(tools: &[Tool<Session>]) -> Vec<Value> {
        let mut params = Value::Null;
        let mut entries = Vec::new();
        loop {
            let page = listed(tools, &params).unwrap();
            let rows = page["tools"].as_array().unwrap();
            assert!(!rows.is_empty() && rows.len() <= 32);
            entries.extend_from_slice(rows);
            assert!(entries.len() <= tools.len());
            let Some(cursor) = page.get("nextCursor") else { return entries };
            params = json!({ "cursor": cursor });
        }
    }

    #[test]
    fn only_effect_free_queries_of_the_full_list_say_read_only() {
        let listed_of = |tools: &[Tool<Session>]| listed(tools, &Value::Null).unwrap()["tools"].as_array().unwrap().clone();
        let full = all_entries(&crate::session::tools());
        let hint = |name: &str| full.iter().find(|tool| tool["name"] == name).unwrap()["annotations"]["readOnlyHint"] == true;
        assert!(hint("items") && hint("item"));
        for changes in ["open", "save", "undo", "apply_batch", "item_move", "item_delete", "execute"] {
            assert!(!hint(changes), "{changes}");
        }
        let legacy = listed_of(&crate::session::agent_tools());
        for tool in legacy {
            let name = tool["name"].as_str().unwrap();
            assert_eq!(tool["annotations"]["readOnlyHint"] == true, matches!(name, "summary" | "check" | "search"), "{name}");
        }
    }
}
