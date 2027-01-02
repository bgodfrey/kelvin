
use crate::claimed;
use crate::io_error::IoError;
#[derive(Debug, Clone, PartialEq)]
pub enum Data {
    Real(Vec<f64>),
    Complex(Vec<(f64, f64)>),
}

impl Data {
    pub fn len(&self) -> usize {
        match self {
            Data::Real(values) => values.len(),
            Data::Complex(values) => values.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Vector {
    pub name: String,
    pub kind: String,
    pub data: Data,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RawPlot {
    pub title: String,
    pub plot_name: String,
    pub vectors: Vec<Vector>,
}

fn vector_name(written: &str, kind: &str) -> String {
    let inner = |prefix: &str| written.strip_prefix(prefix).and_then(|rest| rest.strip_suffix(')'));
    match kind {
        "voltage" => inner("v(").map_or_else(|| written.to_string(), str::to_string),
        "current" => inner("i(").map_or_else(|| written.to_string(), |name| format!("{name}#branch")),
        _ => written.to_string(),
    }
}

struct Reader<'b> {
    bytes: &'b [u8],
    at: usize,
}

impl<'b> Reader<'b> {
    fn line(&mut self) -> Option<&'b str> {
        if self.at >= self.bytes.len() {
            return None;
        }
        let rest = &self.bytes[self.at..];
        let end = rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len());
        self.at += (end + 1).min(rest.len());
        std::str::from_utf8(&rest[..end]).ok().map(|line| line.trim_end_matches('\r'))
    }

    fn text_value(&mut self, index: Option<usize>, complex: bool) -> Result<(f64, f64), IoError> {
        let invalid = || IoError::new("invalid value in text raw file");
        let line = self.line().ok_or_else(invalid)?;
        let mut parts = line.split_whitespace();
        if let Some(index) = index
            && parts.next().and_then(|s| s.parse::<usize>().ok()) != Some(index)
        {
            return Err(IoError::new("unexpected sample index in text raw file"));
        }
        let value = parts.next().ok_or_else(invalid)?;
        if parts.next().is_some() {
            return Err(invalid());
        }
        let (real, imag) = if complex { value.split_once(',').ok_or_else(invalid)? } else { (value, "0") };
        Ok((real.parse().map_err(|_| invalid())?, imag.parse().map_err(|_| invalid())?))
    }

    fn f64(&mut self) -> Result<f64, IoError> {
        let bytes = self.bytes.get(self.at..self.at + 8).ok_or_else(|| IoError::new("raw file ends inside its values"))?;
        self.at += 8;
        Ok(f64::from_le_bytes(bytes.try_into().expect("eight bytes")))
    }
}

pub fn read_raw(bytes: &[u8]) -> Result<Vec<RawPlot>, IoError> {
    let mut reader = Reader { bytes, at: 0 };
    let mut plots = Vec::new();
    while let Some(first) = reader.line() {
        if first.is_empty() {
            continue;
        }
        let mut title = String::new();
        let mut plot_name = String::new();
        let mut complex = false;
        let mut points = 0usize;
        let mut variables: Vec<(String, String)> = Vec::new();
        let mut line = Some(first);
        while let Some(text) = line {
            if let Some(value) = text.strip_prefix("Title:") {
                title = value.trim().to_string();
            } else if let Some(value) = text.strip_prefix("Plotname:") {
                plot_name = value.trim().to_string();
            } else if let Some(value) = text.strip_prefix("Flags:") {
                complex = value.split_whitespace().any(|flag| flag == "complex");
            } else if let Some(value) = text.strip_prefix("No. Points:") {
                points = value.trim().parse().map_err(|_| IoError::new(format!("bad point count in raw file: {value}")))?;
            } else if text == "Variables:" {
                line = None;
                while let Some(entry) = reader.line() {
                    let columns: Vec<&str> = entry.split_whitespace().collect();
                    if columns.len() < 3 || columns[0].parse::<usize>().is_err() {
                        line = Some(entry);
                        break;
                    }
                    variables.push((columns[1].to_string(), columns[2].to_string()));
                }
                continue;
            } else if matches!(text, "Binary:" | "Values:") {
                break;
            }
            line = reader.line();
        }
        let ascii = match line {
            Some("Binary:") => false,
            Some("Values:") => true,
            _ => return Err(IoError::new("missing raw file data")),
        };
        if variables.is_empty() {
            return Err(IoError::new("missing raw file variables"));
        }
        claimed::check("The number of points", (points as u64).saturating_mul(variables.len() as u64), size_of::<f64>(), bytes.len())?;
        let mut data: Vec<Data> = variables
            .iter()
            .map(|_| if complex { Data::Complex(Vec::with_capacity(points)) } else { Data::Real(Vec::with_capacity(points)) })
            .collect();
        for index in 0..points {
            for (column, values) in data.iter_mut().enumerate() {
                let sample = if ascii {
                    reader.text_value((column == 0).then_some(index), complex)?
                } else {
                    (reader.f64()?, if complex { reader.f64()? } else { 0.0 })
                };
                match values {
                    Data::Real(values) => values.push(sample.0),
                    Data::Complex(values) => values.push(sample),
                }
            }
        }
        let vectors = variables
            .into_iter()
            .zip(data)
            .map(|((written, kind), data)| Vector { name: vector_name(&written, &kind), kind, data })
            .collect();
        plots.push(RawPlot { title, plot_name, vectors });
    }
    Ok(plots)
}
