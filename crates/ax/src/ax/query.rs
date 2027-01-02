use super::{format_of, syntax_of, with_choices, ARG_NAMES, AxError, CommandError, DEFAULT_QUERY_LIMIT, Deserialize, Engine, Fault, Format, Hint, Out, Query, Reply, Syntax, Value, facade, json, parse, search_names, trimmed};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QueryArgs {
    name: String,
    project: Option<String>,
    #[serde(default)]
    from: Option<usize>,
    #[serde(default)]
    args: Value,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    write: Option<String>,
}

fn missing_query(name: &str, given: &Value) -> AxError {
    let error = AxError::new(Fault::NotFound, Some(name), "no engine query has this name", "");
    if let Some(kind) = search_names::collection(name)
        && let Ok(query) = Query::deserialize(given)
        && query.kind.is_none()
        && let Some(fields) = given.as_object()
    {
        let mut hint = Hint::new("find", "list matching design items").arg("kind", kind.singular());
        for (field, value) in fields {
            if let Some(key) = ARG_NAMES.iter().find(|key| **key == field) {
                hint = hint.arg(key, value.clone());
            }
        }
        return AxError { hint: "use find for design items".into(), ..error }.then(hint);
    }
    facade::unknown_name(error, name, "query")
}

pub(super) fn query(engine: &Engine, args: Value, out: Out) -> Result<Reply, AxError> {
    query_by(engine, args, out, &|name, args| engine.query(name, args))
}

pub fn simulation(engine: &Engine, mut args: Value, syntax: Syntax, stop: &dyn Fn() -> bool) -> Result<Reply, String> {
    let syntax = syntax_of(&mut args, syntax);
    let format = format_of(&mut args).map_err(|error| Out { format: Format::Toon, syntax }.error(&error))?;
    let out = Out { format, syntax };
    let given = args.clone();
    query_by(engine, args, out, &|name, args| kelvin_plugins::apart::query(engine, name, args, stop)).map_err(|error| out.error(&with_choices("query", &given, error)))
}

fn query_by(engine: &Engine, args: Value, out: Out, run: &dyn Fn(&str, &Value) -> Result<Value, CommandError>) -> Result<Reply, AxError> {
    let args: QueryArgs = parse("query", args)?;
    if args.limit == Some(0) {
        return Err(AxError::argument("limit", "the limit is 1 or more", format!("leave it out for {DEFAULT_QUERY_LIMIT}")));
    }
    let mut given = if args.args.is_null() { json!({}) } else { args.args };
    let rows = kelvin_engine::core::queries::page_rows(&args.name);
    let native_page = rows.is_some();
    let automatic = out.syntax == Syntax::Shell && out.format == Format::Toon && args.limit.is_none()
        && args.from.is_none() && (!native_page || given.get("limit").is_none() && given.get("offset").is_none());
    if native_page && let Some(map) = given.as_object_mut() {
        for (name, amount) in [("offset", args.from), ("limit", args.limit)] {
            if let Some(amount) = amount {
                if map.get(name).is_some_and(|existing| existing != &json!(amount)) {
                    return Err(AxError::argument(name, "two different page bounds", "pass the page bounds once, either in args or with the query"));
                }
                map.insert(name.into(), json!(amount));
            }
        }
        map.entry("limit").or_insert(json!(DEFAULT_QUERY_LIMIT));
    }
    let Some(op) = kelvin_plugins::operation(&args.name) else { return Err(missing_query(&args.name, &given)) };
    if out.syntax == Syntax::Shell
        && (op.command || !op.effects.is_empty() || op.args.iter().any(|arg| arg.file.is_some()) || kelvin_plugins::level_for(&op, &given) != kelvin_plugins::Level::Read)
    {
        return Err(AxError::new(Fault::Refused, Some(&args.name), "ax query only reads the open design", "look up the operation with kelvin ax search and use its documented interface"));
    }
    if args.write.is_some() {
        return Err(AxError::new(Fault::Refused, Some(&args.name), "an agent attached to the desktop app cannot write this file", "leave out path to read the text, or run the plan in a standalone session"));
    }
    let resolved = engine.ax().resolve_query(&args.name, &given)?;
    let value = run(&args.name, &resolved).map_err(|error| match error {
        CommandError::UnknownCommand(_) => missing_query(&args.name, &given),
        CommandError::Argument { name, reason } => AxError::argument(&name, reason, "search lists the arguments").then(Hint::new("search", "the arguments of the query").arg("query", args.name.as_str()).arg("prose", true)),
        CommandError::Arguments(problems) => AxError::arguments(&args.name, problems, "search lists the arguments").then(Hint::new("search", "the arguments of the query").arg("query", args.name.as_str()).arg("prose", true)),
        other => AxError::new(Fault::Refused, Some(&args.name), other.to_string(), "fix the arguments and call again"),
    })?;
    let mut value = facade::answer(&args.name, &resolved, value);
    if let Some(fields) = value.as_object_mut() {
        fields.insert("measured_from".into(), json!(facade::Measurement::of(engine)));
    }
    let hint = |why, request| {
        let hint = Hint::new("query", why).arg("name", args.name.as_str()).arg("args", request);
        match (&args.project, out.syntax) {
            (Some(project), Syntax::Shell) => hint.arg("project", project.as_str()),
            _ => hint,
        }
    };
    if automatic && args.name == "setup" && given["page"] == "board_stackup"
        && let Some(items) = value["items"].as_array_mut()
    {
        let total = items.len();
        items.retain(|item| item["enabled"] != false);
        let disabled = total - items.len();
        if disabled > 0 {
            value["disabled_omitted"] = json!(disabled);
            let all = hint("include disabled layers and dielectrics", given).arg("limit", total);
            return Ok(Reply::text(out.text(&value, &[all])));
        }
    }
    let limit = if automatic { text_limit(&value) } else { args.limit.unwrap_or(DEFAULT_QUERY_LIMIT) };
    if let Some(key) = rows {
        if automatic && let Some(items) = value.get_mut(key).and_then(Value::as_array_mut) && items.len() > limit {
            items.truncate(limit);
            value["next_offset"] = json!(limit);
            given["limit"] = json!(limit);
        }
        let mut next = Vec::new();
        if let Some(offset) = value.get("next_offset") {
            given["offset"] = offset.clone();
            next.push(hint("read the next rows", given));
        }
        return Ok(Reply::text(out.text(&value, &next)));
    }
    let from = args.from.unwrap_or(0);
    let (value, cut) = trimmed(value, from, limit);
    let next = if cut {
        vec![hint("read the next rows", given).arg("limit", limit).arg("from", from.saturating_add(limit))]
    } else { Vec::new() };
    Ok(Reply::text(out.text(&value, &next)))
}

fn text_limit(value: &Value) -> usize {
    fn weigh(value: &Value, costs: &mut [usize]) {
        match value {
            Value::Object(fields) => {
                for child in fields.values() {
                    weigh(child, costs);
                }
            }
            Value::Array(rows) => {
                for (row, cost) in rows.iter().zip(costs) {
                    *cost += kelvin_engine::ax::toon::to_string(row).len() + 4;
                }
            }
            _ => {}
        }
    }
    let mut costs = [0; DEFAULT_QUERY_LIMIT];
    weigh(value, &mut costs);
    let mut remaining = kelvin_engine::ax::budget::SUMMARY_BYTES;
    costs.iter().position(|&size| {
        remaining = remaining.saturating_sub(size);
        remaining == 0
    }).unwrap_or(DEFAULT_QUERY_LIMIT).max(1)
}
