use super::*;
use NetRole::*;

const HARD_AT: &[(NetRole, f32)] = &[
    (Ground, 0.85),
    (Power, 0.85),
    (DiffPair, 0.90),
    (Clock, 0.85),
    (HighSpeedBus, 0.92),
    (HighVoltage, 0.90),
    (SwitchNode, 0.90),
    (RfProtected, 0.88),
];

pub(super) const ANALOG_SOFT_FLOOR: f32 = 0.65;

impl NetIntent {
    pub(super) fn classify(&mut self, role: NetRole, confidence: f32, soft: bool) {
        self.confidence = confidence;
        self.role = if confidence < 0.60 { Signal } else { role };
        self.hard = !soft && HARD_AT.iter().any(|&(candidate, floor)| candidate == self.role && confidence >= floor);
        self.forbid_plane_split = self.hard && matches!(self.role, Clock | DiffPair);
        self.tier = match self.role {
            Ground | Power | SwitchNode | HighVoltage => 1,
            AnalogSensitive if confidence >= ANALOG_SOFT_FLOOR => 1,
            Clock | DiffPair => 2,
            HighSpeedBus if confidence >= 0.75 => 3,
            ResetStrap => 5,
            _ => 4,
        };
        if self.role != DiffPair {
            self.pair_mate = None;
            self.max_skew_nm = None;
        }
        if !matches!(self.role, Ground | Power | HighVoltage) {
            self.voltage = None;
        }
    }
}

fn family(net: &str) -> Option<&str> {
    let prefix = net.trim_end_matches(|c: char| c.is_ascii_digit());
    let leaf = prefix.rsplit('/').next()?;
    (net != prefix && !leaf.is_empty() && leaf.bytes().all(|b| b.is_ascii_alphabetic() || b == b'_')).then_some(prefix)
}

#[derive(Default)]
pub(super) struct Buses {
    lines: BTreeSet<String>,
    bundles: Vec<BTreeSet<String>>,
}

pub(super) fn resolved_evidence(design: &Design, board: &Board, rails: &mut Rails) -> Buses {
    use crate::ctext::has_text_vars;
    use crate::sch::connectivity::connection::escape_net_name;
    use crate::sch::connectivity::design::Design as Resolver;
    use crate::sch::lib_symbol::PowerKind;

    let Some(schematic) = &design.schematic else { return Buses::default() };
    let variable_power = rails.symbols.keys().any(|name| has_text_vars(name));
    let local_power = schematic.screens.iter().any(|s| s.screen.lib_symbols.values().any(|lib| lib.power == PowerKind::Local));
    let resolver = Resolver::new(schematic, Vec::new(), design.text_vars.clone());
    let members = buses(&resolver);
    if !variable_power && !local_power {
        return members;
    }
    let graph = crate::core::sch_connection::recalculate(design, &resolver);
    for ((name, _), groups) in graph.net_map.iter() {
        for &sg in groups {
            let group = &graph.subgraphs[sg];
            for &id in &group.items {
                let item = graph.item(id);
                let Some(pin) = &item.pin else { continue };
                let global = variable_power && pin.is_global_power() && pin.lib_parent_global_power();
                if !pin.is_local_power() && !global {
                    continue;
                }
                let symbol = resolver.symbol(item.screen, item.index);
                if symbol.lib_id.item_name.eq_ignore_ascii_case("PWR_FLAG") || name.is_empty() || rails.symbols.contains_key(name) {
                    continue;
                }
                let Some(net) = board.find_net_by_name(name).filter(|&net| net > 0) else { continue };
                let value = resolver.symbol_value(item.screen, symbol, group.sheet);
                if global
                    && (!symbol.fields.iter().any(|f| f.id == crate::sch::field::FieldId::Value && has_text_vars(&f.text.text))
                        || has_text_vars(&value)
                        || escape_net_name(&value) != *name)
                {
                    continue;
                }
                let ground = Rails::symbol_ground(&symbol.lib_id.item_name, &value);
                rails.symbols.insert(name.clone(), ground);
                rails.of[net as usize] = if ground { Rail::Ground } else { Rail::Power(volts_of(&value)) };
            }
        }
    }
    members
}

