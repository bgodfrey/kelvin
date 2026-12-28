// Port of KiCad 10.0.8 eeschema/dialogs/dialog_sim_command.cpp (parseCommand, TransferDataFromWindow, updateDCSources).

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::core::{ArgDef, ArgKind, Args, CommandError, Engine};
use crate::sch::eeschema_helpers::LoadedSchematic;
use crate::sch::netlist::spice::SpiceExporter;
use crate::sch::netlist::with_loaded;
use crate::sim::generator::SpiceGenerator;
use crate::sim::spice_value::{PFX_NONE, SpiceValue};
use crate::sim::types::DeviceType;

use super::circuit_model::{command_to_sim_type, parse_dc_command, parse_noise_command, parse_pz_command, sch_text_sim_command};
use super::queries::loaded_schematic;
use super::{SimType, type_to_name};

pub const FORM_ARGS: [ArgDef; 1] = [ArgDef::new("command", ArgKind::Text, "The SPICE command of one analysis, such as .tran 1u 10m, to read into fields. \"*\" returns a new, empty one and lists the analysis types.").required()];

pub const BUILD_ARGS: [ArgDef; 3] = [
    ArgDef::new("page", ArgKind::Text, "The analysis to build, which decides the fields that are read.").values(&["ac", "sp", "dc", "tran", "fft", "pz", "noise", "op", "custom"]).required(),
    ArgDef::new("fields", ArgKind::Json, "Pass fields.<page> from sim.command_form's reply, not all of fields: one object for the chosen page, with numbers as strings. For tran: {\"step\":\"1u\",\"final\":\"10m\",\"initial\":\"\",\"max_step\":\"\",\"uic\":false}. ac and sp: scale (dec, oct or lin), points, start, stop (sp also noise, a boolean). dc: source1, start1, stop1, incr1, and with enable2 true also source2, start2, stop2, incr2. fft: signals (a list), linearize (a boolean). pz: function (vol or cur), input, input_ref, output, output_ref, find (both, poles or zeros). noise: measured, reference, source, scale, points, start, stop, all (a boolean). custom: text. op: {}.").required(),
    ArgDef::new("previous", ArgKind::Text, "The analysis command before the edit. A built command that differs from it loses its leading and trailing white space. Left out, the result is trimmed."),
];

const TYPES: [SimType; 9] = [SimType::Op, SimType::Dc, SimType::Ac, SimType::Tran, SimType::Pz, SimType::Noise, SimType::Sp, SimType::Fft, SimType::Unknown];

fn page_of(sim_type: SimType) -> &'static str {
    match sim_type {
        SimType::Ac => "ac",
        SimType::Sp => "sp",
        SimType::Dc => "dc",
        SimType::Pz => "pz",
        SimType::Noise => "noise",
        SimType::Tran => "tran",
        SimType::Op => "op",
        SimType::Fft => "fft",
        _ => "custom",
    }
}

fn spice(text: &str) -> String {
    SpiceValue::parse(text).to_spice_string()
}

fn words(command: &str) -> Vec<&str> {
    command.split([' ', '\t', '\r', '\n']).filter(|word| !word.is_empty()).collect()
}

fn scale_of(token: &str) -> &'static str {
    ["dec", "oct", "lin"].into_iter().find(|candidate| *candidate == token).unwrap_or("dec")
}

fn default_fields() -> Value {
    json!({
        "ac": { "scale": "dec", "points": "", "start": "", "stop": "" },
        "sp": { "scale": "dec", "points": "", "start": "", "stop": "", "noise": false },
        "dc": { "type1": "V", "source1": "", "start1": "", "stop1": "", "incr1": "", "enable2": false, "type2": "V", "source2": "", "start2": "", "stop2": "", "incr2": "" },
        "tran": { "step": "", "final": "", "initial": "", "max_step": "", "uic": false },
        "fft": { "signals": [], "linearize": true },
        "pz": { "function": "vol", "input": "", "input_ref": "", "output": "", "output_ref": "", "find": "both" },
        "noise": { "measured": "", "reference": "", "source": "", "scale": "dec", "points": "", "start": "", "stop": "", "all": true },
        "op": {},
        "custom": { "text": "" },
    })
}

fn dc_source(fields: &mut Value, number: usize, params: &super::circuit_model::DcParams) {
    let dc = &mut fields["dc"];
    let kind = if params.source.eq_ignore_ascii_case("TEMP") { "TEMP".to_owned() } else { params.source.chars().next().map(String::from).unwrap_or_default() };
    dc[format!("type{number}")] = json!(kind);
    dc[format!("source{number}")] = json!(params.source);
    dc[format!("start{number}")] = json!(params.vstart.to_spice_string());
    dc[format!("stop{number}")] = json!(params.vend.to_spice_string());
    dc[format!("incr{number}")] = json!(params.vincrement.to_spice_string());
}

