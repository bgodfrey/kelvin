// Port of KiCad 10.0.8 common/widgets/unit_binder.cpp (GetValue, SetValue, IsNull) and
// common/widgets/margin_offset_binder.cpp for the fields of the setup pages.

use kelvin_engine::libeval::units::{EdaDataType, EdaUnits, IuScale, PCB_IU_SCALE, SCH_IU_SCALE, format_g};
use kelvin_engine::properties::units::string_from_value;
use rune::{El, TextEdit, text};
use rune_kit::{Kit, TextInput};

use crate::measurement;
use crate::shell::{State, parts};
use crate::theme::{Colors, space, text as ty};

pub const LABEL_W: f32 = 220.0;
pub const INPUT_W: f32 = 110.0;

pub struct Length {
    pub edit: TextEdit,
    shown: String,
    value: Option<i64>,
    kind: EdaDataType,
    scale: &'static IuScale,
}

pub fn units_label(units: EdaUnits) -> &'static str {
    match units {
        EdaUnits::Mils => "mil",
        EdaUnits::Inch => "in",
        _ => "mm",
    }
}

impl Length {
    pub fn new(value: Option<i64>, units: EdaUnits) -> Length {
        Length::of(value, units, EdaDataType::Distance)
    }

    pub fn of(value: Option<i64>, units: EdaUnits, kind: EdaDataType) -> Length {
        Length::scaled(value, units, kind, &PCB_IU_SCALE)
    }

    pub fn schematic(value: Option<i64>, units: EdaUnits) -> Length {
        Length::scaled(value, units, EdaDataType::Distance, &SCH_IU_SCALE)
    }

    fn scaled(value: Option<i64>, units: EdaUnits, kind: EdaDataType, scale: &'static IuScale) -> Length {
        let shown = value.map_or_else(String::new, |v| string_from_value(scale, units, v as f64, false, kind));
        Length { edit: TextEdit::new(&shown), shown, value, kind, scale }
    }

    pub(super) fn preview(&self, label: &str, units: EdaUnits) -> Option<String> {
        calculation(&self.edit, label, || {
            let value = self.get(units).ok()??;
            Some(string_from_value(self.scale, units, value as f64, true, self.kind))
        })
    }

    pub fn changed(&self) -> bool {
        self.edit.text != self.shown
    }

    pub fn get(&self, units: EdaUnits) -> Result<Option<i64>, String> {
        let typed = self.edit.text.trim();
        if self.edit.text == self.shown {
            return Ok(self.value);
        }
        if typed.is_empty() {
            return Ok(None);
        }
        measurement::integer(self.scale, units, typed, self.kind).map(Some).ok_or_else(|| match self.kind {
            EdaDataType::Area => "Enter an area such as 4 mm².",
            EdaDataType::Time => "Enter a time in ps or fs.",
            EdaDataType::LengthDelay => "Enter a delay per unit of length.",
            _ => "Enter a length such as 0.2 mm.",
        }.to_owned())
    }
}

pub struct Number {
    pub edit: TextEdit,
    shown: String,
    value: f64,
    range: (f64, f64),
}

impl Number {
    pub fn new(value: f64, range: (f64, f64)) -> Number {
        let value = value.clamp(range.0, range.1);
        let shown = format!("{value:.0}");
        Number { edit: TextEdit::new(&shown), shown, value, range }
    }

    pub fn get(&self) -> Result<f64, String> {
        if self.edit.text == self.shown {
            return Ok(self.value);
        }
        scalar(&self.edit.text)
            .map(|value| value.clamp(self.range.0, self.range.1))
            .ok_or_else(|| format!("Enter a number from {} to {}.", self.range.0, self.range.1))
    }
}

pub struct Ratio {
    pub edit: TextEdit,
    shown: String,
    value: f64,
    units: EdaUnits,
}

const UNITY: IuScale = IuScale::new(1.0);