fn mains(design: &Design) -> BTreeMap<String, f64> {
    use crate::sch::{field::FieldId, lib_symbol::PowerKind, screen::SchItem};
    let mut rated = BTreeMap::<String, f64>::new();
    for screen in design.schematic.iter().flat_map(|s| &s.screens).map(|s| &s.screen) {
        for item in &screen.items {
            let SchItem::Symbol(symbol) = item else { continue };
            if !matches!(symbol.lib_id.item_name.to_ascii_uppercase().as_str(), "AC" | "MAINS" | "L" | "N" | "HV")
                || !screen
                    .lib_symbols
                    .get(&symbol.sch_symbol_library_name())
                    .is_some_and(|lib| lib.power == PowerKind::Global)
            {
                continue;
            }
            let Some(value) = symbol.fields.iter().find(|f| f.id == FieldId::Value) else {
                continue;
            };
            let Some(field) = symbol.fields.iter().find(|f| f.name.eq_ignore_ascii_case("voltage")) else {
                continue;
            };
            let text = field.text.text.trim().to_ascii_uppercase();
            let v = text.strip_suffix("VAC").or_else(|| text.strip_suffix('V')).unwrap_or(&text).trim();
            if let Ok(volts) = v.parse::<f64>()
                && volts.is_finite()
                && volts.abs() >= 60.0
            {
                let entry = rated.entry(value.text.text.clone()).or_default();
                *entry = entry.max(volts.abs());
            }
        }
    }
    rated
}

fn buses(resolver: &crate::sch::connectivity::design::Design<'_>) -> Buses {
    use crate::sch::bus_aliases::bus_alias_cache;
    use crate::sch::connectivity::connection::{ConnectionType, Connections, escape_net_name, parse_bus_group};
    use crate::sch::{label::LabelKind, screen::SchItem};

    let mut declarations = BTreeSet::new();
    for (sheet, instance) in resolver.sheets.iter().enumerate() {
        let path = resolver.path_human_readable(sheet, false, true);
        let mut add = |text: &str, context: usize, global: bool| {
            if !text.contains(['[', '{']) { return; }
            let shown = resolver.field_shown_text(text, context);
            if crate::ctext::has_text_vars(&shown) { return; }
            declarations.insert((if global { String::new() } else { path.clone() }, shown));
        };
        for (index, item) in resolver.sheet_screen(sheet).items.iter().enumerate() {
            match item {
                SchItem::Label(label) if label.kind != LabelKind::Directive => {
                    add(&label.text.text, sheet, label.kind == LabelKind::Global);
                }
                SchItem::Sheet(child) => {
                    for pin in &child.pins {
                        let context = if crate::ctext::has_text_vars(&pin.text.text) {
                            resolver.child_sheet(sheet, (instance.screen, index)).unwrap_or(sheet)
                        } else { sheet };
                        add(&pin.text.text, context, false);
                    }
                }
                _ => {}
            }
        }
    }

    let mut conns = Connections { aliases: bus_alias_cache(&resolver.schematic.bus_aliases), ..Connections::default() };
    let mut buses = Buses::default();
    for (path, text) in declarations {
        conns.list.clear();
        let root = conns.create(None, 0);
        conns.configure_from_label(root, &escape_net_name(&text));
        let standalone_alias = conns.kind(root) == ConnectionType::BusGroup && parse_bus_group(&text).is_some_and(|(prefix, terms)| {
            prefix.is_empty() && terms.len() == 1 && conns.aliases.contains_key(&terms[0])
        });
        let declared_vector = conns.kind(root) == ConnectionType::Bus;
        let mut bundle = BTreeSet::new();
        let mut pending = vec![root];
        while let Some(bus) = pending.pop() {
            let vector = conns.kind(bus) == ConnectionType::Bus;
            for &member in &conns.get(bus).members {
                if conns.is_bus(member) {
                    pending.push(member);
                } else if vector || (bus == root && standalone_alias) {
                    let name = format!("{path}{}", conns.name(member, true));
                    if declared_vector {
                        buses.lines.insert(name);
                    } else {
                        bundle.insert(name);
                    }
                }
            }
        }
        if !bundle.is_empty() {
            buses.bundles.push(bundle);
        }
    }
    buses
}

