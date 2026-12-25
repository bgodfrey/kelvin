// Port of KiCad 10.0.8 common/gal/color4d.cpp and include/gal/color4d.h.

use std::hash::{Hash, Hasher};

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum EdaColor {
    UnspecifiedColor = -1,
    Black = 0,
    DarkDarkGray,
    DarkGray,
    LightGray,
    White,
    LightYellow,
    DarkBlue,
    DarkGreen,
    DarkCyan,
    DarkRed,
    DarkMagenta,
    DarkBrown,
    Blue,
    Green,
    Cyan,
    Red,
    Magenta,
    Brown,
    LightBlue,
    LightGreen,
    LightCyan,
    LightRed,
    LightMagenta,
    Yellow,
    PureBlue,
    PureGreen,
    PureCyan,
    PureRed,
    PureMagenta,
    PureYellow,
    LighterOrange,
    DarkOrange,
    Orange,
    LightOrange,
    PureOrange,
}

pub const NBCOLORS: i32 = 35;

pub struct StructColors {
    pub blue: u8,
    pub green: u8,
    pub red: u8,
    pub numcolor: i32,
    pub color_name: &'static str,
    pub light_color: i32,
}

const fn color_ref(blue: u8, green: u8, red: u8, numcolor: EdaColor, color_name: &'static str, light: EdaColor) -> StructColors {
    StructColors { blue, green, red, numcolor: numcolor as i32, color_name, light_color: light as i32 }
}

use EdaColor as E;

pub static COLOR_REFS: [StructColors; 35] = [
    color_ref(0, 0, 0, E::Black, "Black", E::DarkDarkGray),
    color_ref(72, 72, 72, E::DarkDarkGray, "Gray 1", E::DarkGray),
    color_ref(132, 132, 132, E::DarkGray, "Gray 2", E::LightGray),
    color_ref(194, 194, 194, E::LightGray, "Gray 3", E::White),
    color_ref(255, 255, 255, E::White, "White", E::White),
    color_ref(194, 255, 255, E::LightYellow, "L.Yellow", E::White),
    color_ref(191, 229, 255, E::LighterOrange, "L.Orange", E::White),
    color_ref(72, 0, 0, E::DarkBlue, "Blue 1", E::Blue),
    color_ref(0, 72, 0, E::DarkGreen, "Green 1", E::Green),
    color_ref(72, 72, 0, E::DarkCyan, "Cyan 1", E::Cyan),
    color_ref(0, 0, 72, E::DarkRed, "Red 1", E::Red),
    color_ref(72, 0, 72, E::DarkMagenta, "Magenta 1", E::Magenta),
    color_ref(0, 72, 72, E::DarkBrown, "Brown 1", E::Brown),
    color_ref(0, 77, 128, E::DarkOrange, "Orange 1", E::Orange),
    color_ref(132, 0, 0, E::Blue, "Blue 2", E::LightBlue),
    color_ref(0, 132, 0, E::Green, "Green 2", E::LightGreen),
    color_ref(132, 132, 0, E::Cyan, "Cyan 2", E::LightCyan),
    color_ref(0, 0, 132, E::Red, "Red 2", E::LightRed),
    color_ref(132, 0, 132, E::Magenta, "Magenta 2", E::LightMagenta),
    color_ref(0, 132, 132, E::Brown, "Brown 2", E::Yellow),
    color_ref(0, 102, 204, E::Orange, "Orange 2", E::LightOrange),
    color_ref(194, 0, 0, E::LightBlue, "Blue 3", E::PureBlue),
    color_ref(0, 194, 0, E::LightGreen, "Green 3", E::PureGreen),
    color_ref(194, 194, 0, E::LightCyan, "Cyan 3", E::PureCyan),
    color_ref(0, 0, 194, E::LightRed, "Red 3", E::PureRed),
    color_ref(194, 0, 194, E::LightMagenta, "Magenta 3", E::PureMagenta),
    color_ref(0, 194, 194, E::Yellow, "Yellow 3", E::PureYellow),
    color_ref(0, 133, 221, E::LightOrange, "Orange 3", E::PureOrange),
    color_ref(255, 0, 0, E::PureBlue, "Blue 4", E::White),
    color_ref(0, 255, 0, E::PureGreen, "Green 4", E::White),
    color_ref(255, 255, 0, E::PureCyan, "Cyan 4", E::White),
    color_ref(0, 0, 255, E::PureRed, "Red 4", E::White),
    color_ref(255, 0, 255, E::PureMagenta, "Magenta 4", E::White),
    color_ref(0, 255, 255, E::PureYellow, "Yellow 4", E::White),
    color_ref(0, 153, 255, E::PureOrange, "Orange 4", E::White),
];

