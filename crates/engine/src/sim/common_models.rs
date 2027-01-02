use std::sync::LazyLock;

use regex::Regex;

use super::infer::leading_value;
use super::model::{SIM_DEVICE_FIELD, SIM_DEVICE_SUBTYPE_FIELD, SIM_LIBRARY_FIELD, SIM_NAME_FIELD, SIM_PARAMS_FIELD, SIM_PINS_FIELD};

pub const LIBRARY: &str = include_str!("common_models.lib");
pub const LIBRARY_FILE: &str = "kelvin_common_models.lib";
pub const LIBRARY_LINK: &str = "kicad-embed://kelvin_common_models.lib";

const UNWIRED: &str = "unconnected-(";

#[derive(Debug, Clone, Default)]
pub struct PartPin {
    pub unit: i32,
    pub number: String,
    pub name: String,
    pub net: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Part {
    pub reference: String,
    pub symbol: String,
    pub value: String,
    pub device: String,
    pub hints: String,
    pub pins: Vec<PartPin>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Supply {
    Model { fields: Vec<(&'static str, String)>, about: String, unpowered: bool },
    KicadDefault { about: String },
    Open { about: String },
}

#[derive(Clone, Copy)]
enum Device {
    Diode,
    Npn,
    Pnp,
    Nmos,
    Pmos,
    Njf,
}

impl Device {
    fn fields(self) -> (&'static str, &'static str, &'static [(&'static str, &'static [&'static str])]) {
        const BJT: &[(&str, &[&str])] = &[("C", &["C"]), ("B", &["B"]), ("E", &["E"])];
        const FET: &[(&str, &[&str])] = &[("D", &["D"]), ("G", &["G"]), ("S", &["S"])];
        match self {
            Device::Diode => ("D", "", &[("A", &["A"]), ("K", &["K"])]),
            Device::Npn => ("NPN", "GUMMELPOON", BJT),
            Device::Pnp => ("PNP", "GUMMELPOON", BJT),
            Device::Nmos => ("NMOS", "VDMOS", FET),
            Device::Pmos => ("PMOS", "VDMOS", FET),
            Device::Njf => ("NJFET", "SHICHMANHODGES", FET),
        }
    }
}

struct Discrete {
    names: &'static [&'static str],
    device: Device,
    params: &'static str,
}

const fn d(names: &'static [&'static str], device: Device, params: &'static str) -> Discrete {
    Discrete { names, device, params }
}