fn numbered_run(ids: &[usize], nets: &[String]) -> bool {
    let mut counts = BTreeMap::new();
    ids.iter().any(|&id| {
        let name = nets[id].as_str();
        let prefix = name.trim_end_matches(|c: char| c.is_ascii_digit());
        if prefix == name {
            return false;
        }
        let count = counts.entry(prefix).or_insert(0);
        *count += 1;
        *count >= 3
    })
}

fn parallel_runs(
    groups: impl IntoIterator<Item = Vec<usize>>,
    endpoints: &[BTreeSet<usize>],
    nets: &[String],
    held: &BTreeSet<usize>,
    unread: &BTreeSet<usize>,
) -> (BTreeSet<usize>, BTreeSet<usize>) {
    let mut lines = BTreeSet::new();
    let mut banks = BTreeSet::new();
    for members in groups.into_iter().filter(|ids| ids.len() >= 3) {
        let mut frequency = BTreeMap::new();
        for &id in &members {
            for &part in &endpoints[id] {
                *frequency.entry(part).or_insert(0) += 1;
            }
        }
        let mut shared = BTreeMap::<_, Vec<usize>>::new();
        for &id in &members {
            let mut parts = endpoints[id].iter().filter(|&part| frequency[part] >= 3);
            while let Some(&a) = parts.next() {
                for &b in parts.clone() {
                    shared.entry((a, b)).or_default().push(id);
                }
            }
        }
        for ids in shared.values().filter(|ids| ids.len() >= 3 && numbered_run(ids, nets)) {
            let (bank, rest): (Vec<usize>, Vec<usize>) = ids.iter().partition(|&&id| held.contains(&id));
            let (doubt, bus): (Vec<usize>, Vec<usize>) = rest.into_iter().partition(|id| unread.contains(id));
            let run = |members: &[usize]| members.len() >= 3 && numbered_run(members, nets);
            lines.extend(bus);
            if run(&bank) {
                banks.extend(bank);
            } else {
                lines.extend(bank);
            }
            if !run(&doubt) {
                lines.extend(doubt);
            }
        }
    }
    (lines, banks)
}

fn transceiver_port(function: &str) -> Option<(&str, u8, &str)> {
    let port = function.trim_start_matches(|c: char| c.is_ascii_digit());
    let (&side, index) = port.as_bytes().split_first()?;
    (matches!(side, b'A' | b'B') && !index.is_empty() && index.iter().all(u8::is_ascii_digit))
        .then(|| (&function[..function.len() - port.len()], side, &port[1..]))
}

