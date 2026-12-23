// Port of KiCad 10.0.8 common/widgets/unit_binder.cpp (GetValue, SetValue, IsNull) and
// common/widgets/margin_offset_binder.cpp for the fields of the setup pages.

use kelvin_engine::libeval::numeric::NumericEvaluator;
use kelvin_engine::libeval::units::{EdaDataType, EdaUnits, IuScale, PCB_IU_SCALE, SCH_IU_SCALE, double_value_from_string_units, format_g};
use kelvin_engine::properties::units::{string_from_value, value_from_string};
use rune::{El, TextEdit, text};
use rune_kit::{Kit, TextInput};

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
        let mut evaluator = NumericEvaluator::new(units);
        if !evaluator.process(typed) {
            return Err("The text is not a length.".to_owned());
        }
        Ok(Some(value_from_string(self.scale, units, evaluator.result(), self.kind)))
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
        let typed = self.edit.text.trim();
        if typed.is_empty() {
            return Err("The text is not a number.".to_owned());
        }
        let mut evaluator = NumericEvaluator::new(EdaUnits::Unscaled);
        if !evaluator.process(typed) {
            return Err("The text is not a number.".to_owned());
        }
        evaluator
            .result()
            .parse::<f64>()
            .map(|value| value.clamp(self.range.0, self.range.1))
            .map_err(|_| "The text is not a number.".to_owned())
    }
}

pub struct Ratio {
    pub edit: TextEdit,
    shown: String,
    value: f64,
    units: EdaUnits,
}

const UNITY: IuScale = IuScale::new(1.0);

impl Ratio {
    pub fn new(value: f64) -> Ratio {
        let shown = string_from_value(&UNITY, EdaUnits::Unscaled, value, false, EdaDataType::Distance);
        Ratio { edit: TextEdit::new(&shown), shown, value, units: EdaUnits::Unscaled }
    }

    pub fn angle(value: f64) -> Ratio {
        let shown = crate::shell::model::field_angle(value);
        Ratio { edit: TextEdit::new(&shown), shown, value, units: EdaUnits::Unscaled }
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
        if typed.is_empty() {
            return Err("The text is not a number.".to_owned());
        }
        let mut evaluator = NumericEvaluator::new(EdaUnits::Unscaled);
        if !evaluator.process(typed) {
            return Err("The text is not a number.".to_owned());
        }
        let value = double_value_from_string_units(&UNITY, self.units, &self.edit.text, EdaDataType::Distance);
        if !value.is_finite() {
            return Err("The text is not a number.".to_owned());
        }
        Ok(if self.units == EdaUnits::Percent { value / 100.0 } else { value })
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

    pub fn get(&self, units: EdaUnits) -> Result<(Option<i64>, Option<f64>), String> {
        if self.edit.text == self.shown {
            return Ok((self.offset, self.ratio));
        }
        parse_margin(&self.edit.text, units)
    }
}

fn format_margin(offset: Option<i64>, ratio: Option<f64>, units: EdaUnits) -> String {
    let mut result = match offset {
        Some(offset) if offset != 0 => string_from_value(&PCB_IU_SCALE, units, offset as f64, false, EdaDataType::Distance),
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
    let mut normalized = String::new();
    let mut last_was_operator = true;
    for ch in input.trim().chars() {
        if (ch == '+' || ch == '-') && !last_was_operator {
            normalized.push(' ');
            normalized.push(ch);
            normalized.push(' ');
            last_was_operator = true;
        } else {
            normalized.push(ch);
            last_was_operator = ch == '+' || ch == '-';
        }
    }
    let (mut offset, mut ratio) = (0.0, 0.0);
    let (mut has_offset, mut has_ratio) = (false, false);
    let mut sign = 1.0;
    for term in normalized.split(' ').map(str::trim).filter(|term| !term.is_empty()) {
        match term {
            "+" => {
                sign = 1.0;
                continue;
            }
            "-" => {
                sign = -1.0;
                continue;
            }
            _ => {}
        }
        if let Some(number) = term.strip_suffix('%') {
            match number.trim().parse::<f64>() {
                Ok(value) => {
                    ratio += sign * value / 100.0;
                    has_ratio = true;
                }
                Err(_) => return Err("The text is not a length.".to_owned()),
            }
        } else {
            let mut evaluator = NumericEvaluator::new(units);
            if evaluator.process(term) && evaluator.result().parse::<f64>().is_ok() {
                offset += sign * value_from_string(&PCB_IU_SCALE, units, term, EdaDataType::Distance) as f64;
                has_offset = true;
            } else {
                return Err("The text is not a length.".to_owned());
            }
        }
        sign = 1.0;
    }
    Ok((has_offset.then_some(offset as i64), has_ratio.then_some(ratio)))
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
    TextInput::new(edit).width(Some(width)).invalid(invalid).label(spoken(&key)).on_edit(on_edit).build(k).key(key)
}

pub fn unit_input(k: &Kit, edit: &TextEdit, key: String, invalid: bool, width: f32, unit: &'static str, on_edit: impl for<'a> Fn(&'a mut State) -> &'a mut TextEdit + 'static) -> El {
    TextInput::new(edit)
        .width(Some(width))
        .invalid(invalid)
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
    let name = text(label.to_owned()).font(ty::LABEL).color(c.ink_muted).w(width).max_lines(1).truncate().help_when_truncated(label.to_owned());
    parts::field_row(name, field, false).min_h(space::ROW_H)
        .children(units.map(|u| text(u.to_owned()).font(ty::LABEL).color(c.ink_muted)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_that_is_not_a_length_is_an_error_not_zero() {
        let mut length = Length::new(Some(500_000), EdaUnits::Mm);
        assert_eq!(length.get(EdaUnits::Mm), Ok(Some(500_000)));
        length.edit = TextEdit::new("abc");
        assert_eq!(length.get(EdaUnits::Mm), Err("The text is not a length.".to_owned()));
        length.edit = TextEdit::new("");
        assert_eq!(length.get(EdaUnits::Mm), Ok(None));
        length.edit = TextEdit::new("0.5 + 0.5");
        assert_eq!(length.get(EdaUnits::Mm), Ok(Some(1_000_000)));
        length.edit = TextEdit::new("0.5mm");
        assert_eq!(length.get(EdaUnits::Mm), Ok(Some(500_000)));
    }

    #[test]
    fn a_number_that_is_not_a_number_is_an_error_not_the_old_value() {
        let mut number = Number::new(50.0, (20.0, 100.0));
        assert_eq!(number.get(), Ok(50.0));
        number.edit = TextEdit::new("abc");
        assert_eq!(number.get(), Err("The text is not a number.".to_owned()));
        number.edit = TextEdit::new("");
        assert_eq!(number.get(), Err("The text is not a number.".to_owned()));
        number.edit = TextEdit::new("150");
        assert_eq!(number.get(), Ok(100.0));
    }

}
