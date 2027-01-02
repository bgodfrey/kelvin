use super::{Field, Form, Input, TextEdit, Value, Values, field_length, length_nm};

impl Form {
    pub fn values(&self) -> Values {
        let first = |f: &Field| f.def.default.and_then(|d| serde_json::from_str(d).ok());
        self.fields.iter().filter_map(|f| Some((f.def.name.to_owned(), f.value(self.units).or_else(|| first(f))?))).collect()
    }

    pub fn saved(&self) -> Values {
        let saved = |f: &Field| match &f.input {
            Input::Text(edit) if f.is_length() => length_nm(edit.text.trim(), self.units).map(Value::from),
            Input::Text(_) if f.by_label => f.value(self.units).or_else(|| Some(Value::String(String::new()))),
            Input::Text(edit) => Some(Value::String(edit.text.clone())),
            Input::Toggle(on) => on.map(Value::Bool),
            Input::Choice(index) => index.map(Value::from),
            Input::Many(_) => f.value(self.units),
        };
        self.fields.iter().filter_map(|f| Some((f.def.name.to_owned(), saved(f)?))).collect()
    }

    pub fn restore(&mut self, saved: &Values) {
        let units = self.units;
        for f in &mut self.fields {
            let (is_length, choices) = (f.is_length(), f.choices().len());
            if let (Input::Many(ticked), Some(Value::Array(names))) = (&mut f.input, saved.get(f.def.name)) {
                for (on, pick) in ticked.iter_mut().zip(&f.picks) {
                    *on = names.iter().any(|name| name.as_str() == Some(pick.value.as_str()));
                }
                continue;
            }
            if !is_length && let Some(Value::String(text)) = saved.get(f.def.name) {
                f.set_text(text);
                continue;
            }
            match (&mut f.input, saved.get(f.def.name)) {
                (Input::Text(edit), Some(Value::Number(n))) if is_length => {
                    if let Some(nm) = n.as_i64() {
                        *edit = TextEdit::new(field_length(nm, units));
                    }
                }
                (Input::Toggle(on), Some(Value::Bool(saved))) => *on = Some(*saved),
                (Input::Choice(index), Some(Value::Number(n))) => {
                    if let Some(i) = n.as_u64().map(|i| i as usize).filter(|&i| i < choices) {
                        *index = Some(i);
                    }
                }
                _ => {}
            }
        }
    }
}