fn held_at_rail(board: &Board, rails: &Rails, parts: &Parts) -> (BTreeSet<usize>, BTreeSet<usize>) {
    let rail = |net: i32| rails.rail(net) != Rail::Signal || ground_named(board.net_name(net));
    let mut pulled = BTreeSet::new();
    let mut set = BTreeSet::new();
    let mut loud = BTreeSet::new();
    let mut read = BTreeSet::new();
    let mut ports = BTreeMap::<_, Vec<(u8, usize)>>::new();
    for (f, footprint) in board.footprints.iter().enumerate() {
        let letters = footprint.reference().trim_end_matches(|c: char| c.is_ascii_digit());
        let pull = letters == "R" && footprint.pads.len() == 2 && footprint.pads.iter().any(|p| p.net > 0 && rail(p.net));
        let setter = letters == "SW" || parts.is(f, Class::Connector);
        let quiet = pull || (letters != "R" && matches!(parts.class[f], Class::Active | Class::Other | Class::Connector));
        let reader = letters != "R" && matches!(parts.class[f], Class::Active | Class::Other);
        for pad in footprint.pads.iter().filter(|p| p.net > 0 && !rail(p.net)) {
            let net = pad.net as usize;
            if pull {
                pulled.insert(net);
            }
            if setter {
                set.insert(net);
            }
            if !quiet || matches!(pad.pin_type.as_str(), "output" | "tri_state" | "open_collector" | "open_emitter" | "power_out") {
                loud.insert(net);
            }
            if reader && matches!(pad.pin_type.as_str(), "input" | "bidirectional") {
                read.insert(net);
            }
            if parts.is(f, Class::Active)
                && let Some((group, side, index)) = transceiver_port(&pad.pin_function)
            {
                ports.entry((f, group, index)).or_default().push((side, net));
            }
        }
    }
    let (held, unread): (BTreeSet<usize>, BTreeSet<usize>) =
        pulled.into_iter().filter(|net| set.contains(net) && !loud.contains(net)).partition(|net| read.contains(net));
    let mut mirrored = held.clone();
    for nets in ports.values() {
        if let [(a, x), (b, y)] = nets.as_slice()
            && a != b
            && x != y
        {
            for (near, far) in [(x, y), (y, x)] {
                if held.contains(far) && !loud.contains(near) && read.contains(near) {
                    mirrored.insert(*near);
                }
            }
        }
    }
    (mirrored, unread)
}