fn scalar(input: &str) -> Option<f64> {
    if !input.trim().bytes().all(|ch| ch.is_ascii_digit() || b" .,+-*/()eE".contains(&ch)) {
        return None;
    }
    measurement::value(&UNITY, EdaUnits::Unscaled, input, EdaDataType::Unitless)
}

impl Ratio {
    pub fn new(value: f64) -> Ratio {
        let shown = string_from_value(&UNITY, EdaUnits::Unscaled, value, false, EdaDataType::Distance);
        Ratio { edit: TextEdit::new(&shown), shown, value, units: EdaUnits::Unscaled }
    }

    pub fn angle(value: f64) -> Ratio {
        let shown = crate::shell::model::field_angle(value);
        Ratio { edit: TextEdit::new(&shown), shown, value, units: EdaUnits::Degrees }
    }

    pub(super) fn preview(&self, label: &str) -> Option<String> {
        calculation(&self.edit, label, || {
            let value = self.get().ok()?;
            let display = if self.units == EdaUnits::Percent { value * 100.0 } else { value };
            Some(string_from_value(&UNITY, self.units, display, true, EdaDataType::Unitless))
        })
    }

    pub fn percent(fraction: f64) -> Ratio {
        let shown = string_from_value(&UNITY, EdaUnits::Percent, fraction * 100.0, false, EdaDataType::Distance);
        Ratio { edit: TextEdit::new(&shown), shown, value: fraction, units: EdaUnits::Percent }
    }

    pub fn get(&self) -> Result<f64, String> {
        if self.edit.text == self.shown {
            return Ok(self.value);
        }
        let typed = self.edit.text.trim();
        match self.units {
            EdaUnits::Percent => scalar(typed.strip_suffix('%').unwrap_or(typed))
                .map(|percent| percent / 100.0)
                .ok_or_else(|| "Enter a percentage such as 25%.".to_owned()),
            EdaUnits::Degrees => measurement::value(&UNITY, self.units, typed, EdaDataType::Unitless)
                .ok_or_else(|| "Enter an angle such as 45°.".to_owned()),
            _ => scalar(typed).ok_or_else(|| "Enter a number or an expression such as 1/2.".to_owned()),
        }
    }
}

pub struct Margin {
    pub edit: TextEdit,
    shown: String,
    offset: Option<i64>,
    ratio: Option<f64>,
}

impl Margin {
    pub fn new(offset: Option<i64>, ratio: Option<f64>, units: EdaUnits) -> Margin {
        let shown = format_margin(offset, ratio, units);
        Margin { edit: TextEdit::new(&shown), shown, offset, ratio }
    }

    pub(super) fn preview(&self, units: EdaUnits) -> Option<String> {
        calculation(&self.edit, "Solder paste clearance", || {
            let (offset, ratio) = self.get(units).ok()?;
            let display = format_margin(offset, ratio, units);
            Some(if display.is_empty() { "0".to_owned() } else { display })
        })
    }

    pub fn get(&self, units: EdaUnits) -> Result<(Option<i64>, Option<f64>), String> {
        if self.edit.text == self.shown {
            return Ok((self.offset, self.ratio));
        }
        parse_margin(&self.edit.text, units)
    }
}

fn format_margin(offset: Option<i64>, ratio: Option<f64>, units: EdaUnits) -> String {
    let mut result = match offset {
        Some(offset) if offset != 0 => string_from_value(&PCB_IU_SCALE, units, offset as f64, true, EdaDataType::Distance),
        _ => String::new(),
    };
    if let Some(ratio) = ratio.filter(|ratio| ratio.abs() > 1e-9) {
        let percent = ratio * 100.0;
        if result.is_empty() {
            result = format!("{}%", format_g(percent, 4));
        } else if percent >= 0.0 {
            result += &format!(" + {}%", format_g(percent, 4));
        } else {
            result += &format!(" - {}%", format_g(-percent, 4));
        }
    }
    result
}