#[derive(Debug, Clone)]
pub struct Color4d {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
    pub m_text: Option<String>,
}

impl Default for Color4d {
    fn default() -> Color4d {
        Color4d::new(0.0, 0.0, 0.0, 1.0)
    }
}

impl PartialEq for Color4d {
    fn eq(&self, other: &Color4d) -> bool {
        if self.m_text.is_some() || other.m_text.is_some() {
            return self.m_text.as_deref().unwrap_or("") == other.m_text.as_deref().unwrap_or("");
        }
        self.a == other.a && self.r == other.r && self.g == other.g && self.b == other.b
    }
}

impl PartialOrd for Color4d {
    fn partial_cmp(&self, other: &Color4d) -> Option<std::cmp::Ordering> {
        use std::cmp::Ordering::{Equal, Greater};
        match self.compare(other) {
            0 => Some(Equal),
            n if n < 0 => Some(std::cmp::Ordering::Less),
            _ => Some(Greater),
        }
    }
}

impl Hash for Color4d {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.r.to_bits().hash(state);
        self.b.to_bits().hash(state);
        self.g.to_bits().hash(state);
        self.a.to_bits().hash(state);
    }
}

use crate::ctext::ki_round;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WxColour {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
    pub alpha: u8,
}

impl Color4d {
    pub const UNSPECIFIED: Color4d = Color4d { r: 0.0, g: 0.0, b: 0.0, a: 0.0, m_text: None };
    pub const WHITE: Color4d = Color4d { r: 1.0, g: 1.0, b: 1.0, a: 1.0, m_text: None };
    pub const BLACK: Color4d = Color4d { r: 0.0, g: 0.0, b: 0.0, a: 1.0, m_text: None };
    pub const CLEAR: Color4d = Color4d { r: 1.0, g: 0.0, b: 1.0, a: 0.0, m_text: None };

    pub fn new(r: f64, g: f64, b: f64, a: f64) -> Color4d {
        Color4d { r, g, b, a, m_text: None }
    }

    pub fn from_eda_color(color: EdaColor) -> Color4d {
        let value = color as i32;
        if value <= EdaColor::UnspecifiedColor as i32 || value >= NBCOLORS {
            return Color4d::UNSPECIFIED;
        }
        match COLOR_REFS.iter().find(|entry| entry.numcolor == value) {
            Some(entry) => Color4d::new(f64::from(entry.red) / 255.0, f64::from(entry.green) / 255.0, f64::from(entry.blue) / 255.0, 1.0),
            None => Color4d::UNSPECIFIED,
        }
    }

    pub fn from_colour(colour: WxColour) -> Color4d {
        Color4d::new(f64::from(colour.red) / 255.0, f64::from(colour.green) / 255.0, f64::from(colour.blue) / 255.0, f64::from(colour.alpha) / 255.0)
    }

    pub fn from_string(text: &str) -> Color4d {
        let mut color = Color4d::default();
        if !color.set_from_hex_string(text) && !color.set_from_wx_string(text) {
            color.m_text = Some(text.to_string());
        }
        color
    }

