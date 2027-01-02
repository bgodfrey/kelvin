use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvError {
    pub path: PathBuf,
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for CsvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} line {}: {}",
            self.path.display(),
            self.line,
            self.message
        )
    }
}

impl std::error::Error for CsvError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub text: String,
    pub raw: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub line: usize,
    pub start: usize,
    pub end: usize,
    pub content_end: usize,
    pub cells: Vec<Cell>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
    pub rows: Vec<Row>,
    pub bom: bool,
}

fn error(path: &Path, line: usize, message: impl Into<String>) -> CsvError {
    CsvError {
        path: path.to_path_buf(),
        line,
        message: message.into(),
    }
}

fn ending(bytes: &[u8], at: usize) -> usize {
    if bytes.get(at) == Some(&b'\r') && bytes.get(at + 1) == Some(&b'\n') {
        2
    } else if bytes.get(at) == Some(&b'\n') {
        1
    } else {
        0
    }
}

pub fn parse(path: &Path, original: Vec<u8>) -> Result<Table, CsvError> {
    let bom = original.starts_with(&[0xef, 0xbb, 0xbf]);
    let bytes = if bom {
        original[3..].to_vec()
    } else {
        original
    };
    if std::str::from_utf8(&bytes).is_err() {
        return Err(error(path, 1, "the file is not valid UTF-8"));
    }
    let mut rows = Vec::new();
    let mut at = 0;
    let mut line = 1;
    while at < bytes.len() {
        let start = at;
        let row_line = line;
        let mut cells = Vec::new();
        loop {
            let cell_start = at;
            let mut text = Vec::new();
            if bytes.get(at) == Some(&b'"') {
                at += 1;
                let mut closed = false;
                while at < bytes.len() {
                    match bytes[at] {
                        b'"' if bytes.get(at + 1) == Some(&b'"') => {
                            text.push(b'"');
                            at += 2;
                        }
                        b'"' => {
                            at += 1;
                            closed = true;
                            break;
                        }
                        byte => {
                            if byte == b'\n' {
                                line += 1;
                            }
                            text.push(byte);
                            at += 1;
                        }
                    }
                }
                if !closed {
                    return Err(error(path, row_line, "a quoted cell has no closing quote"));
                }
                match bytes.get(at) {
                    Some(b',') | Some(b'\n') | Some(b'\r') | None => {}
                    Some(_) => {
                        return Err(error(
                            path,
                            row_line,
                            "text follows the closing quote of a cell",
                        ));
                    }
                }
            } else {
                while let Some(&byte) = bytes.get(at) {
                    if matches!(byte, b',' | b'\n' | b'\r') {
                        break;
                    }
                    if byte == b'"' {
                        return Err(error(
                            path,
                            row_line,
                            "a quote is only allowed at the start of a quoted cell",
                        ));
                    }
                    text.push(byte);
                    at += 1;
                }
            }
            let raw_end = at;
            cells.push(Cell {
                text: String::from_utf8(text).expect("the file was checked as UTF-8"),
                raw: bytes[cell_start..raw_end].to_vec(),
            });
            if bytes.get(at) == Some(&b',') {
                at += 1;
                if at == bytes.len() || matches!(bytes.get(at), Some(b'\n' | b'\r')) {
                    cells.push(Cell {
                        text: String::new(),
                        raw: Vec::new(),
                    });
                } else {
                    continue;
                }
            }
            break;
        }
        let content_end = at;
        if bytes.get(at) == Some(&b'\r') && bytes.get(at + 1) != Some(&b'\n') {
            return Err(error(
                path,
                line,
                "a carriage return is not followed by a line feed",
            ));
        }
        let width = ending(&bytes, at);
        if width == 0 && at < bytes.len() {
            return Err(error(path, line, "the row does not end cleanly"));
        }
        at += width;
        if width != 0 {
            line += 1;
        }
        rows.push(Row {
            line: row_line,
            start,
            end: at,
            content_end,
            cells,
        });
    }
    if rows.is_empty() {
        return Err(error(path, 1, "the file is empty"));
    }
    Ok(Table {
        path: path.to_path_buf(),
        bytes,
        rows,
        bom,
    })
}

pub fn quote(text: &str) -> Vec<u8> {
    if text.contains([',', '"', '\n', '\r']) {
        let mut out = vec![b'"'];
        for byte in text.bytes() {
            if byte == b'"' {
                out.push(b'"');
            }
            out.push(byte);
        }
        out.push(b'"');
        out
    } else {
        text.as_bytes().to_vec()
    }
}

fn row_bytes(row: &Row, texts: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    for (index, text) in texts.iter().enumerate() {
        if index != 0 {
            out.push(b',');
        }
        if row.cells.get(index).is_some_and(|cell| cell.text == *text) {
            out.extend_from_slice(&row.cells[index].raw);
        } else {
            out.extend_from_slice(&quote(text));
        }
    }
    out
}

fn newline_at(table: &Table, row: &Row) -> Vec<u8> {
    table.bytes[row.content_end..row.end].to_vec()
}

fn preferred_newline(table: &Table) -> Vec<u8> {
    table
        .rows
        .last()
        .map(|row| newline_at(table, row))
        .filter(|bytes| !bytes.is_empty())
        .unwrap_or_else(|| b"\n".to_vec())
}

pub fn rewrite(
    table: &Table,
    replacements: &[(usize, Vec<String>)],
    removals: &[usize],
    additions: &[Vec<String>],
) -> Vec<u8> {
    let mut out = table.bytes.clone();
    let mut edits: Vec<(usize, usize, Vec<u8>)> = replacements
        .iter()
        .map(|(index, texts)| {
            let row = &table.rows[*index];
            let mut bytes = row_bytes(row, texts);
            bytes.extend_from_slice(&newline_at(table, row));
            (row.start, row.end, bytes)
        })
        .collect();
    edits.extend(removals.iter().map(|index| {
        let row = &table.rows[*index];
        (row.start, row.end, Vec::new())
    }));
    edits.sort_by_key(|(start, _, _)| usize::MAX - start);
    for (start, end, bytes) in edits {
        out.splice(start..end, bytes);
    }
    if !additions.is_empty() {
        let newline = preferred_newline(table);
        if !out.ends_with(b"\n") {
            out.extend_from_slice(&newline);
        }
        for texts in additions {
            for (index, text) in texts.iter().enumerate() {
                if index != 0 {
                    out.push(b',');
                }
                out.extend_from_slice(&quote(text));
            }
            out.extend_from_slice(&newline);
        }
    }
    if table.bom {
        let mut bom = vec![0xef, 0xbb, 0xbf];
        bom.extend_from_slice(&out);
        bom
    } else {
        out
    }
}