const DISCRETES: &[Discrete] = &[
    d(&["1N4148", "1N914", "1N4448", "LL4148"], Device::Diode, "is=1.63n n=1.8 rs=0.6 bv=100 ibv=100u cjo=2p vj=0.5 m_=0.33 tt=6n"),
    d(&["1N4001", "M1"], Device::Diode, "is=18.9n n=1.85 rs=0.07 bv=50 ibv=5u cjo=30p vj=0.7 m_=0.4 tt=5u"),
    d(&["1N4002", "M2"], Device::Diode, "is=18.9n n=1.85 rs=0.07 bv=100 ibv=5u cjo=30p vj=0.7 m_=0.4 tt=5u"),
    d(&["1N4003", "M3"], Device::Diode, "is=18.9n n=1.85 rs=0.07 bv=200 ibv=5u cjo=30p vj=0.7 m_=0.4 tt=5u"),
    d(&["1N4004", "M4"], Device::Diode, "is=18.9n n=1.85 rs=0.07 bv=400 ibv=5u cjo=30p vj=0.7 m_=0.4 tt=5u"),
    d(&["1N4005", "M5"], Device::Diode, "is=18.9n n=1.85 rs=0.07 bv=600 ibv=5u cjo=30p vj=0.7 m_=0.4 tt=5u"),
    d(&["1N4006", "M6"], Device::Diode, "is=18.9n n=1.85 rs=0.07 bv=800 ibv=5u cjo=30p vj=0.7 m_=0.4 tt=5u"),
    d(&["1N4007", "M7"], Device::Diode, "is=18.9n n=1.85 rs=0.07 bv=1000 ibv=5u cjo=30p vj=0.7 m_=0.4 tt=5u"),
    d(&["1N5400"], Device::Diode, "is=30n n=1.85 rs=0.02 bv=50 ibv=5u cjo=80p vj=0.7 m_=0.4 tt=5u"),
    d(&["1N5401"], Device::Diode, "is=30n n=1.85 rs=0.02 bv=100 ibv=5u cjo=80p vj=0.7 m_=0.4 tt=5u"),
    d(&["1N5402"], Device::Diode, "is=30n n=1.85 rs=0.02 bv=200 ibv=5u cjo=80p vj=0.7 m_=0.4 tt=5u"),
    d(&["1N5404"], Device::Diode, "is=30n n=1.85 rs=0.02 bv=400 ibv=5u cjo=80p vj=0.7 m_=0.4 tt=5u"),
    d(&["1N5406"], Device::Diode, "is=30n n=1.85 rs=0.02 bv=600 ibv=5u cjo=80p vj=0.7 m_=0.4 tt=5u"),
    d(&["1N5407"], Device::Diode, "is=30n n=1.85 rs=0.02 bv=800 ibv=5u cjo=80p vj=0.7 m_=0.4 tt=5u"),
    d(&["1N5408"], Device::Diode, "is=30n n=1.85 rs=0.02 bv=1000 ibv=5u cjo=80p vj=0.7 m_=0.4 tt=5u"),
    d(&["1N5817"], Device::Diode, "is=2.1u n=1.05 rs=0.08 bv=20 ibv=1m cjo=330p vj=0.5 m_=0.45"),
    d(&["1N5818"], Device::Diode, "is=1.02u n=1.05 rs=0.08 bv=30 ibv=1m cjo=300p vj=0.5 m_=0.45"),
    d(&["1N5819", "D_SCHOTTKY"], Device::Diode, "is=0.49u n=1.05 rs=0.08 bv=40 ibv=1m cjo=290p vj=0.5 m_=0.45"),
    d(&["SS14"], Device::Diode, "is=1.5u n=1.05 rs=0.06 bv=40 ibv=0.5m cjo=290p vj=0.5 m_=0.45"),
    d(&["SS34"], Device::Diode, "is=5u n=1.05 rs=0.03 bv=40 ibv=0.5m cjo=800p vj=0.5 m_=0.45"),
    d(&["BAT54", "BAT85"], Device::Diode, "is=33n n=1.05 rs=2.5 bv=30 ibv=10u cjo=11p vj=0.4 m_=0.4 tt=1n"),
    d(&["2N3904", "MMBT3904", "PMBT3904"], Device::Npn, "is=1e-14 bf=220 vaf=100 ikf=80m rb=10 rc=2 re=0.2 cje=8p cjc=5p tf=400p tr=200n"),
    d(&["2N3906", "MMBT3906", "PMBT3906"], Device::Pnp, "is=1e-14 bf=180 vaf=80 ikf=80m rb=10 rc=2 re=0.2 cje=9p cjc=6p tf=500p tr=200n"),
    d(&["2N2222", "PN2222", "MMBT2222", "PMBT2222"], Device::Npn, "is=2e-14 bf=200 vaf=100 ikf=0.5 rb=5 rc=0.5 re=0.1 cje=25p cjc=14p tf=400p tr=200n"),
    d(&["2N2907", "PN2907", "MMBT2907", "PMBT2907"], Device::Pnp, "is=3e-14 bf=200 vaf=80 ikf=0.5 rb=5 rc=0.5 re=0.1 cje=25p cjc=14p tf=600p tr=200n"),
    d(&["BD139", "BD137", "BD135"], Device::Npn, "is=1e-13 bf=110 vaf=100 ikf=1.5 rb=2 rc=0.2 re=0.05 cje=100p cjc=40p tf=800p tr=500n"),
    d(&["BD140", "BD138", "BD136"], Device::Pnp, "is=1e-13 bf=110 vaf=80 ikf=1.5 rb=2 rc=0.2 re=0.05 cje=100p cjc=60p tf=1n tr=500n"),
    d(&["TIP31"], Device::Npn, "is=1e-12 bf=80 vaf=100 ikf=2.5 rb=1 rc=0.1 re=0.03 cje=300p cjc=150p tf=20n tr=1u"),
    d(&["TIP32"], Device::Pnp, "is=1e-12 bf=80 vaf=80 ikf=2.5 rb=1 rc=0.1 re=0.03 cje=300p cjc=200p tf=20n tr=1u"),
    d(&["TIP41"], Device::Npn, "is=2e-12 bf=100 vaf=100 ikf=4 rb=0.5 rc=0.06 re=0.02 cje=500p cjc=250p tf=20n tr=1u"),
    d(&["TIP42"], Device::Pnp, "is=2e-12 bf=100 vaf=80 ikf=4 rb=0.5 rc=0.06 re=0.02 cje=500p cjc=300p tf=20n tr=1u"),
    d(&["S8050", "SS8050", "MMBT8050"], Device::Npn, "is=5e-14 bf=220 vaf=80 ikf=0.8 rb=3 rc=0.2 re=0.05 cje=40p cjc=18p tf=700p tr=200n"),
    d(&["S8550", "SS8550", "MMBT8550"], Device::Pnp, "is=5e-14 bf=200 vaf=60 ikf=0.8 rb=3 rc=0.2 re=0.05 cje=40p cjc=25p tf=800p tr=200n"),
    d(&["2N7000", "BS170", "2N7002"], Device::Nmos, "vto=2 kp=0.25 rd=0.8 rs=0.1 cgs=17p cgdmax=15p cgdmin=3p cjo=18p bv=60"),
    d(&["BSS138"], Device::Nmos, "vto=1.25 kp=0.4 rd=0.3 rs=0.05 cgs=22p cgdmax=20p cgdmin=5p cjo=15p bv=50"),
    d(&["IRF540"], Device::Nmos, "vto=3 kp=28 rd=25m rs=5m cgs=1.9n cgdmax=1.5n cgdmin=40p cjo=900p bv=100"),
    d(&["IRF530"], Device::Nmos, "vto=3 kp=14 rd=50m rs=10m cgs=880p cgdmax=700p cgdmin=20p cjo=450p bv=100"),
    d(&["IRF520"], Device::Nmos, "vto=3 kp=6 rd=0.12 rs=0.02 cgs=320p cgdmax=300p cgdmin=15p cjo=250p bv=100"),
    d(&["IRFZ44"], Device::Nmos, "vto=3 kp=35 rd=7.5m rs=2.5m cgs=1.4n cgdmax=1.5n cgdmin=80p cjo=1n bv=55"),
    d(&["IRLZ44"], Device::Nmos, "vto=1.6 kp=40 rd=12m rs=2m cgs=1.6n cgdmax=1.5n cgdmin=100p cjo=1n bv=55"),
    d(&["IRF3205"], Device::Nmos, "vto=3 kp=60 rd=3m rs=1m cgs=3n cgdmax=3n cgdmin=200p cjo=2.5n bv=55"),
    d(&["AO3400"], Device::Nmos, "vto=1 kp=40 rd=12m rs=3m cgs=570p cgdmax=400p cgdmin=50p cjo=150p bv=30"),
    d(&["IRF9540"], Device::Pmos, "vto=-3 kp=8 rd=70m rs=10m cgs=1.2n cgdmax=1n cgdmin=100p cjo=900p bv=100"),
    d(&["AO3401"], Device::Pmos, "vto=-0.9 kp=18 rd=27m rs=6m cgs=580p cgdmax=400p cgdmin=60p cjo=200p bv=30"),
    d(&["BSS84"], Device::Pmos, "vto=-1.5 kp=0.12 rd=2.5 rs=0.3 cgs=22p cgdmax=15p cgdmin=3p cjo=25p bv=50"),
    d(&["BS250"], Device::Pmos, "vto=-2 kp=0.1 rd=5 rs=0.5 cgs=50p cgdmax=30p cgdmin=8p cjo=40p bv=45"),
    d(&["2N3819"], Device::Njf, "vto=-3 beta=1.3m lambda=5m cgs=4p cgd=3p"),
    d(&["2N5457", "MMBF5457"], Device::Njf, "vto=-1.8 beta=0.9m lambda=5m cgs=4p cgd=3p"),
    d(&["J201", "MMBFJ201"], Device::Njf, "vto=-0.8 beta=0.9m lambda=5m cgs=4p cgd=3p"),
];