fn parse_margin(input: &str, units: EdaUnits) -> Result<(Option<i64>, Option<f64>), String> {
    let input = input.trim();
    if input.is_empty() {
        return Ok((None, None));
    }
    let invalid = || "Enter a length, a percentage or both, such as 0.1 mm - 5%.".to_owned();
    let (mut offset, mut ratio) = (None::<i64>, None::<f64>);
    let (mut start, mut depth, mut sign_allowed) = (0, 0, true);
    for (end, ch) in input.char_indices().chain([(input.len(), ' ')]) {
        if end == input.len() || (depth == 0 && !sign_allowed && matches!(ch, '+' | '-')) {
            let term = input[start..end].trim();
            if let Some(percent) = term.strip_suffix('%') {
                let sum = ratio.unwrap_or_default() + scalar(percent).ok_or_else(invalid)? / 100.0;
                if !sum.is_finite() { return Err(invalid()); }
                ratio = Some(sum);
            } else {
                let value = measurement::integer(&PCB_IU_SCALE, units, term, EdaDataType::Distance).ok_or_else(invalid)?;
                offset = Some(offset.unwrap_or_default().checked_add(value).ok_or_else(invalid)?);
            }
            start = end;
        }
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if !ch.is_whitespace() {
            sign_allowed = matches!(ch, '+' | '-' | '*' | '/' | '(' | 'e' | 'E');
        }
    }
    Ok((offset, ratio))
}

pub fn required(length: &Length, units: EdaUnits, field: &str) -> Result<i64, (String, String)> {
    length
        .get(units)
        .map_err(|message| (field.to_owned(), message))?
        .ok_or_else(|| (field.to_owned(), "Enter a length.".to_owned()))
}

pub fn optional(length: &Length, units: EdaUnits, field: &str) -> Result<Option<i64>, (String, String)> {
    length.get(units).map_err(|message| (field.to_owned(), message))
}

pub fn number(value: &Number, field: &str) -> Result<f64, (String, String)> {
    value.get().map_err(|message| (field.to_owned(), message))
}

pub fn ratio(value: &Ratio, field: &str) -> Result<f64, (String, String)> {
    value.get().map_err(|message| (field.to_owned(), message))
}

fn calculation(edit: &TextEdit, label: &str, result: impl FnOnce() -> Option<String>) -> Option<String> {
    if !edit.focused || !edit.text.contains(['+', '-', '/', '*', '(', '"']) && !edit.text.chars().any(char::is_alphabetic) {
        return None;
    }
    let value = result()?;
    (value != edit.text.trim()).then(|| format!("{} = {value}", label.trim_end_matches(':')))
}

fn checked(input: TextInput, invalid: bool) -> TextInput {
    if !invalid { return input; }
    input.invalid(true).on_change(|s: &mut State, _| {
        let d = super::dialog(s);
        let page = d.current;
        d.fault = d.pages[page].body.args(d.units).err().map(|(field, message)| super::Fault { page, field, message });
    })
}

fn spoken(key: &str) -> String {
    let mut words = String::with_capacity(key.len() + 4);
    let mut chars = key.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '_' | '-' => words.push(' '),
            '.' => words.push_str(", "),
            '[' => {
                let inside: String = chars.by_ref().take_while(|&ch| ch != ']').collect();
                words.push(' ');
                match inside.parse::<usize>() {
                    Ok(index) => words.push_str(&(index + 1).to_string()),
                    Err(_) => words.push_str(&inside),
                }
            }
            ch => words.push(ch),
        }
    }
    let words = words.trim();
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

pub fn input(k: &Kit, edit: &TextEdit, key: String, invalid: bool, width: f32, on_edit: impl for<'a> Fn(&'a mut State) -> &'a mut TextEdit + 'static) -> El {
    checked(TextInput::new(edit), invalid).width(Some(width)).label(spoken(&key)).on_edit(on_edit).build(k).key(key)
}