pub(super) fn infer(design: &Design, inputs: &RouterInputs, board: &Board, rails: &Rails, parts: &Parts, buses: &Buses) -> BTreeMap<i32, NetIntent> {
    let mut endpoints = vec![BTreeSet::new(); board.nets.len()];
    let mut pins = vec![Pins::default(); board.nets.len()];
    let mut crystals = BTreeSet::new();
    let mut oscillator_pins = BTreeSet::new();
    let mut pin_pairs = BTreeSet::new();
    let mut supplied = BTreeSet::new();
    for (f, footprint) in board.footprints.iter().enumerate() {
        let crystal = (parts.is(f, Class::Other) || parts.is(f, Class::Active)) && is_crystal(footprint, rails);
        let id = footprint.fpid.format().to_ascii_lowercase();
        let oscillator = id.contains("oscillator") || id.contains("crystal") && footprint.pads.iter().any(|pad| rails.is_power(pad.net));
        for pad in footprint.pads.iter().filter(|p| p.net > 0) {
            endpoints[pad.net as usize].insert(f);
            if pad.pin_type == "power_in" {
                supplied.insert(pad.net);
            }
            let mechanical = pad.number.is_empty() || ["MP", "MH", "SH"].iter().any(|prefix| pad.number.starts_with(prefix));
            if !mechanical || !matches!(parts.class[f], Class::Antenna | Class::RfConnector) {
                pins[pad.net as usize].read(parts.class[f], pad, &id);
            }
            if footprint.pads.len() > 3 {
                let net = &mut pins[pad.net as usize];
                net.parts.insert(f);
                if matches!(parts.class[f], Class::Active | Class::Other)
                    && !matches!(pad.pin_type.as_str(), "output" | "power_out" | "tri_state" | "open_collector" | "open_emitter" | "bidirectional")
                    && analog_control(&pad.pin_function)
                {
                    net.control = Some(pad.pin_function.clone());
                }
            }
            if crystal {
                crystals.insert(pad.net);
            } else if oscillator {
                oscillator_pins.insert(pad.net);
            }
        }
        let mut functions = BTreeMap::<&str, i32>::new();
        for pad in footprint.pads.iter().filter(|p| p.net > 0 && pair_marked(&p.pin_function)) {
            let net = functions.entry(&pad.pin_function).or_insert(pad.net);
            if *net != pad.net {
                *net = 0;
            }
        }
        for (&function, &net) in &functions {
            if let Some(&other) = functions.get(match_dp_suffix(function).1.as_str())
                && net > 0 && other > 0 && other != net
            {
                pin_pairs.insert((net, other));
            }
        }
    }
    let mut filtered = BTreeMap::new();
    for (f, footprint) in board.footprints.iter().enumerate() {
        if !parts.is(f, Class::Inductor) { continue; }
        let [a, b] = footprint.pads.as_slice() else { continue };
        for (near, far) in [(a.net, b.net), (b.net, a.net)] {
            if let Rail::Power(volts) = rails.rail(far)
                && near > 0
                && supplied.contains(&near)
                && rails.rail(near) == Rail::Signal
            {
                filtered.insert(near, (footprint.reference().to_owned(), volts));
            }
        }
    }
    let direct = endpoints.clone();
    for (f, fp) in board.footprints.iter().enumerate() {
        let [a, b] = fp.pads.as_slice() else { continue };
        if a.number.is_empty() || b.number.is_empty() || a.number == b.number || a.net == b.net
            || !(matches!(parts.class[f], Class::Passive | Class::Capacitor) || fp.reference().trim_end_matches(|c: char| c.is_ascii_digit()) == "R")
            || [a, b]
                .iter()
                .any(|p| p.net <= 0 || rails.rail(p.net) != Rail::Signal || ground_named(board.net_name(p.net)))
        {
            continue;
        }
        for (near, far) in [(a, b), (b, a)] {
            endpoints[near.net as usize].extend(direct[far.net as usize].iter().copied().filter(|&other| other != f));
        }
    }
    let zones: BTreeSet<_> = board.zones.iter().filter(|z| z.is_filled && !z.is_rule_area).map(|z| z.net).collect();
    let classes = NetSettings::load(inputs.project_file(), &board.legacy);
    let cues = rules::read(board, inputs, &classes);
    let mut families: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    let names: BTreeMap<_, _> = board
        .nets
        .iter()
        .enumerate()
        .filter(|(_, name)| !name.is_empty())
        .map(|(id, name)| {
            if let Some(prefix) = family(name) {
                families.entry(prefix).or_default().push(id);
            }
            (name.as_str(), id)
        })
        .collect();
    let (held, unread) = held_at_rail(board, rails, parts);
    let (numbered, numbered_banks) = parallel_runs(families.into_values(), &endpoints, &board.nets, &held, &unread);
    let (bundled, bundled_banks) = parallel_runs(
        buses.bundles.iter().map(|bundle| bundle.iter().filter_map(|name| names.get(name.as_str()).copied()).collect()),
        &endpoints,
        &board.nets,
        &held,
        &unread,
    );
    let strapped: BTreeSet<usize> = numbered_banks.union(&bundled_banks).filter(|&&id| !numbered.contains(&id) && !bundled.contains(&id)).copied().collect();
    let mains = mains(design);
    let mut nets = BTreeMap::new();
    for (&name, &index) in &names {
        let net = index as i32;
        let leaf = name.rsplit('/').next().unwrap_or(name);
        let upper = leaf.to_ascii_uppercase();
        let reset = ["RST", "RESET", "BOOT0", "NRST"].iter().any(|word| upper.contains(word));
        let effective = classes.effective_net_class(name);
        let class = effective.name();
        let class_name = class.to_ascii_lowercase();
        let default = &classes.default_net_class;
        let pair_class = effective.sets_pair_sizes(default) || !effective.is_default() && ["diff", "100ohm", "90ohm"].iter().any(|word| class_name.contains(word));
        let single_width = effective.sets_track_width_only(default) && limit_of(interface_of(name)).is_none();
        let cue = cues.get(&net);
        let pair_rule = cue.and_then(|cue| cue.pair.as_ref());
        let symbol = rails.symbols.contains_key(&unescape_string(name)) || rails.symbols.contains_key(name);
        let zone = zones.contains(&net);
        let common = |other: usize| endpoints[index].intersection(&endpoints[other]).take(2).count() == 2;
        let (polarity, complement, _) = match_dp_suffix(name);
        let marked = pair_marked(name);
        let pinned = |other: usize| pin_pairs.contains(&(net, other as i32));
        let mate = names.get(complement.as_str()).copied().filter(|&id| {
            polarity != 0
                && (pair_class
                    || pair_rule.is_some() && cues.get(&(id as i32)).and_then(|cue| cue.pair.as_ref()).is_some()
                    || marked && !single_width && (common(id) || pinned(id)))
        });
        let mut row = NetIntent {
            net,
            name: name.into(),
            role: Signal,
            confidence: 0.0,
            evidence: Vec::new(),
            tier: 4,
            protect: false,
            skip: false,
            pair_mate: None,
            max_skew_nm: None,
            forbid_plane_split: false,
            voltage: None,
            hard: false,
            width_nm: None,
            min_width_nm: None,
            layers: None,
            sizing: Default::default(),
            demoted: false,
        };
        let rail = rails.rail(net);
        let status = ["PG", "_EN", "_OK", "_POK", "_GOOD", "_FAULT", "_SENSE", "_FB", "_MON", "_RST", "_SHDN", "_DET"]
            .iter()
            .any(|s| upper.ends_with(s));
        let voltage = (!status).then(|| volts_of(leaf)).flatten();
        let pin_role = pins[index].role(&upper);
        let (role, weight, source, detail) = if let Some(&volts) = mains.get(name).or_else(|| mains.get(&unescape_string(name))) {
            row.voltage = Some(volts);
            (HighVoltage, 0.92, "sch_power_symbol", format!("{leaf} {volts} V"))
        } else if let Some(mate) = mate
            && (pair_class || pair_rule.is_some())
        {
            row.pair_mate = Some(mate as i32);
            row.max_skew_nm = cue
                .and_then(|c| c.skew)
                .or_else(|| limit_of(interface_of(name)).map(|(limit, _)| (limit * 1e6).round() as i64));
            if let Some(rule) = pair_rule {
                (DiffPair, 0.92, "dru_rule", rule.clone())
            } else {
                (DiffPair, 0.92, "netclass", class.clone())
            }
        } else if let Rail::Power(Some(v)) = rail
            && v.abs() >= 60.0
        {
            row.voltage = Some(v);
            (HighVoltage, 0.92, if symbol { "sch_power_symbol" } else { "pin_type" }, leaf.into())
        } else if upper.starts_with("HV") || upper.contains("MAINS") || upper.contains("VBUS_HV") || voltage.is_some_and(|v| v.abs() >= 60.0) {
            row.voltage = voltage;
            (HighVoltage, 0.65, "net_name", leaf.into())
        } else if !symbol && let Some(role @ (SwitchNode, ..)) = pin_role.clone() {
            role
        } else if rail != Rail::Signal || ground_named(name) || voltage.is_some() || matches!(upper.as_str(), "VDD" | "VBUS" | "VCC" | "VIN" | "AVDD") {
            let role = if rail == Rail::Ground || ground_named(name) { Ground } else { Power };
            row.voltage = match rail {
                Rail::Power(v) => v,
                _ if role == Ground => Some(0.0),
                _ => volts_of(leaf),
            };
            let (weight, source) = if symbol {
                (if role == Ground { 0.98 } else { 0.95 }, "sch_power_symbol")
            } else if rail != Rail::Signal {
                (0.88, "pin_type")
            } else {
                (0.60, "net_name")
            };
            (role, weight, source, leaf.to_owned())
        } else if let Some(rule) = cue.and_then(|c| c.bus.as_ref()) {
            (HighSpeedBus, 0.92, "dru_rule", rule.clone())
        } else if !effective.is_default()
            && class_name
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|token| ["ddr", "mem", "bus", "qspi", "rgmii", "sdio"].iter().any(|prefix| token.starts_with(prefix)))
        {
            (HighSpeedBus, 0.80, "netclass", class.clone())
        } else if let Some(role) = pin_role {
            role
        } else if let Some(pin) = &pins[index].supply {
            row.voltage = voltage;
            (Power, 0.75, "pin_type", pin.clone())
        } else if let Some((inductor, volts)) = filtered.get(&net) {
            row.voltage = *volts;
            (Power, 0.75, "pin_type", format!("power input fed through {inductor}"))
        } else if let Some(mate) = mate {
            row.pair_mate = Some(mate as i32);
            row.max_skew_nm = limit_of(interface_of(name)).map(|(limit, _)| (limit * 1e6).round() as i64);
            let strong = row.max_skew_nm.is_some() || class.to_ascii_lowercase().contains("diff");
            if common(mate) {
                (DiffPair, if strong { 0.92 } else { 0.75 }, "pair_name", complement)
            } else {
                (DiffPair, 0.75, "pin_type", complement)
            }
        } else if crate::backplane::compatible() && !effective.is_default() && class_name.split(|c: char| !c.is_ascii_alphanumeric()).any(|token| token.starts_with("clk") || token.starts_with("clock")) {
            (Clock, 0.80, "netclass", class.clone())
        } else if crystals.contains(&net) {
            (Clock, 0.90, "crystal", leaf.into())
        } else if ["CLK", "CLOCK", "SCK", "XTAL"].iter().any(|word| upper.contains(word)) {
            if oscillator_pins.contains(&net) {
                (Clock, 0.72, "footprint", leaf.into())
            } else {
                (Clock, 0.55, "net_name", leaf.into())
            }
        } else if strapped.contains(&index) && !buses.lines.contains(name) {
            (ResetStrap, 0.75, "footprint", format!("{leaf} held at a rail beside a parallel run"))
        } else if buses.lines.contains(name) || !reset && bundled.contains(&index) {
            (HighSpeedBus, 0.80, "sch_bus", leaf.into())
        } else if numbered.contains(&index) {
            (HighSpeedBus, 0.60, "net_name", leaf.into())
        } else if reset {
            (ResetStrap, 0.60, "net_name", leaf.into())
        } else {
            (Signal, 0.0, "net_name", leaf.into())
        };
        if weight > 0.0 {
            row.evidence.push(Evidence { source, detail, weight });
        }
        let boost = if zone && matches!(role, Ground | Power) {
            row.evidence.push(Evidence {
                source: "footprint",
                detail: "filled copper zone".into(),
                weight: 0.05,
            });
            0.05
        } else {
            0.0
        };
        if class != "Default" && source != "netclass" {
            row.evidence.push(Evidence {
                source: "netclass",
                detail: class,
                weight: 1.0,
            });
        }
        row.classify(role, (weight + boost).min(1.0), source == "net_name");
        row.protect = row.role == RfProtected;
        nets.insert(net, row);
    }
    nets
}