fn parse_command(command: &str, fields: &mut Value) {
    let tokens = words(command);
    let token = |at: usize| tokens.get(at).copied().unwrap_or_default();
    match command_to_sim_type(command) {
        SimType::Ac => {
            fields["ac"] = json!({ "scale": scale_of(&token(1).to_lowercase()), "points": token(2), "start": spice(token(3)), "stop": spice(token(4)) });
        }
        SimType::Sp => {
            fields["sp"] = json!({ "scale": scale_of(&token(1).to_lowercase()), "points": token(2), "start": spice(token(3)), "stop": spice(token(4)), "noise": tokens.len() > 5 && spice(token(5)) == "1" });
        }
        SimType::Dc => {
            if let Some((first, second)) = parse_dc_command(command) {
                dc_source(fields, 1, &first);
                if tokens.len() > 5 {
                    dc_source(fields, 2, &second);
                    fields["dc"]["enable2"] = json!(true);
                }
            }
        }
        SimType::Pz => {
            if let Some(pz) = parse_pz_command(command) {
                let find = match (pz.poles, pz.zeros) {
                    (true, true) => "both",
                    (true, false) => "poles",
                    _ => "zeros",
                };
                fields["pz"] = json!({ "function": if pz.transfer_function.eq_ignore_ascii_case("cur") { "cur" } else { "vol" }, "input": pz.input, "input_ref": pz.input_ref, "output": pz.output, "output_ref": pz.output_ref, "find": find });
            }
        }
        SimType::Noise => {
            if let Some(noise) = parse_noise_command(command) {
                fields["noise"] = json!({ "measured": noise.output, "reference": noise.reference, "source": noise.source, "scale": scale_of(&noise.scale), "points": noise.pts.to_spice_string(), "start": noise.f_start.to_spice_string(), "stop": noise.f_stop.to_spice_string(), "all": noise.save_all });
            }
        }
        SimType::Tran => {
            let optional = |at: usize| if token(at).is_empty() { String::new() } else { spice(token(at)) };
            fields["tran"] = json!({ "step": spice(token(1)), "final": spice(token(2)), "initial": optional(3), "max_step": optional(4), "uic": token(5) == "uic" });
        }
        SimType::Fft => fields["fft"]["signals"] = json!(tokens.iter().skip(1).collect::<BTreeSet<_>>()),
        SimType::Op => {}
        _ => fields["custom"]["text"] = json!(command),
    }
}

pub fn sim_command_form(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    command_form(&loaded_schematic(engine)?, args.text("command"))
}

pub fn command_form(loaded: &LoadedSchematic, command: &str) -> Result<Value, CommandError> {
    let (mut nets, mut sources, mut noise_sources, mut directives) = (Vec::new(), [BTreeSet::new(), BTreeSet::new(), BTreeSet::new()], Vec::new(), String::new());
    with_loaded(loaded, |netlist| {
        let mut exporter = SpiceExporter::new(netlist, false);
        exporter.circuit_netlist(".op", 0);
        nets = exporter.nets().iter().cloned().collect();
        for (item, model) in exporter.items() {
            let slot = match model.get_device_type() {
                DeviceType::V => Some(0),
                DeviceType::I => Some(1),
                DeviceType::R => Some(2),
                _ => None,
            };
            if let Some(slot) = slot {
                sources[slot].insert(item.ref_name.clone());
            }
            if model.get_device_type() == DeviceType::V {
                noise_sources.push(item.ref_name.clone());
            }
        }
        directives = sch_text_sim_command(&mut SpiceExporter::new(netlist, false));
        Ok(())
    })?;
    let mut fields = default_fields();
    let new_tab = command == "*";
    let (title, page) = if new_tab {
        ("New Simulation Tab".to_owned(), "op")
    } else {
        let sim_type = command_to_sim_type(command);
        parse_command(command, &mut fields);
        (format!("{}  \u{2014}  {}", type_to_name(sim_type, true), type_to_name(sim_type, false)), page_of(sim_type))
    };
    if fields["custom"]["text"] == json!("") {
        fields["custom"]["text"] = json!(directives);
    }
    let types: Vec<Value> = if new_tab { TYPES.iter().map(|sim_type| json!({ "page": page_of(*sim_type), "label": format!("{}  \u{2014}  {}", type_to_name(*sim_type, true), type_to_name(*sim_type, false)) })).collect() } else { Vec::new() };
    Ok(json!({
        "title": title,
        "new_tab": new_tab,
        "types": types,
        "page": page,
        "fields": fields,
        "nets": nets,
        "sources": { "V": sources[0], "I": sources[1], "R": sources[2], "TEMP": ["TEMP"] },
        "noise_sources": noise_sources,
        "directives": directives,
    }))
}

fn field<'a>(fields: &'a Value, name: &str) -> &'a str {
    fields[name].as_str().unwrap_or_default()
}

fn required(fields: &Value, name: &str) -> Result<String, CommandError> {
    let text = field(fields, name).replace(',', ".");
    if text.is_empty() { Err(CommandError::argument(name, "Please, fill required fields".to_owned())) } else { Ok(spice(&text)) }
}

fn points(fields: &Value, name: &str) -> Result<String, CommandError> {
    let text = field(fields, name);
    match text.trim().parse::<i64>() {
        Ok(count) if count >= 1 => Ok(text.to_owned()),
        _ => Err(CommandError::argument(name, "A positive whole number is expected".to_owned())),
    }
}