struct GainClasses {
    names: &'static [&'static str],
    device: Device,
    classes: &'static [(&'static str, u32)],
    usual: u32,
    params: &'static str,
}

const SMALL_SIGNAL: &[(&str, u32)] = &[("A", 180), ("B", 290), ("C", 520)];
const MEDIUM_POWER: &[(&str, u32)] = &[("-16", 170), ("-25", 250), ("-40", 400)];

const GAIN_CLASSES: &[GainClasses] = &[
    GainClasses { names: &["BC546", "BC547", "BC548", "BC549", "BC550", "BC846", "BC847", "BC848", "BC849", "BC850"], device: Device::Npn, classes: SMALL_SIGNAL, usual: 290, params: "is=2e-14 vaf=80 ikf=0.1 rb=10 rc=1 re=0.2 cje=11p cjc=5p tf=450p tr=200n" },
    GainClasses { names: &["BC556", "BC557", "BC558", "BC559", "BC560", "BC856", "BC857", "BC858", "BC859", "BC860"], device: Device::Pnp, classes: SMALL_SIGNAL, usual: 290, params: "is=2e-14 vaf=50 ikf=0.1 rb=10 rc=1 re=0.2 cje=12p cjc=8p tf=650p tr=200n" },
    GainClasses { names: &["BC337", "BC338", "BC817", "BC818"], device: Device::Npn, classes: MEDIUM_POWER, usual: 250, params: "is=5e-14 vaf=80 ikf=1 rb=3 rc=0.2 re=0.05 cje=40p cjc=18p tf=800p tr=200n" },
    GainClasses { names: &["BC327", "BC328", "BC807", "BC808"], device: Device::Pnp, classes: MEDIUM_POWER, usual: 250, params: "is=5e-14 vaf=60 ikf=1 rb=3 rc=0.2 re=0.05 cje=40p cjc=25p tf=1n tr=200n" },
];

const AMPLIFIERS: &[(&[&str], &str)] = &[
    (&["LM358", "LM2904", "LM324", "LM2902", "LM158", "LM258", "LM224"], "AOL=1e5 GBW=1e6 SR=4e5 HI=1.5 LO=0.005 ISC=0.03 IQ=2.5e-4 IB=4.5e-8"),
    (&["LMV358", "LMV321", "LMV324"], "AOL=1e5 GBW=1e6 SR=1e6 HI=0.04 LO=0.06 ISC=0.06 IQ=1.1e-4"),
    (&["TL071", "TL072", "TL074", "TL081", "TL082", "TL084", "TL061", "TL062", "TL064"], "AOL=2e5 GBW=3e6 SR=1.3e7 HI=1.5 LO=1.5 ISC=0.04 IQ=1.4e-3"),
    (&["NE5532", "SA5532", "NE5534", "SA5534"], "AOL=1e5 GBW=1e7 SR=9e6 HI=2 LO=2 ISC=0.038 IQ=4e-3 IB=-2e-7"),
    (&["LM741", "UA741", "UA741CN"], "AOL=2e5 GBW=1e6 SR=5e5 HI=1 LO=1 ISC=0.025 IQ=1.7e-3 IB=-8e-8"),
    (&["MCP6001", "MCP6002", "MCP6004"], "AOL=4e5 GBW=1e6 SR=6e5 HI=0.025 LO=0.025 ISC=0.023 IQ=1e-4"),
    (&["OPA134", "OPA2134", "OPA4134"], "AOL=1e6 GBW=8e6 SR=2e7 HI=1.2 LO=0.5 ISC=0.04 IQ=4e-3"),
    (&["OP07"], "AOL=4e5 GBW=6e5 SR=3e5 HI=2 LO=2 ISC=0.025 IQ=2.5e-3"),
    (&["RC4558", "JRC4558", "NJM4558", "MC4558", "BA4558"], "AOL=2e5 GBW=3e6 SR=1.7e6 HI=1 LO=1 ISC=0.03 IQ=1.75e-3 IB=-1.4e-7"),
    (&["LM833"], "AOL=3e5 GBW=1.5e7 SR=7e6 HI=1.4 LO=1.4 ISC=0.035 IQ=2.5e-3 IB=-5e-7"),
];