#[derive(Default, Clone)]
struct Pins {
    inductor: bool,
    rectifier: bool,
    rf: bool,
    analog: Option<String>,
    control: Option<String>,
    parts: BTreeSet<usize>,
    clock: Option<String>,
    reset: Option<String>,
    switch: Option<String>,
    supply: Option<String>,
}

impl Pins {
    fn read(&mut self, class: Class, pad: &crate::pcb::pad::Pad, footprint: &str) {
        let pin = pad.pin_function.as_str();
        let kind = pad.pin_type.as_str();
        let upper = pin.to_ascii_uppercase();
        match class {
            Class::Inductor => self.inductor = true,
            Class::Diode | Class::Transistor => self.rectifier = true,
            Class::Antenna | Class::RfConnector if !matches!(upper.as_str(), "GND" | "SHIELD" | "CASE" | "SHELL" | "NC") => self.rf = true,
            Class::Active | Class::Other => {
                let function = upper.trim_end_matches(|c: char| c.is_ascii_digit());
                if matches!(function, "SW" | "LX" | "PH" | "SWITCH" | "PHASE") {
                    self.switch = Some(pin.into());
                }
                let own = format!("_{}", pad.number.to_ascii_uppercase());
                let bare = upper.strip_suffix(own.as_str()).unwrap_or(upper.as_str()).trim_end_matches(|c: char| c.is_ascii_digit());
                if ["CLK", "SCK", "XTAL", "OSC"].iter().any(|token| function.ends_with(token))
                    || !bare.contains('/') && (bare == "SCL" || bare.ends_with("_SCL"))
                {
                    self.clock = Some(pin.into());
                }
                if function == "BOOT" || reset_pin(&upper) {
                    self.reset = Some(pin.into());
                }
                let lead = upper.split('_').next().unwrap_or_default().trim_end_matches(|c: char| c.is_ascii_digit());
                if matches!(lead, "VDD" | "VCC" | "VIN" | "VOUT" | "VBUS" | "BAT")
                    && !matches!(kind, "input" | "output" | "bidirectional" | "tri_state" | "open_collector" | "open_emitter")
                {
                    self.supply = Some(pin.into());
                }
                if ["AIN", "ADC", "VIN+", "VIN-", "INP", "INN", "IN+", "IN-", "VREF", "SENSE", "AUDIO"]
                    .iter()
                    .any(|key| upper.starts_with(key))
                    || footprint.contains("opamp") && matches!(function, "+" | "-" | "IN")
                {
                    self.analog = Some(pin.into());
                }
            }
            _ => {}
        }
    }