    pub fn from_css_rgba(&mut self, red: i32, green: i32, blue: i32, alpha: f64) -> &mut Color4d {
        self.r = f64::from(red.clamp(0, 255)) / 255.0;
        self.g = f64::from(green.clamp(0, 255)) / 255.0;
        self.b = f64::from(blue.clamp(0, 255)) / 255.0;
        self.a = alpha.clamp(0.0, 1.0);
        self.m_text = None;
        self
    }

    pub fn css_rgba(red: i32, green: i32, blue: i32, alpha: f64) -> Color4d {
        let mut color = Color4d::default();
        color.from_css_rgba(red, green, blue, alpha);
        color
    }

    pub fn set_from_wx_string(&mut self, text: &str) -> bool {
        match wx_colour_set(text) {
            Some(colour) => {
                *self = Color4d::from_colour(colour);
                true
            }
            None => false,
        }
    }

    pub fn to_css_string(&self) -> String {
        let c = self.to_colour();
        if c.alpha == 255 {
            format!("rgb({}, {}, {})", c.red, c.green, c.blue)
        } else {
            format!("rgba({}, {}, {}, {:.3})", c.red, c.green, c.blue, f64::from(c.alpha) / 255.0)
        }
    }

    pub fn set_from_hex_string(&mut self, text: &str) -> bool {
        let text = text.trim_matches(|c: char| c.is_ascii_whitespace());
        if text.chars().count() < 7 || !text.starts_with('#') {
            return false;
        }
        let digits: String = text[1..].chars().take_while(char::is_ascii_hexdigit).collect();
        let Ok(tmp) = u64::from_str_radix(&digits, 16) else {
            return false;
        };
        let channel = |shift: u32| f64::from(((tmp >> shift) & 0xFF) as u8) / 255.0;
        if text.chars().count() >= 9 {
            self.r = channel(24);
            self.g = channel(16);
            self.b = channel(8);
            self.a = channel(0);
        } else {
            self.r = channel(16);
            self.g = channel(8);
            self.b = channel(0);
            self.a = 1.0;
        }
        self.m_text = None;
        true
    }

    pub fn to_hex_string(&self) -> String {
        format!("#{:02X}{:02X}{:02X}{:02X}", ki_round(self.r * 255.0), ki_round(self.g * 255.0), ki_round(self.b * 255.0), ki_round(self.a * 255.0))
    }

    pub fn to_colour(&self) -> WxColour {
        let channel = |value: f64| (value * 255.0 + 0.5) as u8;
        WxColour { red: channel(self.r), green: channel(self.g), blue: channel(self.b), alpha: channel(self.a) }
    }

    pub fn legacy_mix(&self, other: &Color4d) -> Color4d {
        let mix = |x: f64, y: f64| f64::from((255.0 * x) as u32 | (255.0 * y) as u32) / 255.0;
        Color4d::new(mix(self.r, other.r), mix(self.g, other.g), mix(self.b, other.b), (other.a + self.a) / 2.0)
    }

    pub fn to_hsl(&self) -> (f64, f64, f64) {
        let min = self.r.min(self.g.min(self.b));
        let max = self.r.max(self.g.max(self.b));
        let diff = max - min;
        let lightness = (max + min) / 2.0;
        let saturation = if lightness >= 1.0 { 0.0 } else { diff / (1.0 - (2.0 * lightness - 1.0).abs()) };
        let hue = if diff <= 0.0 {
            0.0
        } else if max == self.r {
            (self.g - self.b) / diff
        } else if max == self.g {
            (self.b - self.r) / diff + 2.0
        } else {
            (self.r - self.g) / diff + 4.0
        };
        let mut hue = if hue > 0.0 { hue * 60.0 } else { hue * 60.0 + 360.0 };
        while hue < 0.0 {
            hue += 360.0;
        }
        (hue, saturation, lightness)
    }