const COMPARATORS: &[(&[&str], &str)] = &[(&["LM393", "LM2903", "LM193", "LM293"], "IQ=2e-4"), (&["LM339", "LM2901", "LM139", "LM239"], "IQ=2e-4")];

const TIMERS: &[(&[&str], &str)] = &[
    (&["NE555", "SE555", "SA555", "LM555", "NA555"], "HI=1.3 LO=0.1 IQ=3e-3 RD=15"),
    (&["TLC555", "LMC555", "ICM7555", "TLC551"], "HI=0.1 LO=0.05 IQ=2e-4 RDIV=1e5 RD=15"),
];

const PLUS_SUPPLY: &[&str] = &["V+", "VCC", "VDD", "VS+", "VCC+"];
const MINUS_SUPPLY: &[&str] = &["V-", "VEE", "VSS", "GND", "VS-", "VCC-"];
const UNUSED_PINS: &[&str] = &["NC", "NULL", "BAL", "COMP", "VOS", "C/B", "DNC", "N.C."];

fn pin_name(name: &str) -> String {
    name.trim().trim_start_matches("~{").trim_end_matches('}').to_uppercase()
}

fn unused(pin: &PartPin) -> bool {
    UNUSED_PINS.contains(&pin_name(&pin.name).as_str())
}

fn wired(pin: &PartPin) -> bool {
    pin.net.as_deref().is_some_and(|net| !net.is_empty() && !net.starts_with(UNWIRED))
}

fn one_pin<'a>(pins: &[&'a PartPin]) -> Option<&'a PartPin> {
    let mut nets: Vec<&str> = pins.iter().filter(|pin| wired(pin)).filter_map(|pin| pin.net.as_deref()).collect();
    nets.sort_unstable();
    nets.dedup();
    if nets.len() > 1 {
        return None;
    }
    pins.iter().find(|pin| wired(pin)).or_else(|| pins.iter().find(|pin| pin.net.is_some())).or_else(|| pins.first()).copied()
}

fn by_name(part: &Part, wanted: &[(&str, &[&str])]) -> Option<String> {
    if part.pins.iter().any(|pin| !unused(pin) && !wanted.iter().any(|(_, names)| names.contains(&pin_name(&pin.name).as_str()))) {
        return None;
    }
    let mut map = Vec::new();
    for (model_pin, names) in wanted {
        let pins: Vec<&PartPin> = part.pins.iter().filter(|pin| names.contains(&pin_name(&pin.name).as_str())).collect();
        map.push(format!("{}={model_pin}", one_pin(&pins)?.number));
    }
    Some(map.join(" "))
}

fn amplifier_pins(part: &Part) -> Option<(usize, String, bool)> {
    const INPUT: &[&str] = &["+", "IN+", "+IN"];
    const INVERTING: &[&str] = &["-", "IN-", "-IN"];
    const OUTPUT: &[&str] = &["", "~", "OUT"];
    let mut units: Vec<i32> = part.pins.iter().filter(|pin| INPUT.contains(&pin_name(&pin.name).as_str())).map(|pin| pin.unit).collect();
    units.sort_unstable();
    units.dedup();
    let channels = units.len();
    if !matches!(channels, 1 | 2 | 4) {
        return None;
    }
    let suffix = |at: usize| if channels == 1 { String::new() } else { (at + 1).to_string() };
    let mut map = Vec::new();
    for (at, unit) in units.iter().enumerate() {
        for (model_pin, names) in [("inp", INPUT), ("inn", INVERTING), ("out", OUTPUT)] {
            let pins: Vec<&PartPin> = part.pins.iter().filter(|pin| pin.unit == *unit && names.contains(&pin_name(&pin.name).as_str())).collect();
            let [pin] = pins[..] else { return None };
            map.push(format!("{}={model_pin}{}", pin.number, suffix(at)));
        }
    }
    let mut powered = true;
    for (model_pin, names) in [("vcc", PLUS_SUPPLY), ("vee", MINUS_SUPPLY)] {
        let pins: Vec<&PartPin> = part.pins.iter().filter(|pin| names.contains(&pin_name(&pin.name).as_str())).collect();
        let pin = one_pin(&pins)?;
        powered &= wired(pin);
        map.push(format!("{}={model_pin}", pin.number));
    }
    let known = |pin: &PartPin| [INPUT, INVERTING, OUTPUT, PLUS_SUPPLY, MINUS_SUPPLY].iter().any(|names| names.contains(&pin_name(&pin.name).as_str()));
    part.pins.iter().all(|pin| unused(pin) || known(pin)).then(|| (channels, map.join(" "), !powered))
}

