use serde_json::Value;

pub fn sound(name: &str, reply: &Value) -> bool {
    let texts = |of: &Value, keys: &[&str]| keys.iter().all(|key| of[key].is_string());
    let list = |of: &Value, key: &str, fits: &dyn Fn(&Value) -> bool| of[key].as_array().is_some_and(|items| items.iter().all(fits));
    let sample = |value: &Value| value.is_number() || value.is_null();
    let length = |of: &Value, key: &str| of[key].as_array().map_or(0, Vec::len);
    let trace = |of: &Value| {
        let named = texts(of, &["command", "type", "signal", "vector", "x_axis", "y_unit"]);
        named && list(of, "x", &sample) && list(of, "y", &sample) && length(of, "y") >= length(of, "x")
    };
    let valued = |of: &Value, name: &str| of[name].is_string() && of.get("value").is_some_and(sample);
    match name {
        "sim.signals" => texts(reply, &["command", "type"]) && list(reply, "signals", &Value::is_string),
        "sim.trace" => trace(reply),
        "sim.run" => {
            texts(reply, &["command", "type", "analysis", "plot", "x_axis", "netlist", "log"])
                && ["vectors", "signals", "problems", "tuner_messages"].iter().all(|key| list(reply, key, &Value::is_string))
                && list(reply, "traces", &trace)
                && list(reply, "operating_points", &|point| valued(point, "signal"))
                && list(reply, "measurements", &|row| valued(row, "expr"))
                && list(reply, "integrated_noise", &|row| valued(row, "vector"))
        }
        "kelvin.sim.run" => {
            let point = |pair: &Value| pair.as_array().is_some_and(|pair| pair.len() == 2 && pair.iter().all(Value::is_number));
            texts(reply, &["command", "type"])
                && reply["ok"].is_boolean()
                && list(reply, "problems", &Value::is_string)
                && list(reply, "operating_points", &|point| valued(point, "name"))
                && list(reply, "measurements", &|row| valued(row, "expr"))
                && list(reply, "traces", &|trace| trace["signal"].is_string() && (trace.get("points").is_none() || list(trace, "points", &point)))
        }
        _ => true,
    }
}