    pub fn from_hsl(&mut self, hue: f64, saturation: f64, lightness: f64) {
        let p = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
        let scaled_hue = hue / 60.0;
        let q = p * (1.0 - ((scaled_hue % 2.0) - 1.0).abs());
        let base = lightness - p / 2.0;
        self.r = base;
        self.g = base;
        self.b = base;
        if scaled_hue < 1.0 {
            self.r += p;
            self.g += q;
        } else if scaled_hue < 2.0 {
            self.r += q;
            self.g += p;
        } else if scaled_hue < 3.0 {
            self.g += p;
            self.b += q;
        } else if scaled_hue < 4.0 {
            self.g += q;
            self.b += p;
        } else if scaled_hue < 5.0 {
            self.r += q;
            self.b += p;
        } else {
            self.r += p;
            self.b += q;
        }
        self.m_text = None;
    }

    pub fn brighten(&mut self, factor: f64) -> &mut Color4d {
        self.r = self.r * (1.0 - factor) + factor;
        self.g = self.g * (1.0 - factor) + factor;
        self.b = self.b * (1.0 - factor) + factor;
        self
    }

    pub fn darken(&mut self, factor: f64) -> &mut Color4d {
        self.r *= 1.0 - factor;
        self.g *= 1.0 - factor;
        self.b *= 1.0 - factor;
        self
    }

    pub fn invert(&mut self) -> &mut Color4d {
        self.r = 1.0 - self.r;
        self.g = 1.0 - self.g;
        self.b = 1.0 - self.b;
        self
    }

    pub fn desaturate(&mut self) -> &mut Color4d {
        if self.r == self.g && self.r == self.b {
            return self;
        }
        let (hue, _, lightness) = self.to_hsl();
        self.from_hsl(hue, 0.0, lightness);
        self
    }

    pub fn brightened(&self, factor: f64) -> Color4d {
        Color4d::new(self.r * (1.0 - factor) + factor, self.g * (1.0 - factor) + factor, self.b * (1.0 - factor) + factor, self.a)
    }

    pub fn darkened(&self, factor: f64) -> Color4d {
        Color4d::new(self.r * (1.0 - factor), self.g * (1.0 - factor), self.b * (1.0 - factor), self.a)
    }

    pub fn mix(&self, other: &Color4d, factor: f64) -> Color4d {
        Color4d::new(
            other.r * (1.0 - factor) + self.r * factor,
            other.g * (1.0 - factor) + self.g * factor,
            other.b * (1.0 - factor) + self.b * factor,
            self.a,
        )
    }

    pub fn with_alpha(&self, alpha: f64) -> Color4d {
        Color4d::new(self.r, self.g, self.b, alpha)
    }

    pub fn inverted(&self) -> Color4d {
        Color4d::new(1.0 - self.r, 1.0 - self.g, 1.0 - self.b, self.a)
    }

    pub fn get_brightness(&self) -> f64 {
        self.r * 0.299 + self.g * 0.587 + self.b * 0.117
    }

    pub fn to_hsv(&self, always_define_hue: bool) -> (f64, f64, f64) {
        let min = self.r.min(self.g).min(self.b);
        let max = self.r.max(self.g).max(self.b);
        let value = max;
        let delta = max - min;
        let undefined = if always_define_hue { 0.0 } else { f64::NAN };
        if max <= 0.0 {
            return (undefined, 0.0, value);
        }
        let saturation = delta / max;
        if delta == 0.0 {
            return (undefined, saturation, value);
        }
        let mut hue = if self.r >= max {
            (self.g - self.b) / delta
        } else if self.g >= max {
            2.0 + (self.b - self.r) / delta
        } else {
            4.0 + (self.r - self.g) / delta
        };
        hue *= 60.0;
        if hue < 0.0 {
            hue += 360.0;
        }
        (hue, saturation, value)
    }