fn follows<'t>(text: &'t str, name: &str) -> Option<&'t str> {
    text.strip_prefix(name).filter(|rest| !rest.starts_with(|c: char| c.is_ascii_digit()))
}

fn listed<'t>(text: &'t str, names: &[&'static str]) -> Option<(&'static str, &'t str)> {
    names.iter().find_map(|name| follows(text, name).map(|rest| (*name, rest)))
}

fn library_model(name: &str, params: &str, pins: String, about: String, unpowered: bool) -> Supply {
    Supply::Model {
        fields: vec![(SIM_LIBRARY_FIELD, LIBRARY_LINK.to_owned()), (SIM_NAME_FIELD, name.to_owned()), (SIM_PARAMS_FIELD, params.to_owned()), (SIM_PINS_FIELD, pins)],
        about,
        unpowered,
    }
}

fn device_model(part: &Part, device: Device, params: &str, about: String) -> Option<Supply> {
    let (kind, subtype, wanted) = device.fields();
    if !part.device.is_empty() && part.device != kind {
        return None;
    }
    let mut fields = vec![(SIM_DEVICE_FIELD, kind.to_owned()), (SIM_PARAMS_FIELD, params.to_owned()), (SIM_PINS_FIELD, by_name(part, wanted)?)];
    if !subtype.is_empty() {
        fields.push((SIM_DEVICE_SUBTYPE_FIELD, subtype.to_owned()));
    }
    Some(Supply::Model { fields, about, unpowered: false })
}

fn two_pin_resistor(part: &Part, ohms: &str, about: String) -> Option<Supply> {
    let [first, second] = &part.pins[..] else { return None };
    Some(Supply::Model {
        fields: vec![(SIM_DEVICE_FIELD, "R".to_owned()), (SIM_PARAMS_FIELD, format!("r=\"{ohms}\"")), (SIM_PINS_FIELD, format!("{}=+ {}=-", first.number, second.number))],
        about,
        unpowered: false,
    })
}

fn discrete(part: &Part, text: &str) -> Option<Supply> {
    if let Some((name, entry)) = DISCRETES.iter().find_map(|entry| listed(text, entry.names).map(|(name, _)| (name, entry))) {
        let about = if name == "D_SCHOTTKY" { "a general Schottky diode (1N5819)".to_owned() } else { name.to_owned() };
        return device_model(part, entry.device, entry.params, about);
    }
    let (name, rest, entry) = GAIN_CLASSES.iter().find_map(|entry| listed(text, entry.names).map(|(name, rest)| (name, rest, entry)))?;
    let class = entry.classes.iter().find(|(class, _)| rest.starts_with(class));
    let gain = class.map_or(entry.usual, |(_, gain)| *gain);
    device_model(part, entry.device, &format!("bf={gain} {}", entry.params), format!("{name}{} with a gain of {gain}", class.map_or("", |(class, _)| class)))
}

const LED_COLOURS: &[(&[&str], &str, &str)] = &[
    (&["BLUE", "WHITE"], "is=3.2e-19 n=3 rs=10 bv=5 ibv=10u cjo=50p tt=20n", "3.2 V"),
    (&["YELLOW", "ORANGE", "AMBER"], "is=3.2e-19 n=2 rs=5 bv=5 ibv=10u cjo=30p tt=20n", "2.1 V"),
    (&["GREEN"], "is=2e-19 n=2 rs=5 bv=5 ibv=10u cjo=30p tt=20n", "2.1 V"),
    (&["RED"], "is=5.8e-18 n=2 rs=5 bv=5 ibv=10u cjo=30p tt=20n", "1.95 V"),
];

fn led(part: &Part, value: &str) -> Option<Supply> {
    if !part.symbol.to_uppercase().starts_with("LED") && !value.contains("LED") {
        return None;
    }
    let known = LED_COLOURS.iter().find_map(|(names, params, drop)| names.iter().find(|name| value.contains(*name)).map(|name| (params, format!("a {} LED, {drop} at 20 mA", name.to_lowercase()))));
    let (params, about) = match known {
        Some((params, about)) => (*params, about),
        None if !value.chars().any(|c| c.is_ascii_digit()) => (LED_COLOURS[3].1, "a red LED, 1.95 V at 20 mA, because its value names no colour".to_owned()),
        None => return None,
    };
    device_model(part, Device::Diode, params, about)
}

