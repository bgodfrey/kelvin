// Port of KiCad 10.0.8 include/gbr_metadata.h, include/gbr_netlist_metadata.h and common/gbr_metadata.cpp (attribute formatting).

use std::fmt::Write as _;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum GbrApertureAttrib {
    #[default]
    None,
    EtchedCmp,
    Conductor,
    EdgeCut,
    NonConductor,
    ViaPad,
    ComponentPad,
    SmdPadSmDef,
    SmdPadCuDef,
    BgaPadSmDef,
    BgaPadCuDef,
    ConnectorPad,
    WasherPad,
    TestPoint,
    FiducialGlbl,
    FiducialLocal,
    HeatsinkPad,
    CastellatedPad,
    CastellatedDrill,
    PressfitDrill,
    ViaDrill,
    Backdrill,
    CmpDrill,
    CmpOblongDrill,
    CmpPosition,
    Pad1Pos,
    PadOtherPos,
    CmpBody,
    CmpLead2Lead,
    CmpFootprint,
    CmpCourtyard,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GbrApertureMetadata {
    pub apert_attribute: GbrApertureAttrib,
    pub custom_attribute: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GbrDataField {
    pub field: String,
    pub use_utf8: bool,
    pub escape_string: bool,
}

impl GbrDataField {
    pub fn set_field(&mut self, field: &str, use_utf8: bool, escape_string: bool) {
        self.field = field.to_string();
        self.use_utf8 = use_utf8;
        self.escape_string = escape_string;
    }

    pub fn clear(&mut self) {
        *self = GbrDataField::default();
    }

    pub fn is_empty(&self) -> bool {
        self.field.is_empty()
    }
}

pub const GBR_NETINFO_UNSPECIFIED: i32 = 0;
pub const GBR_NETINFO_PAD: i32 = 1;
pub const GBR_NETINFO_NET: i32 = 2;
pub const GBR_NETINFO_CMP: i32 = 4;
pub const GBR_NETINFO_ALL: i32 = GBR_NETINFO_PAD | GBR_NETINFO_NET | GBR_NETINFO_CMP;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GbrNetlistMetadata {
    pub net_attrib_type: i32,
    pub not_in_net: bool,
    pub padname: GbrDataField,
    pub pad_pin_function: GbrDataField,
    pub cmpref: String,
    pub netname: String,
    pub extra_data: String,
    pub try_keep_previous_attributes: bool,
}

impl GbrNetlistMetadata {
    pub fn clear_attribute(&mut self, name: Option<&str>) {
        let clear_all = |m: &mut GbrNetlistMetadata| {
            m.padname.clear();
            m.pad_pin_function.clear();
            m.cmpref.clear();
            m.netname.clear();
        };
        if self.net_attrib_type == GBR_NETINFO_UNSPECIFIED {
            clear_all(self);
            return;
        }
        match name {
            None | Some("" | ".CN") => {
                self.net_attrib_type = GBR_NETINFO_UNSPECIFIED;
                clear_all(self);
            }
            Some(".C") => {
                self.net_attrib_type &= !GBR_NETINFO_CMP;
                self.cmpref.clear();
            }
            Some(".N") => {
                self.net_attrib_type &= !GBR_NETINFO_NET;
                self.netname.clear();
            }
            Some(".P") => {
                self.net_attrib_type &= !GBR_NETINFO_PAD;
                self.padname.clear();
                self.pad_pin_function.clear();
            }
            Some(_) => {}
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GbrMetadata {
    pub aperture_metadata: GbrApertureMetadata,
    pub netlist_metadata: GbrNetlistMetadata,
    pub is_copper: bool,
}

impl GbrMetadata {
    pub fn set_aperture_attrib(&mut self, attrib: GbrApertureAttrib) {
        self.aperture_metadata.apert_attribute = attrib;
    }

    pub fn set_custom_aperture_attrib(&mut self, custom: &str) {
        self.aperture_metadata.apert_attribute = GbrApertureAttrib::Other;
        self.aperture_metadata.custom_attribute = custom.to_string();
    }

    pub fn set_net_attrib_type(&mut self, kind: i32) {
        self.netlist_metadata.net_attrib_type = kind;
    }

    pub fn set_net_name(&mut self, name: &str) {
        self.netlist_metadata.netname = name.to_string();
    }

    pub fn set_pad_name(&mut self, name: &str, use_utf8: bool, escape_string: bool) {
        self.netlist_metadata.padname.set_field(name, use_utf8, escape_string);
    }

    pub fn set_pad_pin_function(&mut self, function: &str, use_utf8: bool, escape_string: bool) {
        self.netlist_metadata.pad_pin_function.set_field(function, use_utf8, escape_string);
    }

    pub fn set_cmp_reference(&mut self, reference: &str) {
        self.netlist_metadata.cmpref = reference.to_string();
    }
}

impl GbrApertureMetadata {
    pub fn format(&self, use_x1_structured_comment: bool) -> String {
        format_aperture_attribute(self.apert_attribute, use_x1_structured_comment, &self.custom_attribute)
    }
}

pub fn format_aperture_attribute(attribute: GbrApertureAttrib, use_x1_structured_comment: bool, custom_attribute: &str) -> String {
    use GbrApertureAttrib::*;
    let mut comment = "";
    let attribute_string = match attribute {
        None => String::new(),
        EtchedCmp => "TA.AperFunction,EtchedComponent".into(),
        Conductor => "TA.AperFunction,Conductor".into(),
        EdgeCut => "TA.AperFunction,Profile".into(),
        ViaPad => "TA.AperFunction,ViaPad".into(),
        NonConductor => "TA.AperFunction,NonConductor".into(),
        ComponentPad => "TA.AperFunction,ComponentPad".into(),
        SmdPadSmDef => "TA.AperFunction,SMDPad,SMDef".into(),
        SmdPadCuDef => "TA.AperFunction,SMDPad,CuDef".into(),
        BgaPadSmDef => "TA.AperFunction,BGAPad,SMDef".into(),
        BgaPadCuDef => "TA.AperFunction,BGAPad,CuDef".into(),
        ConnectorPad => "TA.AperFunction,ConnectorPad".into(),
        WasherPad => "TA.AperFunction,WasherPad".into(),
        HeatsinkPad => "TA.AperFunction,HeatsinkPad".into(),
        TestPoint => "TA.AperFunction,TestPad".into(),
        FiducialGlbl => "TA.AperFunction,FiducialPad,Global".into(),
        FiducialLocal => "TA.AperFunction,FiducialPad,Local".into(),
        CastellatedPad => "TA.AperFunction,CastellatedPad".into(),
        CastellatedDrill => "TA.AperFunction,CastellatedDrill".into(),
        ViaDrill => "TA.AperFunction,ViaDrill".into(),
        Backdrill => "TA.AperFunction,BackDrill".into(),
        CmpDrill => "TA.AperFunction,ComponentDrill".into(),
        PressfitDrill => "TA.AperFunction,ComponentDrill,PressFit".into(),
        CmpOblongDrill => {
            comment = "aperture for slot hole";
            "TA.AperFunction,ComponentDrill".into()
        }
        CmpPosition => "TA.AperFunction,ComponentMain".into(),
        Pad1Pos | PadOtherPos => "TA.AperFunction,ComponentPin".into(),
        CmpBody => "TA.AperFunction,ComponentOutline,Body".into(),
        CmpLead2Lead => "TA.AperFunction,ComponentOutline,Lead2Lead".into(),
        CmpFootprint => "TA.AperFunction,ComponentOutline,Footprint".into(),
        CmpCourtyard => "TA.AperFunction,ComponentOutline,Courtyard".into(),
        Other => format!("TA.AperFunction,Other,{custom_attribute}"),
    };
    if attribute_string.is_empty() {
        return String::new();
    }
    let mut full = String::new();
    if !comment.is_empty() {
        full = format!("G04 {comment}*\n");
    }
    if use_x1_structured_comment {
        full.push_str(&format!("G04 #@! {attribute_string}*\n"));
    } else {
        full.push_str(&format!("%{attribute_string}*%\n"));
    }
    full
}

pub fn convert_not_allowed_chars_in_gerber(text: &str, allow_utf8_chars: bool, quote_string: bool) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    push_gerber_text(&mut out, text, allow_utf8_chars, quote_string);
    out
}

fn push_gerber_text(out: &mut String, text: &str, allow_utf8_chars: bool, quote_string: bool) {
    if quote_string {
        out.push('"');
    }
    for c in text.chars() {
        if matches!(c, '\\' | '%' | '*' | ',') || (c == '"' && quote_string) || (!allow_utf8_chars && !c.is_ascii()) {
            for unit in c.encode_utf16(&mut [0; 2]) {
                let _ = write!(out, "\\u{unit:04X}");
            }
        } else {
            out.push(c);
        }
    }
    if quote_string {
        out.push('"');
    }
}

impl GbrDataField {
    fn push_gerber_string(&self, out: &mut String) {
        if !self.field.is_empty() {
            push_gerber_text(out, &self.field, self.use_utf8, self.escape_string);
        }
    }
}

fn push_string_to_gerber(out: &mut String, text: &str) {
    if text.starts_with('"') && text.ends_with('"') {
        out.push_str(text);
    } else {
        push_gerber_text(out, text, false, false);
    }
}

pub fn format_net_attribute(last_net_attributes: &mut String, data: &GbrNetlistMetadata, use_x1_structured_comment: bool) -> Option<(String, bool)> {
    let (prepend, eol) = if use_x1_structured_comment { ("G04 #@! ", "*\n") } else { ("%", "*%\n") };
    if data.net_attrib_type == GBR_NETINFO_UNSPECIFIED {
        return Option::None;
    }
    let mut full = String::with_capacity(last_net_attributes.len() + 32);
    if data.net_attrib_type & GBR_NETINFO_PAD != 0 {
        full.push_str(prepend);
        full.push_str("TO.P,");
        push_string_to_gerber(&mut full, &data.cmpref);
        full.push(',');
        if !data.padname.is_empty() {
            data.padname.push_gerber_string(&mut full);
            if !data.pad_pin_function.is_empty() {
                full.push(',');
                data.pad_pin_function.push_gerber_string(&mut full);
            }
        }
        full.push_str(eol);
    }
    let pad_end = full.len();
    if data.net_attrib_type & GBR_NETINFO_NET != 0 {
        full.push_str(prepend);
        full.push_str("TO.N,");
        if !data.netname.is_empty() {
            push_string_to_gerber(&mut full, &data.netname);
        } else if !data.not_in_net {
            full.push_str("N/C");
        }
        full.push_str(eol);
    }
    let net_end = full.len();
    if data.net_attrib_type & GBR_NETINFO_CMP != 0 && data.net_attrib_type & GBR_NETINFO_PAD == 0 {
        full.push_str(prepend);
        full.push_str("TO.C,");
        push_string_to_gerber(&mut full, &data.cmpref);
        full.push_str(eol);
    }
    if *last_net_attributes == full {
        return Some((String::new(), false));
    }
    let (pad_attribute, net_attribute, cmp_attribute) = (&full[..pad_end], &full[pad_end..net_end], &full[net_end..]);
    let mut short = String::new();
    let mut clear_dict = false;
    let parts = [("TO.P,", pad_attribute, true), ("TO.N,", net_attribute, true), ("TO.C,", cmp_attribute, pad_attribute.is_empty())];
    for (key, attribute, may_clear_only) in parts {
        if !last_net_attributes.contains(key) {
            short.push_str(attribute);
        } else if attribute.is_empty() {
            if !data.try_keep_previous_attributes {
                clear_dict = true;
            } else if may_clear_only {
                short.insert_str(0, &format!("{prepend}{}{eol}", key.trim_end_matches(',')));
            }
        } else if !last_net_attributes.contains(attribute) {
            short.push_str(attribute);
        }
    }
    last_net_attributes.clone_from(&full);
    Some((if clear_dict { full } else { short }, clear_dict))
}

pub fn gbr_make_project_guid_from_string(text: &str) -> String {
    let mut name: Vec<u32> = text.chars().map(|c| c as u32).collect();
    while name.len() < 16 {
        name.push('X' as u32);
    }
    let mut index = 0;
    let mut next = || {
        let c = name[index];
        index += 1;
        c
    };
    let mut guid = String::new();
    for _ in 0..4 {
        let _ = write!(guid, "{:02x}", next() & 0xFF);
    }
    guid.push('-');
    for _ in 0..2 {
        let _ = write!(guid, "{:02x}", next() & 0xFF);
    }
    guid.push_str("-4");
    let first = (next() << 4) & 0xFF0;
    let peek = name[index];
    let _ = write!(guid, "{:03x}", first + ((peek >> 4) & 0x0F));
    guid.push_str("-9");
    let mut index2 = index;
    let high = (name[index2] & 0x0F) << 8;
    index2 += 1;
    let low = name[index2] & 0xFF;
    index2 += 1;
    let _ = write!(guid, "{:03x}", high + low);
    guid.push('-');
    for offset in 0..6 {
        let _ = write!(guid, "{:02x}", name[index2 + offset] & 0xFF);
    }
    guid
}
