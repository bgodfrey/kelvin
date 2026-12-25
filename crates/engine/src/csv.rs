// Port of KiCad 10.0.8 common/io/csv.cpp (CSV_WRITER::WriteLines, AutoDecodeCSV) and of the reader of
// thirdparty/rapidcsv/rapidcsv/rapidcsv.h that AutoDecodeCSV sets up.

pub fn write_lines(rows: &[Vec<String>]) -> String {
    let mut text = String::new();
    for row in rows {
        for (at, cell) in row.iter().enumerate() {
            text += if at == 0 { "\"" } else { ",\"" };
            text += &cell.replace('"', "\"\"");
            text.push('"');
        }
        text.push('\n');
    }
    text
}

use crate::ctext::{is_c_space, trim_c_space};

fn unquote(cell: &[u8]) -> String {
    match cell {
        [b'"', inner @ .., b'"'] => String::from_utf8_lossy(inner).replace("\"\"", "\""),
        _ => String::from_utf8_lossy(cell).into_owned(),
    }
}

pub fn parse_csv(input: &[u8], separator: u8) -> Vec<Vec<String>> {
    let input = input.strip_prefix(b"\xef\xbb\xbf").unwrap_or(input);
    let mut data: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell: Vec<u8> = Vec::new();
    let mut quoted = false;
    fn end_cell(cell: &mut Vec<u8>, row: &mut Vec<String>) {
        row.push(unquote(trim_c_space(cell)));
        cell.clear();
    }
    fn end_row(row: &mut Vec<String>, data: &mut Vec<Vec<String>>) {
        if !row[0].starts_with('#') {
            data.push(std::mem::take(row));
        }
        row.clear();
    }
    for &byte in input {
        match byte {
            b'"' => {
                if cell.iter().take_while(|&&c| c != b'"').all(|&c| is_c_space(c)) {
                    quoted = !quoted;
                }
                cell.push(byte);
            }
            _ if byte == separator && quoted => cell.push(byte),
            _ if byte == separator => end_cell(&mut cell, &mut row),
            b'\r' => {}
            b'\n' if row.is_empty() && cell.is_empty() => {}
            b'\n' => {
                end_cell(&mut cell, &mut row);
                end_row(&mut row, &mut data);
                quoted = false;
            }
            _ => cell.push(byte),
        }
    }
    if !(row.is_empty() && cell.is_empty()) {
        end_cell(&mut cell, &mut row);
        end_row(&mut row, &mut data);
    }
    data
}

pub fn auto_decode_csv(input: &str) -> Option<Vec<Vec<String>>> {
    let separator = if input.contains('\t') { b'\t' } else { b',' };
    let mut rows = parse_csv(input.as_bytes(), separator);
    let col_count = rows.first().map_or(0, Vec::len);
    for row in &mut rows {
        row.resize(col_count, String::new());
    }
    (col_count > 0).then_some(rows)
}