static ZENER_SERIES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(BZX|BZT|BZV|BZG|BZD|MM[135]Z|MMSZ|ZMM|ZPD|ZPY|SMAZ|TZX|PDZ)").expect("the Zener series pattern is valid"));
static ZENER_VOLTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|[^0-9.])(\d{1,3})V(\d{1,2})|(\d{1,3}(?:\.\d+)?)V|C(\d{1,3}(?:\.\d+)?)$").expect("the Zener voltage pattern is valid"));
const ZENER_1W: [f64; 37] = [
    3.3, 3.6, 3.9, 4.3, 4.7, 5.1, 5.6, 6.2, 6.8, 7.5, 8.2, 9.1, 10.0, 11.0, 12.0, 13.0, 15.0, 16.0, 18.0, 20.0, 22.0, 24.0, 27.0, 30.0, 33.0, 36.0, 39.0, 43.0, 47.0, 51.0, 56.0, 62.0, 68.0, 75.0, 82.0, 91.0, 100.0,
];
const ZENER_HALF_W: [f64; 37] = [
    2.4, 2.5, 2.7, 2.8, 3.0, 3.3, 3.6, 3.9, 4.3, 4.7, 5.1, 5.6, 6.0, 6.2, 6.8, 7.5, 8.2, 8.7, 9.1, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0, 18.0, 19.0, 20.0, 22.0, 24.0, 25.0, 27.0, 28.0, 30.0, 33.0,
];

fn zener_point(part: &Part, value: &str) -> Option<(f64, f64)> {
    let number = |prefix: &str| value.strip_prefix(prefix).and_then(|rest| rest.get(..4)).and_then(|digits| digits.parse::<usize>().ok());
    if let Some(volts) = number("1N").and_then(|number| ZENER_1W.get(number.checked_sub(4728)?)) {
        return Some((*volts, 0.25 / volts));
    }
    if let Some(volts) = number("1N").or_else(|| number("MMSZ")).and_then(|number| ZENER_HALF_W.get(number.checked_sub(5221)?)) {
        return Some((*volts, if *volts <= 12.0 { 0.02 } else { 0.125 / volts }));
    }
    if !ZENER_SERIES.is_match(value) && !part.symbol.to_uppercase().contains("ZENER") {
        return None;
    }
    let found = ZENER_VOLTS.captures(value)?;
    let group = |at: usize| found.get(at).map(|text| text.as_str());
    let text = match (group(1), group(2)) {
        (Some(whole), Some(tenths)) => format!("{whole}.{tenths}"),
        _ => group(3).or_else(|| group(4))?.to_owned(),
    };
    let volts: f64 = text.parse().ok().filter(|volts| (1.8..=200.0).contains(volts))?;
    Some((volts, if volts <= 24.0 { 0.005 } else { 0.002 }))
}

fn zener(part: &Part, value: &str) -> Option<Supply> {
    let (volts, current) = zener_point(part, value)?;
    let current = (current * 1e6).round() / 1e6;
    device_model(part, Device::Diode, &format!("is=1e-14 n=1.1 rs=1 bv={volts} ibv={current} cjo=100p vj=0.7 m_=0.33"), format!("a {volts} V Zener diode at {} mA", current * 1e3))
}

static FIXED_REGULATOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Z]{0,3}7([89])([LM]?)(05|06|08|09|10|12|15|18|24|33)(?:[^0-9]|$)").expect("the 78xx pattern is valid"));
static LOW_DROP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(AMS1117|LM1117|LD1117|NCP1117|TLV1117|MCP1700|MCP1702)(.*)$").expect("the 1117 pattern is valid"));
static VOLTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d)[.V]?(\d)").expect("the voltage pattern is valid"));

fn regulator(part: &Part, text: &str) -> Option<Supply> {
    const IN: &[&str] = &["VI", "IN", "VIN"];
    const OUT: &[&str] = &["VO", "OUT", "VOUT"];
    const GND: &[&str] = &["GND"];
    const ADJ: &[&str] = &["ADJ", "ADJ/GND"];
    let fixed = || by_name(part, &[("in", IN), ("com", GND), ("out", OUT)]);
    let adjustable = || by_name(part, &[("in", IN), ("adj", ADJ), ("out", OUT)]);
    if let Some(found) = FIXED_REGULATOR.captures(text) {
        let volts: f64 = if &found[3] == "33" { 3.3 } else { found[3].parse().ok()? };
        let (drop, limit, quiet) = match &found[2] {
            "L" => (1.7, 0.14, 3e-3),
            "M" => (2.0, 0.7, 5e-3),
            _ => (2.0, 1.5, 5e-3),
        };
        let negative = &found[1] == "9";
        let name = if negative { "kelvin_regulator_neg" } else { "kelvin_regulator" };
        let sign = if negative { "-" } else { "" };
        return Some(library_model(name, &format!("VOUT={volts} DROP={drop} ILIM={limit} IQ={quiet}"), fixed()?, format!("a {sign}{volts} V regulator that needs {drop} V across it"), false));
    }
    if let Some(found) = LOW_DROP.captures(text) {
        let (drop, limit, quiet) = if found[1].starts_with("MCP") { (0.18, 0.4, 2e-6) } else { (1.1, 1.0, 5e-3) };
        if let Some(pins) = adjustable() {
            return Some(library_model("kelvin_regulator_adj", &format!("VREF=1.25 DROP={drop} ILIM={limit}"), pins, format!("{} with a 1.25 V reference", &found[1]), false));
        }
        let volts = VOLTS.captures(&found[2])?;
        let volts = format!("{}.{}", &volts[1], &volts[2]);
        return Some(library_model("kelvin_regulator", &format!("VOUT={volts} DROP={drop} ILIM={limit} IQ={quiet}"), fixed()?, format!("a {volts} V regulator that needs {drop} V across it"), false));
    }
    if follows(text, "LM317").is_some() {
        let limit = if text.starts_with("LM317L") { 0.2 } else { 1.5 };
        return Some(library_model("kelvin_regulator_adj", &format!("VREF=1.25 DROP=2 ILIM={limit}"), adjustable()?, "LM317 with a 1.25 V reference".to_owned(), false));
    }
    if follows(text, "LM337").is_some() {
        let limit = if text.starts_with("LM337L") { 0.2 } else { 1.5 };
        return Some(library_model("kelvin_regulator_adj_neg", &format!("VREF=1.25 DROP=2 ILIM={limit}"), adjustable()?, "LM337 with a 1.25 V reference".to_owned(), false));
    }
    let reference = [("TLV431", 1.24), ("TL431", 2.495), ("LM431", 2.495), ("TL432", 2.495)].into_iter().find(|(name, _)| follows(text, name).is_some())?;
    let pins = by_name(part, &[("ref", &["REF"]), ("a", &["A"]), ("k", &["K"])])?;
    Some(library_model("kelvin_shunt_reference", &format!("VREF={}", reference.1), pins, format!("{} with a {} V reference", reference.0, reference.1), false))
}