    pub fn from_hsv(&mut self, hue: f64, saturation: f64, value: f64) {
        if saturation <= 0.0 {
            self.r = value;
            self.g = value;
            self.b = value;
            return;
        }
        let mut hh = hue;
        while hh >= 360.0 {
            hh -= 360.0;
        }
        hh /= 60.0;
        let i = hh as i32;
        let ff = hh - f64::from(i);
        let p = value * (1.0 - saturation);
        let q = value * (1.0 - saturation * ff);
        let t = value * (1.0 - saturation * (1.0 - ff));
        let (r, g, b) = match i {
            0 => (value, t, p),
            1 => (q, value, p),
            2 => (p, value, t),
            3 => (p, q, value),
            4 => (t, p, value),
            _ => (value, p, q),
        };
        self.r = r;
        self.g = g;
        self.b = b;
        self.m_text = None;
    }

    pub fn distance(&self, other: &Color4d) -> f64 {
        (self.r - other.r) * (self.r - other.r) + (self.g - other.g) * (self.g - other.g) + (self.b - other.b) * (self.b - other.b)
    }

    pub fn find_nearest_legacy_color(r: i32, g: i32, b: i32) -> i32 {
        let mut candidate = EdaColor::Black as i32;
        let mut nearest_distance = 255 * 255 * 3 + 1;
        for (trying, entry) in COLOR_REFS.iter().enumerate() {
            let (cr, cg, cb) = (i32::from(entry.red), i32::from(entry.green), i32::from(entry.blue));
            let distance = (r - cr) * (r - cr) + (g - cg) * (g - cg) + (b - cb) * (b - cb);
            if distance < nearest_distance && cr >= r && cg >= g && cb >= b {
                nearest_distance = distance;
                candidate = trying as i32;
            }
        }
        candidate
    }

    pub fn compare(&self, rhs: &Color4d) -> i32 {
        if self.m_text.is_some() || rhs.m_text.is_some() {
            let left = self.m_text.as_deref().unwrap_or("");
            let right = rhs.m_text.as_deref().unwrap_or("");
            return if left < right { -1 } else { 1 };
        }
        for (left, right) in [(self.r, rhs.r), (self.g, rhs.g), (self.b, rhs.b), (self.a, rhs.a)] {
            if left != right {
                return if left < right { -1 } else { 1 };
            }
        }
        0
    }

    pub fn relative_luminance(&self) -> f64 {
        let linear = |c: f64| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }

    pub fn to_json(&self) -> Value {
        match &self.m_text {
            Some(text) => Value::String(text.clone()),
            None => Value::String(self.to_css_string()),
        }
    }

    pub fn from_json(json: &Value) -> Option<Color4d> {
        let text = json.as_str()?;
        let mut color = Color4d::default();
        color.set_from_wx_string(text);
        Some(color)
    }
}

pub fn wx_colour_set(text: &str) -> Option<WxColour> {
    if text.is_empty() {
        return None;
    }
    if text.starts_with('#') && text.len() == 7 {
        let digits: String = text[1..].chars().take_while(char::is_ascii_hexdigit).collect();
        let tmp = u32::from_str_radix(&digits, 16).ok()?;
        return Some(WxColour { red: (tmp >> 16) as u8, green: (tmp >> 8) as u8, blue: tmp as u8, alpha: 255 });
    }
    if text.len() >= 3 && text[..3].eq_ignore_ascii_case("rgb") {
        return parse_css_colour(&text[3..]);
    }
    wx_colour_database(text)
}