pub fn unit_input(k: &Kit, edit: &TextEdit, key: String, invalid: bool, width: f32, unit: &'static str, on_edit: impl for<'a> Fn(&'a mut State) -> &'a mut TextEdit + 'static) -> El {
    checked(TextInput::new(edit), invalid)
        .width(Some(width))
        .label(format!("{}, {unit}", spoken(&key)))
        .text_style(ty::FIGURE)
        .trailing(text(unit).font(ty::LABEL).color(k.c.text_muted))
        .on_edit(on_edit)
        .build(k)
        .key(key)
}

pub(super) fn placeholder_kit(k: &Kit) -> Kit {
    let mut hint = k.clone();
    hint.ty.ui_compact = ty::LABEL.italic();
    hint.c.text_base = k.c.text_muted;
    hint.c.text_faint = k.c.text_muted;
    hint
}

pub fn labelled(c: &Colors, label: &str, field: El, units: Option<&str>) -> El {
    labelled_at(c, label, LABEL_W, field, units)
}

pub fn labelled_at(c: &Colors, label: &str, width: f32, field: El, units: Option<&str>) -> El {
    let name = text(label).font(ty::LABEL).color(c.ink_muted).w(width).max_lines(1).truncate().help_when_truncated(label);
    parts::field_row(name, field, false).min_h(space::ROW_H)
        .children(units.map(|u| text(u).font(ty::LABEL).color(c.ink_muted)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_that_is_not_a_length_is_an_error_not_zero() {
        let mut length = Length::new(Some(500_000), EdaUnits::Mm);
        assert_eq!(length.get(EdaUnits::Mm), Ok(Some(500_000)));
        length.edit = TextEdit::new("abc");
        assert!(length.get(EdaUnits::Mm).is_err());
        length.edit = TextEdit::new("");
        assert_eq!(length.get(EdaUnits::Mm), Ok(None));
        length.edit = TextEdit::new("0.5 + 0.5");
        assert_eq!(length.get(EdaUnits::Mm), Ok(Some(1_000_000)));
        length.edit = TextEdit::new("0.5mm");
        assert_eq!(length.get(EdaUnits::Mm), Ok(Some(500_000)));

        for (typed, nm) in [("1/8 in", 3_175_000), ("-1 3/8\"", -34_925_000), ("3/16 inch", 4_762_500)] {
            length.edit = TextEdit::new(typed);
            assert_eq!(length.get(EdaUnits::Mm), Ok(Some(nm)), "{typed}");
        }
        length.edit = TextEdit::new("2 1/4");
        assert_eq!(length.get(EdaUnits::Inch), Ok(Some(57_150_000)));
        for typed in ["2 1/0 in", "1 2/3/4 in", "1 2/8 mm", "1 2 3/8 inch"] {
            length.edit = TextEdit::new(typed);
            assert!(length.get(EdaUnits::Mm).is_err(), "{typed}");
        }
        let mut dash = Ratio::new(12.0);
        dash.edit = TextEdit::new("12+1/2");
        assert_eq!(dash.get(), Ok(12.5));
        dash.edit = TextEdit::new("3mm");
        assert!(dash.get().is_err());
        let mut offset = Ratio::percent(0.2);
        offset.edit = TextEdit::new("25%");
        assert_eq!(offset.get(), Ok(0.25));
        assert_eq!(parse_margin("1/4 mm - 5%", EdaUnits::Mm), Ok((Some(250_000), Some(-0.05))));
        assert_eq!(parse_margin("-5% + 3 mil", EdaUnits::Mm), Ok((Some(76_200), Some(-0.05))));
        for invalid in ["1/0", "3°", "1mm3", "0.1+", "1e100"] {
            length.edit = TextEdit::new(invalid);
            assert!(length.get(EdaUnits::Mm).is_err(), "{invalid}");
            assert!(parse_margin(invalid, EdaUnits::Mm).is_err(), "{invalid}");
        }
    }

}