fn chip(part: &Part, text: &str) -> Option<Supply> {
    for (kinds, family) in [(AMPLIFIERS, "kelvin_opamp"), (COMPARATORS, "kelvin_comparator")] {
        if let Some((name, params)) = kinds.iter().find_map(|(names, params)| listed(text, names).map(|(name, _)| (name, *params))) {
            let (channels, pins, unpowered) = amplifier_pins(part)?;
            let model = format!("{family}{}", match channels { 1 => "", 2 => "_dual", _ => "_quad" });
            return Some(library_model(&model, params, pins, name.to_owned(), unpowered));
        }
    }
    if let Some((name, params)) = TIMERS.iter().find_map(|(names, params)| listed(text, names).map(|(name, _)| (name, *params))) {
        let pins = by_name(
            part,
            &[("com", &["GND", "VSS"]), ("trig", &["TRIG", "TR"]), ("out", &["OUT", "Q"]), ("rst", &["RST", "RESET", "R"]), ("cont", &["CONT", "CV"]), ("thres", &["THRES", "THR"]), ("disch", &["DISCH", "DIS"]), ("vcc", &["VCC", "VDD"])],
        )?;
        let unpowered = !part.pins.iter().any(|pin| PLUS_SUPPLY.contains(&pin_name(&pin.name).as_str()) && wired(pin));
        return Some(library_model("kelvin_timer_555", params, pins, format!("{name}, which starts with its output low"), unpowered));
    }
    regulator(part, text)
}

fn triode(part: &Part, text: &str) -> Option<Supply> {
    let (name, _) = listed(text, &["ECC83", "12AX7", "7025"])?;
    let mut units: Vec<i32> = part.pins.iter().filter(|pin| pin_name(&pin.name).starts_with('G')).map(|pin| pin.unit).collect();
    units.sort_unstable();
    units.dedup();
    let [first, second] = units[..] else { return None };
    let mut map = Vec::new();
    for (at, unit) in [first, second].into_iter().enumerate() {
        for letter in ["A", "G", "K"] {
            let pins: Vec<&PartPin> = part.pins.iter().filter(|pin| pin.unit == unit && pin_name(&pin.name).starts_with(letter)).collect();
            let [pin] = pins[..] else { return None };
            map.push(format!("{}={}{}", pin.number, letter.to_lowercase(), at + 1));
        }
    }
    Some(library_model("kelvin_triode_dual", "MU=100", map.join(" "), format!("{name}, without its heater"), false))
}

fn battery(part: &Part, value: &str) -> Option<Supply> {
    let volts = leading_value(value, "vV")?;
    let [first, second] = &part.pins[..] else { return None };
    let plus = if first.name.contains('-') { [second, first] } else { [first, second] };
    Some(Supply::Model {
        fields: vec![(SIM_DEVICE_FIELD, "V".to_owned()), (SIM_DEVICE_SUBTYPE_FIELD, "DC".to_owned()), (SIM_PARAMS_FIELD, format!("dc=\"{volts}\"")), (SIM_PINS_FIELD, format!("{}=+ {}=-", plus[0].number, plus[1].number))],
        about: format!("a {volts} V source"),
        unpowered: false,
    })
}

fn passive(part: &Part, prefix: &str) -> Option<Supply> {
    let (letter, units) = match prefix {
        "R" | "RN" => ("r", "rRΩΩ"),
        "C" => ("c", "fF"),
        "L" => ("l", "hH"),
        "RV" | "VR" if part.pins.len() == 3 => {
            let ohms = leading_value(&part.value, "rRΩΩ")?;
            let pins = part.pins.iter().zip(["r0", "wiper", "r1"]).map(|(pin, name)| format!("{}={name}", pin.number)).collect::<Vec<_>>().join(" ");
            return Some(Supply::Model {
                fields: vec![(SIM_DEVICE_FIELD, "R".to_owned()), (SIM_DEVICE_SUBTYPE_FIELD, "POT".to_owned()), (SIM_PARAMS_FIELD, format!("r=\"{ohms}\" pos=0.5")), (SIM_PINS_FIELD, pins)],
                about: format!("a {ohms}Ω potentiometer at mid travel"),
                unpowered: false,
            });
        }
        _ => return None,
    };
    let [first, second] = &part.pins[..] else { return None };
    let amount = leading_value(&part.value, units)?;
    Some(Supply::Model {
        fields: vec![(SIM_DEVICE_FIELD, letter.to_uppercase()), (SIM_PARAMS_FIELD, format!("{letter}=\"{amount}\"")), (SIM_PINS_FIELD, format!("{}=+ {}=-", first.number, second.number))],
        about: format!("{amount}{}, read from \"{}\"", match letter { "r" => "Ω", "c" => "F", _ => "H" }, part.value),
        unpowered: false,
    })
}

