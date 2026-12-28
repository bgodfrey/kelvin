use serde_json::{Map, Value};

use super::report::{Category, Report};
use super::{Error, LIMIT_MM};

pub(super) struct Element {
    pub kind: String,
    pub id: String,
    map: Map<String, Value>,
}

pub(super) fn elements(source: &str) -> Result<Vec<Element>, Error> {
    let value: Value = serde_json::from_str(source).map_err(|error| Error::Json(error.to_string()))?;
    let Value::Array(items) = value else { return Err(Error::Shape("the top level must be an array of elements".to_owned())) };
    items
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            let Value::Object(mut map) = item else { return Err(Error::Shape(format!("element {index} is not an object"))) };
            let Some(Value::String(kind)) = map.remove("type") else { return Err(Error::Shape(format!("element {index} has no type"))) };
            let id = map.get(&format!("{kind}_id")).and_then(Value::as_str).map_or_else(|| format!("#{index}"), str::to_owned);
            Ok(Element { kind, id, map })
        })
        .collect()
}

fn number_with_unit(text: &str) -> Option<(f64, &str)> {
    let text = text.trim();
    let split = text.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+'))).unwrap_or(text.len());
    Some((text[..split].parse().ok()?, text[split..].trim()))
}

fn millimetres(value: &Value) -> Option<f64> {
    let mm = match value {
        Value::Number(number) => number.as_f64()?,
        Value::String(text) => {
            let (number, unit) = number_with_unit(text)?;
            number * match unit {
                "" | "mm" => 1.0,
                "um" | "\u{b5}m" => 0.001,
                "cm" => 10.0,
                "m" => 1000.0,
                "in" => 25.4,
                "mil" => 0.0254,
                _ => return None,
            }
        }
        _ => return None,
    };
    (mm.is_finite() && mm.abs() <= LIMIT_MM).then_some(mm)
}

fn degrees(value: &Value) -> Option<f64> {
    let angle = match value {
        Value::Number(number) => number.as_f64()?,
        Value::String(text) => match number_with_unit(text)? {
            (number, "" | "deg") => number,
            (number, "rad") => number.to_degrees(),
            _ => return None,
        },
        _ => return None,
    };
    angle.is_finite().then_some(angle)
}

fn layer_name(value: &Value) -> Option<String> {
    match value {
        Value::String(name) => Some(name.clone()),
        Value::Object(map) => map.get("name").and_then(Value::as_str).map(str::to_owned),
        _ => None,
    }
}

impl Element {
    fn take<T>(&mut self, key: &str, parse: impl FnOnce(&Value) -> Option<T>) -> Option<T> {
        let parsed = parse(self.map.get(key)?)?;
        self.map.remove(key);
        Some(parsed)
    }

    pub fn text(&mut self, key: &str) -> Option<String> {
        self.take(key, |value| value.as_str().map(str::to_owned))
    }

    pub fn mm(&mut self, key: &str) -> Option<f64> {
        self.take(key, millimetres)
    }

    pub fn degrees(&mut self, key: &str) -> Option<f64> {
        self.take(key, degrees)
    }

    pub fn integer(&mut self, key: &str) -> Option<i64> {
        self.take(key, Value::as_i64)
    }

    pub fn flag(&mut self, key: &str) -> Option<bool> {
        self.take(key, Value::as_bool)
    }

    pub fn layer(&mut self, key: &str) -> Option<String> {
        self.take(key, layer_name)
    }

    pub fn strings(&mut self, key: &str) -> Option<Vec<String>> {
        self.take(key, |value| value.as_array()?.iter().map(|item| item.as_str().map(str::to_owned)).collect())
    }

    pub fn string_lists(&mut self, key: &str) -> Option<Vec<Vec<String>>> {
        self.take(key, |value| value.as_array()?.iter().map(|list| list.as_array()?.iter().map(|item| item.as_str().map(str::to_owned)).collect()).collect())
    }

    pub fn layers(&mut self, key: &str) -> Option<Vec<String>> {
        self.take(key, |value| value.as_array()?.iter().map(layer_name).collect())
    }

    pub fn scalar(&mut self, key: &str) -> Option<String> {
        self.take(key, |value| match value {
            Value::String(text) => Some(text.clone()),
            Value::Number(number) => Some(number.to_string()),
            Value::Bool(flag) => Some(flag.to_string()),
            _ => None,
        })
    }

    pub fn keys(&self) -> Vec<String> {
        self.map.keys().cloned().collect()
    }

    pub fn point(&mut self, key: &str, report: &mut Report) -> Option<(f64, f64)> {
        let mut inner = self.object(key)?;
        let (x, y) = (inner.mm("x"), inner.mm("y"));
        inner.finish(report);
        Some((x?, y?))
    }

    pub fn object(&mut self, key: &str) -> Option<Element> {
        let map = self.take(key, |value| value.as_object().cloned())?;
        Some(Element { kind: format!("{}.{key}", self.kind), id: self.id.clone(), map })
    }

    pub fn objects(&mut self, key: &str) -> Option<Vec<Element>> {
        let items = self.take(key, |value| value.as_array()?.iter().map(|item| item.as_object().cloned()).collect::<Option<Vec<_>>>())?;
        let kind = format!("{}.{key}[]", self.kind);
        Some(items.into_iter().map(|map| Element { kind: kind.clone(), id: self.id.clone(), map }).collect())
    }

    pub fn points(&mut self, key: &str, report: &mut Report) -> Option<Vec<(f64, f64)>> {
        let items = self.objects(key)?;
        let mut points = Vec::with_capacity(items.len());
        let mut bad = false;
        for mut item in items {
            match (item.mm("x"), item.mm("y")) {
                (Some(x), Some(y)) => points.push((x, y)),
                _ => bad = true,
            }
            item.finish(report);
        }
        if bad {
            report.dropped(format!("{}.{key}: a point without usable x and y", self.kind), self.id.clone());
        }
        Some(points)
    }

    pub fn finish(mut self, report: &mut Report) {
        self.map.remove(&format!("{}_id", self.kind));
        for (key, value) in &self.map {
            let empty = match value {
                Value::Null => true,
                Value::Array(items) => items.is_empty(),
                Value::Object(map) => map.is_empty(),
                _ => false,
            };
            if !empty {
                report.add(Category::Field, format!("{}.{key}", self.kind), self.id.clone());
            }
        }
    }
}
