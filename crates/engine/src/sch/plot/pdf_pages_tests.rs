use crate::jobs::other::{ExportSchPlot, SchPlotFormat};

use super::job::{PdfPageOrder, open_session, screen_page};
use super::plot_screen_bitmaps;

const SCHEMATIC: &str = r#"(kicad_sch
	(version 20250114)
	(generator "eeschema")
	(uuid "11111111-1111-4111-8111-111111111111")
	(paper "A4")
	(lib_symbols)
	(image
		(at 50.8 50.8)
		(uuid "22222222-2222-4222-8222-222222222222")
		(data "SUkqACBub3QgYW4gaW1hZ2U=")
	)
	(text "after the picture"
		(at 76.2 76.2 0)
		(uuid "33333333-3333-4333-8333-333333333333")
	)
	(sheet_instances
		(path "/"
			(page "1")
		)
	)
)
"#;

fn without_date(pdf: Vec<u8>) -> Vec<u8> {
    let mut pdf = pdf;
    if let Some(at) = pdf.windows(2).position(|pair| pair == b"D:") {
        pdf[at..at + 21].fill(b'0');
    }
    pdf
}

#[test]
fn a_page_refused_at_its_bitmaps_is_plotted_again_with_the_bytes_of_the_serial_path() {
    let directory = crate::test_ref::scratch("pdf-redo");
    let file = directory.join("redo.kicad_sch");
    std::fs::write(&file, SCHEMATIC).unwrap();
    let mut job = ExportSchPlot::new(SchPlotFormat::Pdf);
    job.plot.filename = file.to_string_lossy().into_owned();
    job.plot.min_pen_width = 20_000;
    let session = open_session(&job).unwrap_or_else(|error| panic!("{error:?}"));
    let sheet = session.plot_sheets()[0];
    let ctx = session.context(sheet);
    let order: PdfPageOrder = session.pdf_page_order(sheet);
    assert_eq!(order.1.bitmaps.len(), 1);

    let page = session.detached_pdf_page(sheet, &order).expect("the page needs nothing of the document");
    let mut plotter = session.new_pdf_page_plotter();
    session.setup_plot_page_pdf(&mut plotter, &screen_page(ctx.screen()));
    plotter.start_plot_named("1", "");
    assert!(!plotter.place_detached_page(page, |plotter| plot_screen_bitmaps(plotter, &ctx, &order.1)));

    let output = directory.join("redo.pdf");
    assert!(without_date(session.plot_pdf_pages(&output, true)) == without_date(session.plot_pdf_pages(&output, false)));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_jpeg_picture_is_an_image_of_the_pdf() {
    let directory = crate::test_ref::scratch("pdf-jpeg");
    let file = directory.join("jpeg.kicad_sch");
    let jpeg = crate::sch::items::base64_encode(include_bytes!("../../../tests/data/wximage/j420.jpg"));
    std::fs::write(&file, SCHEMATIC.replace("SUkqACBub3QgYW4gaW1hZ2U=", &jpeg)).unwrap();
    let mut job = ExportSchPlot::new(SchPlotFormat::Pdf);
    job.plot.filename = file.to_string_lossy().into_owned();
    let session = open_session(&job).unwrap_or_else(|error| panic!("{error:?}"));
    let pdf = session.plot_pdf(&directory.join("jpeg.pdf"));
    assert!(pdf.windows(15).any(|window| window == b"/Subtype /Image"));
    let _ = std::fs::remove_dir_all(&directory);
}

fn image_objects(name: &str, pictures: [&[u8]; 2]) -> usize {
    let directory = crate::test_ref::scratch(&format!("pdf-{name}"));
    let file = directory.join("two.kicad_sch");
    let [first, second] = pictures.map(crate::sch::items::base64_encode);
    let two = format!("\"{first}\")\n\t)\n\t(image\n\t\t(at 101.6 50.8)\n\t\t(uuid \"44444444-4444-4444-8444-444444444444\")\n\t\t(data \"{second}\")");
    std::fs::write(&file, SCHEMATIC.replace("\"SUkqACBub3QgYW4gaW1hZ2U=\")", &two)).unwrap();
    let mut job = ExportSchPlot::new(SchPlotFormat::Pdf);
    job.plot.filename = file.to_string_lossy().into_owned();
    let session = open_session(&job).unwrap_or_else(|error| panic!("{error:?}"));
    let pdf = session.plot_pdf(&directory.join("two.pdf"));
    let _ = std::fs::remove_dir_all(&directory);
    pdf.windows(15).filter(|window| window == b"/Subtype /Image").count()
}

#[test]
fn a_bmp_or_gif_picture_is_plotted_and_a_gif_with_a_transparent_index_has_a_soft_mask() {
    let bmp: &[u8] = include_bytes!("../../../tests/data/wximage/rgb24.bmp");
    let opaque: &[u8] = include_bytes!("../../../tests/data/wximage/gpinkopaque.gif");
    let masked: &[u8] = include_bytes!("../../../tests/data/wximage/gpink.gif");
    assert_eq!(image_objects("bmp-twice", [bmp, bmp]), 1);
    assert_eq!(image_objects("gif-twice", [opaque, opaque]), 1);
    assert_eq!(image_objects("masked-gif-twice", [masked, masked]), 2);
    assert_eq!(image_objects("gif-and-masked-gif", [opaque, masked]), 3);
}