fn link_or_gap(part: &Part, prefix: &str) -> Option<Supply> {
    let symbol = part.symbol.to_uppercase();
    match prefix {
        "J" | "P" | "CN" | "X" if symbol.contains("CONN") || symbol.contains("TERMINAL") || symbol.contains("JACK") || symbol.contains("USB") || symbol.contains("HEADER") => Some(Supply::Open { about: "a connector with nothing plugged in".to_owned() }),
        "J" | "P" if part.pins.iter().all(|pin| pin_name(&pin.name).starts_with("P") || pin_name(&pin.name).starts_with("PIN") || pin.name.trim().is_empty() || pin.name.trim() == "~" || pin.name.trim().chars().all(|c| c.is_ascii_digit())) => {
            Some(Supply::Open { about: "a connector with nothing plugged in".to_owned() })
        }
        "TP" => Some(Supply::Open { about: "a test point".to_owned() }),
        "H" | "MH" | "MK" | "FID" | "LOGO" if part.pins.len() <= 1 => Some(Supply::Open { about: "a mechanical part".to_owned() }),
        "NT" | "JP" if symbol.contains("BRIDGED") || symbol.contains("NETTIE") => two_pin_resistor(part, "1m", "a closed link of 1 mΩ".to_owned()),
        "JP" => Some(Supply::Open { about: "an open jumper".to_owned() }),
        "SW" if part.device.is_empty() => Some(Supply::Open { about: "an open switch".to_owned() }),
        "F" => two_pin_resistor(part, "10m", "an intact fuse of 10 mΩ".to_owned()),
        "FB" => two_pin_resistor(part, "50m", "a ferrite bead of 50 mΩ, without its loss at high frequency".to_owned()),
        _ => None,
    }
}

fn general(part: &Part, value: &str) -> Option<Supply> {
    let named = |names: &[&str]| names.iter().any(|name| value == *name || value.strip_prefix(name).is_some_and(|rest| rest.starts_with('_')));
    let device = [(Device::Npn, &["Q_NPN", "NPN"][..], "NPN transistor"), (Device::Pnp, &["Q_PNP", "PNP"], "PNP transistor"), (Device::Nmos, &["Q_NMOS", "NMOS"], "N-channel MOSFET"), (Device::Pmos, &["Q_PMOS", "PMOS"], "P-channel MOSFET"), (Device::Njf, &["Q_NJFET", "NJFET"], "N-channel JFET")]
        .into_iter()
        .find(|(_, names, _)| named(names) && !value.contains("DUAL") && !value.contains("DARLINGTON"));
    let (device, _, about) = device?;
    device_model(part, device, "", format!("a general {about} with ngspice's default values"))
}

pub fn reference_prefix(reference: &str) -> &str {
    reference.trim_end_matches(|c: char| c.is_ascii_digit() || c == '?')
}

pub fn supply(part: &Part) -> Option<Supply> {
    let prefix = reference_prefix(&part.reference);
    let value = part.value.trim().to_uppercase();
    let first_word = value.split([' ', '/', ',', ';', '(']).next().unwrap_or_default();
    let symbol = part.symbol.to_uppercase();
    let named_by_value = value.chars().any(|c| c.is_ascii_digit());
    let names = std::iter::once(first_word).chain((!named_by_value).then_some(symbol.as_str()));
    for name in names {
        let found = match prefix {
            "D" | "LED" | "ZD" | "Z" => zener(part, name).or_else(|| discrete(part, name)),
            "Q" | "T" | "M" | "TR" => discrete(part, name),
            "U" | "IC" | "VR" | "A" | "X" => chip(part, name),
            "V" => triode(part, name),
            _ => None,
        };
        if let Some(found) = found.or_else(|| triode(part, name)) {
            return Some(found);
        }
    }
    if matches!(prefix, "D" | "LED")
        && let Some(found) = led(part, &value)
    {
        return Some(found);
    }
    if !part.device.is_empty() {
        let specific = matches!(part.device.as_str(), "D" | "NPN" | "PNP" | "NMOS" | "PMOS" | "NJFET" | "PJFET") && named_by_value;
        return specific.then(|| Supply::KicadDefault { about: format!("ngspice's default {}, without the data of {}", part.device, part.value) });
    }
    if matches!(prefix, "BT" | "B") {
        return battery(part, part.value.trim());
    }
    passive(part, prefix).or_else(|| link_or_gap(part, prefix)).or_else(|| general(part, first_word))
}
