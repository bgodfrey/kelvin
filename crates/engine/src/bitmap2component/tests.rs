use super::image::{ImageSize, SizeUnit, format_output_size, stated_density};
use super::potrace::{Bitmap, Params, Segment, Sign, trace};
use super::{OutputFormat, convert_bitmap};

const ART: [&str; 26] = [
    "................................",
    "................................",
    "........................###.....",
    "...........#............###.....",
    ".......#########........###.....",
    "......###########...............",
    ".....#############..............",
    "....###############.............",
    "...#################............",
    "...######.....######............",
    "...#####.......#####............",
    "...#####...##..#####............",
    "..######...##..######...........",
    "...#####.......######...........",
    "...#####.......#######..........",
    "...######.....#########.........",
    "...#####################........",
    "....###############.#####.......",
    ".....#############..######......",
    "......###########...#######.....",
    ".......#########....########....",
    "...........#........#########...",
    "....................##########..",
    "....................##########..",
    "................................",
    "................................",
];

struct Expected {
    area: i32,
    plus: bool,
    segments: &'static [(bool, [f64; 6])],
}

const EXPECTED: &[Expected] = &[
    Expected { area: 318, plus: true, segments: &[
        (true, [0.0, 0.0, 20.0, 16.651371946581033, 17.579103656495654, 18.925685973290516]),
        (false, [14.201315630911402, 22.09895305944645, 8.553346528259166, 22.00789198280463, 5.272727272727271, 18.727272727272723]),
        (false, [-0.25902010925170416, 13.195525345293726, 3.6302318711004524, 3.8000000000000043, 11.451830929222925, 3.8000000000000043]),
        (false, [15.612522615189544, 3.8000000000000043, 20.0, 7.102437689950769, 20.0, 10.234174639198782]),
        (false, [20.0, 11.27122526137768, 22.25, 14.49876446248814, 25.0, 17.406483974999805]),
        (false, [27.750000000000004, 20.31420348751147, 30.000000000000004, 22.98726621189129, 30.0, 23.346623362510506]),
        (false, [30.0, 23.705980513129727, 27.75, 24.0, 25.0, 24.0]),
        (true, [0.0, 0.0, 20.0, 24.0, 20.0, 20.32568597329052]),
    ] },
    Expected { area: 45, plus: false, segments: &[
        (false, [14.5, 9.836390632845497, 14.165144995218647, 9.5, 11.513695043032165, 9.5]),
        (false, [9.427903293133394, 9.5, 8.422370520206282, 10.045322749704766, 8.179121512501428, 11.308413266798183]),
        (false, [7.554457584738943, 14.552032186240863, 8.820649449404533, 16.1532636797535, 11.74431438119543, 15.81697098313386]),
        (false, [14.06908262805965, 15.549565996244755, 14.5, 15.03087822972279, 14.5, 12.5]),
    ] },
    Expected { area: 4, plus: true, segments: &[
        (false, [11.0, 11.45, 11.45, 11.0, 12.0, 11.0]),
        (false, [12.55, 11.0, 13.0, 11.45, 13.0, 12.0]),
        (false, [13.0, 12.55, 12.55, 13.0, 12.0, 13.0]),
        (false, [11.45, 13.0, 11.0, 12.55, 11.0, 12.0]),
    ] },
    Expected { area: 9, plus: true, segments: &[
        (false, [24.0, 2.675, 24.675, 2.0, 25.5, 2.0]),
        (false, [26.325, 2.0, 27.0, 2.675, 27.0, 3.5]),
        (false, [27.0, 4.325, 26.325, 5.0, 25.5, 5.0]),
        (false, [24.675, 5.0, 24.0, 4.325, 24.0, 3.5]),
    ] },
];

fn art_bitmap() -> Bitmap {
    bitmap_of(&ART)
}

fn bitmap_of(art: &[&str]) -> Bitmap {
    let mut bitmap = Bitmap::new(art[0].len() as i32, art.len() as i32);
    for (y, row) in art.iter().enumerate() {
        for (x, cell) in row.bytes().enumerate() {
            bitmap.set(x as i32, y as i32, cell == b'#');
        }
    }
    bitmap
}

fn kicad_params() -> Params {
    Params { turdsize: 0, opttolerance: 0.2, ..Params::default() }
}

fn assert_trace_equals(bitmap: &Bitmap, reference: &[Expected]) {
    let paths = trace(&kicad_params(), bitmap);
    assert_eq!(paths.len(), reference.len());
    for path in &paths {
        let expected = reference.iter().find(|expected| expected.area == path.area).expect("a reference path of this area");
        assert_eq!(path.sign == Sign::Plus, expected.plus);
        assert_eq!(path.curve.len(), expected.segments.len());
        for (index, (segment, (corner, values))) in path.curve.iter().zip(expected.segments).enumerate() {
            let points = match *segment {
                Segment::Corner { vertex, end } => vec![vertex, end],
                Segment::Curveto { control1, control2, end } => vec![control1, control2, end],
            };
            assert_eq!(points.len() == 2, *corner, "segment {index}");
            let got = points.iter().flat_map(|point| [point.x, point.y]);
            for (got, value) in got.zip(&values[6 - 2 * points.len()..]) {
                assert!((got - value).abs() < 1e-9, "segment {index}: {got} against {value}");
            }
        }
    }
}