fn parse_css_colour(rest: &str) -> Option<WxColour> {
    let (has_alpha, rest) = match rest.strip_prefix(['a', 'A']) {
        Some(tail) => (true, tail),
        None => (false, rest),
    };
    let rest = rest.trim_start().strip_prefix('(')?;
    let inner = rest.trim_end().strip_suffix(')')?;
    let fields: Vec<&str> = inner.split(',').map(str::trim).collect();
    if fields.len() != if has_alpha { 4 } else { 3 } {
        return None;
    }
    let mut channels = [0u8; 3];
    for (slot, field) in channels.iter_mut().zip(&fields) {
        *slot = match field.strip_suffix('%') {
            Some(percent) => (percent.parse::<f64>().ok()? * 2.55 + 0.5).clamp(0.0, 255.0) as u8,
            None => field.parse::<i64>().ok()?.clamp(0, 255) as u8,
        };
    }
    let alpha = if has_alpha {
        let value: f64 = fields[3].parse().ok()?;
        (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
    } else {
        255
    };
    Some(WxColour { red: channels[0], green: channels[1], blue: channels[2], alpha })
}

const WX_COLOUR_NAMES: &[(&str, [u8; 3])] = &[
    ("AQUAMARINE", [112, 219, 147]),
    ("BLACK", [0, 0, 0]),
    ("BLUE", [0, 0, 255]),
    ("BLUE VIOLET", [159, 95, 159]),
    ("BROWN", [165, 42, 42]),
    ("CADET BLUE", [95, 159, 159]),
    ("CORAL", [255, 127, 0]),
    ("CORNFLOWER BLUE", [66, 66, 111]),
    ("CYAN", [0, 255, 255]),
    ("DARK GREY", [47, 47, 47]),
    ("DARK GREEN", [47, 79, 47]),
    ("DARK OLIVE GREEN", [79, 79, 47]),
    ("DARK ORCHID", [153, 50, 204]),
    ("DARK SLATE BLUE", [107, 35, 142]),
    ("DARK SLATE GREY", [47, 79, 79]),
    ("DARK TURQUOISE", [112, 147, 219]),
    ("DIM GREY", [84, 84, 84]),
    ("FIREBRICK", [142, 35, 35]),
    ("FOREST GREEN", [35, 142, 35]),
    ("GOLD", [204, 127, 50]),
    ("GOLDENROD", [219, 219, 112]),
    ("GREY", [128, 128, 128]),
    ("GREEN", [0, 255, 0]),
    ("GREEN YELLOW", [147, 219, 112]),
    ("INDIAN RED", [79, 47, 47]),
    ("KHAKI", [159, 159, 95]),
    ("LIGHT BLUE", [191, 216, 216]),
    ("LIGHT GREY", [192, 192, 192]),
    ("LIGHT STEEL BLUE", [143, 143, 188]),
    ("LIME GREEN", [50, 204, 50]),
    ("LIGHT MAGENTA", [255, 0, 255]),
    ("MAGENTA", [255, 0, 255]),
    ("MAROON", [142, 35, 107]),
    ("MEDIUM AQUAMARINE", [50, 204, 153]),
    ("MEDIUM GREY", [100, 100, 100]),
    ("MEDIUM BLUE", [50, 50, 204]),
    ("MEDIUM FOREST GREEN", [107, 142, 35]),
    ("MEDIUM GOLDENROD", [234, 234, 173]),
    ("MEDIUM ORCHID", [147, 112, 219]),
    ("MEDIUM SEA GREEN", [66, 111, 66]),
    ("MEDIUM SLATE BLUE", [127, 0, 255]),
    ("MEDIUM SPRING GREEN", [127, 255, 0]),
    ("MEDIUM TURQUOISE", [112, 219, 219]),
    ("MEDIUM VIOLET RED", [219, 112, 147]),
    ("MIDNIGHT BLUE", [47, 47, 79]),
    ("NAVY", [35, 35, 142]),
    ("ORANGE", [204, 50, 50]),
    ("ORANGE RED", [255, 0, 127]),
    ("ORCHID", [219, 112, 219]),
    ("PALE GREEN", [143, 188, 143]),
    ("PINK", [188, 143, 143]),
    ("PLUM", [234, 173, 234]),
    ("PURPLE", [176, 0, 255]),
    ("RED", [255, 0, 0]),
    ("SALMON", [111, 66, 66]),
    ("SEA GREEN", [35, 142, 107]),
    ("SIENNA", [142, 107, 35]),
    ("SKY BLUE", [50, 153, 204]),
    ("SLATE BLUE", [0, 127, 255]),
    ("SPRING GREEN", [0, 255, 127]),
    ("STEEL BLUE", [35, 107, 142]),
    ("TAN", [219, 147, 112]),
    ("THISTLE", [216, 191, 216]),
    ("TURQUOISE", [173, 234, 234]),
    ("VIOLET", [79, 47, 79]),
    ("VIOLET RED", [204, 50, 153]),
    ("WHEAT", [216, 216, 191]),
    ("WHITE", [255, 255, 255]),
    ("YELLOW", [255, 255, 0]),
    ("YELLOW GREEN", [153, 204, 50]),
];

fn wx_colour_database(name: &str) -> Option<WxColour> {
    let upper = name.to_uppercase();
    let find = |key: &str| WX_COLOUR_NAMES.iter().find(|(entry, _)| *entry == key).map(|(_, [red, green, blue])| WxColour { red: *red, green: *green, blue: *blue, alpha: 255 });
    find(&upper).or_else(|| find(&upper.replace("GRAY", "GREY")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near_hex(color: &Color4d, r: u8, g: u8, b: u8) -> bool {
        let tolerance = 0.5 / 255.0;
        (color.r - f64::from(r) / 255.0).abs() <= tolerance
            && (color.g - f64::from(g) / 255.0).abs() <= tolerance
            && (color.b - f64::from(b) / 255.0).abs() <= tolerance
            && (color.a - 1.0).abs() <= tolerance
    }

    #[test]
    fn invert_brighten_darken_alpha() {
        let start = Color4d::new(0.0, 0.25, 1.0, 1.0);
        let expected = Color4d::new(1.0, 0.75, 0.0, 1.0);
        assert_eq!(start.inverted(), expected);
        let mut inverted = start.clone();
        assert_eq!(*inverted.invert(), expected);

        for (start, factor, expected) in [
            (Color4d::new(0.0, 0.0, 0.0, 1.0), 0.5, Color4d::new(0.5, 0.5, 0.5, 1.0)),
            (Color4d::new(0.0, 0.5, 1.0, 1.0), 0.5, Color4d::new(0.5, 0.75, 1.0, 1.0)),
        ] {
            assert_eq!(start.brightened(factor), expected);
            let mut copy = start.clone();
            assert_eq!(*copy.brighten(factor), expected);
        }
        for (start, factor, expected) in [
            (Color4d::new(0.0, 0.0, 0.0, 1.0), 0.5, Color4d::new(0.0, 0.0, 0.0, 1.0)),
            (Color4d::new(1.0, 1.0, 1.0, 1.0), 0.5, Color4d::new(0.5, 0.5, 0.5, 1.0)),
        ] {
            assert_eq!(start.darkened(factor), expected);
            let mut copy = start.clone();
            assert_eq!(*copy.darken(factor), expected);
        }
        for (start, expected) in [
            (Color4d::new(0.0, 0.0, 0.0, 1.0), Color4d::new(0.0, 0.0, 0.0, 0.5)),
            (Color4d::new(0.0, 0.5, 1.0, 1.0), Color4d::new(0.0, 0.5, 1.0, 0.5)),
        ] {
            assert_eq!(start.with_alpha(0.5), expected);
        }
    }

    #[test]
    fn from_hsv_round_trips() {
        let cases = [
            (10.0, 0.71, 0.66, 168, 69, 49),
            (15.0, 0.96, 0.34, 87, 24, 3),
            (120.0, 0.50, 0.50, 64, 128, 64),
            (190.0, 0.32, 0.97, 168, 234, 247),
            (240.0, 0.15, 0.75, 163, 163, 191),
            (240.0, 0.90, 0.75, 19, 19, 191),
            (310.0, 0.71, 0.66, 168, 49, 148),
            (331.0, 0.15, 0.85, 217, 184, 200),
        ];
        for (h, s, v, r, g, b) in cases {
            let mut color = Color4d::default();
            color.from_hsv(h, s, v);
            let (new_h, new_s, new_v) = color.to_hsv(false);
            assert!(near_hex(&color, r, g, b), "{h} {s} {v}");
            for (expected, actual) in [(h, new_h), (s, new_s), (v, new_v)] {
                assert!((expected - actual).abs() / expected * 100.0 <= 0.0001, "{expected} {actual}");
            }
        }
    }

    #[test]
    fn from_hsl_round_trips() {
        let cases = [
            (10.0, 0.71, 0.66, 230, 127, 107),
            (15.0, 0.96, 0.34, 170, 45, 3),
            (120.0, 0.5, 0.5, 64, 191, 64),
            (190.0, 0.32, 0.97, 245, 249, 250),
            (240.0, 0.15, 0.75, 182, 182, 201),
            (240.0, 0.90, 0.75, 134, 134, 249),
            (310.0, 0.71, 0.66, 230, 107, 209),
            (331.0, 0.15, 0.85, 222, 211, 217),
        ];
        for (h, s, l, r, g, b) in cases {
            let mut color = Color4d::default();
            color.from_hsl(h, s, l);
            let (new_h, new_s, new_l) = color.to_hsl();
            assert!(near_hex(&color, r, g, b), "{h} {s} {l}");
            for (expected, actual) in [(h, new_h), (s, new_s), (l, new_l)] {
                assert!((expected - actual).abs() / expected * 100.0 <= 0.0001, "{expected} {actual}");
            }
        }
    }

    #[test]
    fn wx_conversion() {
        let cases = [
            (WxColour { red: 0, green: 0, blue: 0, alpha: 0 }, Color4d::new(0.0, 0.0, 0.0, 0.0)),
            (WxColour { red: 0x66, green: 0x80, blue: 0x99, alpha: 0xB3 }, Color4d::new(0.4, 0.5, 0.6, 0.7)),
            (WxColour { red: 0xFF, green: 0xFF, blue: 0xFF, alpha: 0xFF }, Color4d::new(1.0, 1.0, 1.0, 1.0)),
            (WxColour { red: 0xFF, green: 0, blue: 0, alpha: 0xFF }, Color4d::new(0.999, 0.001, 0.0, 1.0)),
        ];
        let tolerance = 0.5 / 255.0;
        for (wx, c4d) in cases {
            assert_eq!(c4d.to_colour(), wx);
            let converted = Color4d::from_colour(wx);
            for (x, y) in [(converted.r, c4d.r), (converted.g, c4d.g), (converted.b, c4d.b), (converted.a, c4d.a)] {
                assert!((x - y).abs() <= tolerance);
            }
        }
    }

    #[test]
    fn string_forms() {
        assert_eq!(Color4d::from_string("#FF000080").to_hex_string(), "#FF000080");
        assert_eq!(Color4d::from_string("rgba(220, 9, 13, 0.855)").to_css_string(), "rgba(220, 9, 13, 0.855)");
        assert_eq!(Color4d::from_string("rgb(1, 2, 3)").to_css_string(), "rgb(1, 2, 3)");
        assert_eq!(Color4d::from_string("RED").to_css_string(), "rgb(255, 0, 0)");
        assert_eq!(Color4d::from_string("not a colour").m_text.as_deref(), Some("not a colour"));
        assert_eq!(Color4d::css_rgba(255, 255, 255, 0.0).to_css_string(), "rgba(255, 255, 255, 0.000)");
    }

    #[test]
    fn legacy_palette() {
        assert_eq!(Color4d::from_eda_color(EdaColor::PureRed).to_css_string(), "rgb(255, 0, 0)");
        assert_eq!(Color4d::from_eda_color(EdaColor::UnspecifiedColor), Color4d::UNSPECIFIED);
        assert_eq!(Color4d::find_nearest_legacy_color(0, 0, 0), 0);
    }
}
