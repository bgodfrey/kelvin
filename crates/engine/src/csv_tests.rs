use crate::csv::{auto_decode_csv, write_lines};

fn grid(rows: &[&[&str]]) -> Vec<Vec<String>> {
    rows.iter().map(|row| row.iter().map(|cell| cell.to_string()).collect()).collect()
}

fn round_trip(data: &[Vec<String>]) -> Option<Vec<Vec<String>>> {
    auto_decode_csv(&write_lines(data))
}

#[test]
fn tables_survive_the_csv_round_trip() {
    let cases: [(&str, fn()); 7] = [("simple_grid", || {
                let data = grid(&[&["A1", "B1", "C1"], &["A2", "B2", "C2"], &["A3", "B3", "C3"]]);
                assert_eq!(round_trip(&data), Some(data));
                        }),
        ("empty_grid", || {
                assert_eq!(round_trip(&[]), None);
                        }),
        ("single_cell", || {
                let retrieved = round_trip(&grid(&[&["OnlyCell"]])).unwrap();
                assert_eq!((retrieved.len(), retrieved[0].len()), (1, 1));
                assert_eq!(retrieved[0][0], "OnlyCell");
                        }),
        ("with_commas", || {
                let data = grid(&[&["Value, with comma", "Normal"], &["Another, comma", "Also normal"]]);
                assert_eq!(round_trip(&data), Some(data));
                        }),
        ("with_quotes", || {
                let data = grid(&[&["\"Quoted value\"", "Normal"], &["Value with \"inner\" quotes", "Plain"]]);
                assert_eq!(round_trip(&data).unwrap().len(), data.len());
                        }),
        ("with_newlines_splits_the_rows_as_rapidcsv_does_without_quoted_line_breaks", || {
                let data = grid(&[&["Line1\nLine2", "Normal"], &["Single line", "Another\nmultiline"]]);
                assert_eq!(round_trip(&data).unwrap().len(), 4);
                        }),
        ("irregular_grid", || {
                let data = grid(&[&["A1", "B1", "C1", "D1"], &["A2", "B2"], &["A3", "B3", "C3"]]);
                let retrieved = round_trip(&data).unwrap();
                assert_eq!(retrieved.len(), data.len());
                for (row, original) in retrieved.iter().zip(&data) {
                    assert_eq!(&row[..original.len()], &original[..]);
                }
                        }),
    ];
    crate::test_ref::run_cases(&cases);
}