#[test]
fn the_trace_equals_the_potracer_reference_on_a_ring_with_an_island() {
    let paths = trace(&kicad_params(), &art_bitmap());
    assert_eq!(paths.iter().map(|path| path.area).collect::<Vec<_>>(), vec![318, 45, 9, 4]);
    assert_trace_equals(&art_bitmap(), EXPECTED);
}

#[test]
fn the_ring_becomes_one_fractured_polygon_in_every_format() {
    let bitmap = art_bitmap();
    let footprint = convert_bitmap(&bitmap, OutputFormat::Footprint, 300, 300, "F.Cu");
    assert!(footprint.errors.is_empty());
    assert!(footprint.data.starts_with("(footprint \"LOGO\" (version 20221018) (generator \"bitmap2component\") (generator_version \"10.0\")\n  (layer \"F.Cu\")\n"));
    assert_eq!(footprint.data.matches("(fp_poly").count(), 3);
    assert!(footprint.data.contains("(layer \"F.Cu\") (uuid "));
    let symbol = convert_bitmap(&bitmap, OutputFormat::Symbol, 300, 300, "F.Cu");
    assert!(symbol.data.starts_with("(kicad_symbol_lib (version 20220914)"));
    assert_eq!(symbol.data.matches("(polyline").count(), 3);
    assert!(symbol.data.ends_with("    )\n  )\n)\n"));
    let paste = convert_bitmap(&bitmap, OutputFormat::SymbolPaste, 300, 300, "F.Cu");
    assert!(paste.data.starts_with("  (symbol \"LOGO\""));
    assert!(paste.data.ends_with("    )\n  )\n"));
    let sheet = convert_bitmap(&bitmap, OutputFormat::DrawingSheet, 300, 300, "F.Cu");
    assert!(sheet.data.starts_with("(kicad_wks (version 20220228)"));
    assert!(sheet.data.ends_with("  )\n)\n"));
    let ps = convert_bitmap(&bitmap, OutputFormat::PostScript, 300, 300, "F.Cu");
    assert_eq!(ps.data.matches("closepath fill").count(), 3);
}

#[test]
fn the_output_size_follows_the_unit_and_the_dpi() {
    let mut size = ImageSize::new();
    size.set_original_dpi(300);
    size.set_original_size_pixels(600);
    size.set_output_size_from_initial_image_size();
    assert_eq!(format_output_size(size.output_size(), size.unit()), "50.8");
    assert_eq!(size.output_dpi(), 300);
    size.set_unit(SizeUnit::Inch);
    assert_eq!(format_output_size(size.output_size(), size.unit()), "2.00");
    size.set_output_size(4.0, SizeUnit::Inch);
    assert_eq!(size.output_dpi(), 150);
    size.set_unit(SizeUnit::Unscaled);
    assert_eq!(format_output_size(size.output_size(), size.unit()), "150");
    size.set_unit(SizeUnit::Mm);
    assert_eq!(format_output_size(size.output_size(), size.unit()), "101.6");
}

fn jpeg_with_density(unit: u8, x: u16, y: u16) -> Vec<u8> {
    let mut data = vec![0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10];
    data.extend_from_slice(b"JFIF\0");
    data.extend_from_slice(&[1, 1, unit]);
    data.extend_from_slice(&x.to_be_bytes());
    data.extend_from_slice(&y.to_be_bytes());
    data.extend_from_slice(&[0, 0, 0xff, 0xd9]);
    data
}

fn bmp_with_pixels_per_metre(x: i32, y: i32, header: i32) -> Vec<u8> {
    let mut data = vec![0u8; 54];
    data[..2].copy_from_slice(b"BM");
    data[14..18].copy_from_slice(&header.to_le_bytes());
    data[38..42].copy_from_slice(&x.to_le_bytes());
    data[42..46].copy_from_slice(&y.to_le_bytes());
    data
}

#[test]
fn the_density_of_a_jpeg_or_bmp_file_follows_wximage_and_the_panel_of_kicad() {
    assert_eq!(stated_density(&jpeg_with_density(1, 96, 96)), (96, 96));
    assert_eq!(stated_density(&jpeg_with_density(2, 118, 118)), (300, 300));
    assert_eq!(stated_density(&jpeg_with_density(0, 72, 72)), (72, 72));
    assert_eq!(stated_density(&jpeg_with_density(0, 1, 1)), (300, 300), "a shape ratio is no density");
    assert_eq!(stated_density(&bmp_with_pixels_per_metre(11811, 11811, 40)), (300, 300));
    assert_eq!(stated_density(&bmp_with_pixels_per_metre(3780, 3780, 40)), (94, 94), "37 per centimetre, as wxBMPHandler divides");
    assert_eq!(stated_density(&bmp_with_pixels_per_metre(0, 0, 40)), (300, 300));
    assert_eq!(stated_density(&bmp_with_pixels_per_metre(11811, 11811, 12)), (300, 300), "the old core header has none");
    assert_eq!(stated_density(b"GIF89a"), (300, 300));
}