fn dc_sweep(fields: &Value, number: usize, item_name: &dyn Fn(&str) -> String) -> Result<String, CommandError> {
    let source = field(fields, &format!("source{number}"));
    if source.is_empty() {
        return Err(CommandError::argument(&format!("source{number}"), "A DC source must be specified.".to_owned()));
    }
    let name = if source == "TEMP" { source.to_owned() } else { item_name(source) };
    Ok(format!("{name} {} {} {}", required(fields, &format!("start{number}"))?, required(fields, &format!("stop{number}"))?, required(fields, &format!("incr{number}"))?))
}

fn tran(fields: &Value) -> Result<String, CommandError> {
    let time_step = SpiceValue::parse(&required(fields, "step")?);
    let final_time = SpiceValue::parse(&required(fields, "final")?);
    let initial = field(fields, "initial");
    let max_step = field(fields, "max_step");
    let start_time = if initial.is_empty() { SpiceValue::new(0.0, PFX_NONE) } else { SpiceValue::parse(initial) };
    let mut optionals = if fields["uic"] == json!(true) { "uic".to_owned() } else { String::new() };
    if !max_step.is_empty() {
        optionals = format!("{} {optionals}", SpiceValue::parse(max_step).to_spice_string());
    } else if !optionals.is_empty() {
        let mut step = (final_time - start_time) / SpiceValue::new(50.0, PFX_NONE);
        if step > time_step {
            step = time_step;
        }
        optionals = format!("{} {optionals}", step.to_spice_string());
    }
    if !initial.is_empty() {
        optionals = format!("{} {optionals}", start_time.to_spice_string());
    } else if !optionals.is_empty() {
        optionals = format!("0 {optionals}");
    }
    Ok(format!(".tran {} {} {optionals}", time_step.to_spice_string(), final_time.to_spice_string()))
}

pub fn sim_command_build(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let fields = args.json("fields");
    let loaded = loaded_schematic(engine)?;
    let item_name = |reference: &str| {
        with_loaded(&loaded, |netlist| {
            let mut exporter = SpiceExporter::new(netlist, false);
            exporter.circuit_netlist(".op", 0);
            Ok(exporter.items().iter().find(|(item, _)| item.ref_name == reference).map_or_else(|| reference.to_owned(), |(item, model)| SpiceGenerator::new(model).item_name(item)))
        })
        .unwrap_or_else(|_| reference.to_owned())
    };
    let command = match args.text("page") {
        "ac" => format!(".ac {} {} {} {}", field(fields, "scale"), points(fields, "points")?, required(fields, "start")?, required(fields, "stop")?),
        "sp" => format!(".sp {} {} {} {} {}", field(fields, "scale"), points(fields, "points")?, required(fields, "start")?, required(fields, "stop")?, if fields["noise"] == json!(true) { "1" } else { "" }),
        "dc" => {
            let mut command = format!(".dc {}", dc_sweep(fields, 1, &item_name)?);
            if fields["enable2"] == json!(true) {
                command += &format!(" {}", dc_sweep(fields, 2, &item_name)?);
                if field(fields, "source1") == field(fields, "source2") {
                    return Err(CommandError::argument("source2", "Source 1 and Source 2 must be different.".to_owned()));
                }
            }
            command
        }
        "fft" => {
            let vectors: String = fields["signals"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|signal| format!(" {signal}")).collect();
            let linearize = if fields["linearize"] == json!(true) { format!("linearize{vectors}\n") } else { String::new() };
            format!("{linearize}fft{vectors}")
        }
        "pz" => {
            let function = if field(fields, "function") == "cur" { "cur" } else { "vol" };
            let find = match field(fields, "find") {
                "poles" => "pol",
                "zeros" => "zer",
                _ => "pz",
            };
            format!(".pz {} {} {} {} {function} {find}", field(fields, "input"), field(fields, "input_ref"), field(fields, "output"), field(fields, "output_ref"))
        }
        "noise" => {
            if field(fields, "start").is_empty() || field(fields, "stop").is_empty() {
                return Err(CommandError::argument("start", "A frequency range must be specified.".to_owned()));
            }
            let reference = field(fields, "reference");
            let reference = if reference.is_empty() { String::new() } else { format!(",{}", item_name(reference)) };
            format!(".noise v({}{reference}) {} {} {} {} {} {}", field(fields, "measured"), field(fields, "source"), field(fields, "scale"), field(fields, "points"), spice(field(fields, "start")), spice(field(fields, "stop")), if fields["all"] == json!(true) { "1" } else { "" })
        }
        "op" => ".op".to_owned(),
        "tran" => tran(fields)?,
        "custom" => field(fields, "text").to_owned(),
        other => return Err(CommandError::argument("page", format!("unknown page {other}"))),
    };
    let command = if command == args.opt_text("previous").unwrap_or_default() { command } else { command.trim().to_owned() };
    Ok(json!({ "command": command, "type": type_to_name(command_to_sim_type(&command), true) }))
}