    fn role(&self, name: &str) -> Option<(NetRole, f32, &'static str, String)> {
        if self.inductor
            && let Some(pin) = &self.switch
        {
            return Some((SwitchNode, if self.rectifier { 0.90 } else { 0.75 }, "pin_type", format!("inductor and {pin}")));
        }
        if self.rf {
            return Some((RfProtected, 0.88, "footprint", "antenna or RF connector".into()));
        }
        if let Some(pin) = &self.clock {
            return Some((Clock, 0.75, "pin_type", pin.clone()));
        }
        if let Some(pin) = &self.reset {
            return Some((ResetStrap, 0.75, "pin_type", pin.clone()));
        }
        if let Some(pin) = &self.analog {
            return Some((AnalogSensitive, 0.85, "pin_type", pin.clone()));
        }
        if let Some(pin) = &self.control
            && self.parts.len() == 1
        {
            return Some((AnalogSensitive, 0.75, "pin_type", format!("{pin} on the only part with more than three pads")));
        }
        if name.starts_with("ANT") || name.starts_with("RF_") {
            return Some((RfProtected, 0.88, "net_name", name.into()));
        }
        ["AIN", "ADC", "MIC"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
            .then(|| (AnalogSensitive, 0.60, "net_name", name.into()))
    }
}

fn analog_control(function: &str) -> bool {
    function.split('/').next().unwrap_or_default().split('_').any(|token| {
        let token = token.trim_end_matches(|c: char| c.is_ascii_digit()).to_ascii_uppercase();
        matches!(token.as_str(), "FB" | "VC" | "ILIM" | "REXT" | "TS" | "ZQ" | "SRP" | "SRN") || function.eq_ignore_ascii_case("SS/TR")
    })
}

fn reset_pin(function: &str) -> bool {
    function.split(|c: char| !c.is_ascii_alphanumeric()).any(|token| {
        let token = token.trim_end_matches(|c: char| c.is_ascii_digit());
        [Some(token), token.strip_suffix('N')]
            .into_iter()
            .flatten()
            .any(|word| matches!(word, "RST" | "NRST" | "MCLR" | "RESET" | "NWP" | "MODE"))
    })
}

fn pair_marked(name: &str) -> bool {
    let (polarity, _, base) = match_dp_suffix(name);
    polarity != 0 && (base.ends_with('_') || name[base.len()..].starts_with(['+', '-']) || limit_of(interface_of(name)).is_some())
}
