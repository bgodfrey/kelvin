use std::panic::{AssertUnwindSafe, catch_unwind};

use pdf_extract::{Document, MediaBox, OutputDev, OutputError, Transform, output_doc, output_doc_page};

use super::super::PartError;

const MOST_BYTES: usize = 64 * 1024 * 1024;
const MOST_PAGES: usize = 1500;
const SAME_LINE: f64 = 0.45;
const WORD_GAP: f64 = 0.2;
const CELL_GAP: f64 = 0.85;
const SAME_SIZE: f64 = 0.12;
const SUBSCRIPT: f64 = 0.82;
const MISSING_WIDTH: f64 = 0.5;

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub left: f64,
    pub right: f64,
    pub size: f64,
    pub base: f64,
    pub text: String,
}

impl Cell {
    pub fn centre(&self) -> f64 {
        (self.left + self.right) / 2.0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub y: f64,
    pub size: f64,
    pub cells: Vec<Cell>,
}

impl Line {
    pub fn text(&self) -> String {
        self.cells.iter().map(|cell| cell.text.as_str()).collect::<Vec<_>>().join("  ")
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Page {
    pub number: usize,
    pub lines: Vec<Line>,
}

impl Page {
    pub fn text(&self) -> String {
        self.lines.iter().map(Line::text).collect::<Vec<_>>().join("\n")
    }
}

pub fn outline(pages: &[Page]) -> Vec<(usize, String)> {
    let mut kept: Vec<(usize, String)> = Vec::new();
    for (index, page) in pages.iter().enumerate() {
        let mut sizes: Vec<f64> = page.lines.iter().map(|line| line.size).filter(|size| size.is_finite() && *size > 0.0).collect();
        if sizes.is_empty() {
            continue;
        }
        sizes.sort_by(|a, b| a.total_cmp(b));
        let middle = sizes.len() / 2;
        let median = if sizes.len() % 2 == 1 { sizes[middle] } else { (sizes[middle - 1] + sizes[middle]) / 2.0 };
        let threshold = 1.25 * median;
        for line in &page.lines {
            if kept.len() >= 40 {
                return kept;
            }
            if line.size < threshold || line.cells.len() != 1 {
                continue;
            }
            let title: String = line.cells[0].text.trim().chars().take(80).collect();
            if title.chars().all(|c| c.is_ascii_digit()) || kept.iter().any(|(_, held)| held == &title) {
                continue;
            }
            kept.push((if page.number == 0 { index + 1 } else { page.number }, title));
        }
    }
    kept
}

#[derive(Debug, Clone)]
struct Run {
    left: f64,
    right: f64,
    y: f64,
    size: f64,
    last_x: f64,
    lag: f64,
    spaced: bool,
    text: String,
}

#[derive(Default)]
struct Collected {
    pages: Vec<Page>,
    runs: Vec<Run>,
    open: bool,
    top: f64,
    left: f64,
    number: usize,
}

impl Collected {
    fn put(&mut self, x: f64, y: f64, width: f64, size: f64, text: &str) {
        let blank = text.trim().is_empty();
        let advance = if width > 0.0 { width } else { MISSING_WIDTH * size };
        let continues = |run: &Run| (y - run.y).abs() < 0.2 * size && (size - run.size).abs() < SAME_SIZE * size && x >= run.last_x - 0.05 * size && x + run.lag - run.right < CELL_GAP * size;
        match self.runs.last_mut().filter(|run| self.open && continues(run)) {
            Some(run) => {
                if blank {
                    run.spaced = true;
                } else {
                    if run.spaced || x + run.lag - run.right > WORD_GAP * size {
                        run.text.push(' ');
                    }
                    run.spaced = false;
                    run.text.push_str(text);
                    run.right = run.right.max(x + run.lag + advance);
                    if width <= 0.0 {
                        run.lag += advance;
                    }
                }
                run.last_x = x;
            }
            None if blank => self.open = false,
            None => {
                self.open = true;
                let lag = if width > 0.0 { 0.0 } else { advance };
                self.runs.push(Run { left: x, right: x + advance, y, size, last_x: x, lag, spaced: false, text: text.to_string() });
            }
        }
    }
}

impl OutputDev for Collected {
    fn begin_page(&mut self, page: u32, media: &MediaBox, _: Option<(f64, f64, f64, f64)>) -> Result<(), OutputError> {
        self.number = page as usize;
        self.top = media.ury;
        self.left = media.llx;
        self.runs.clear();
        self.open = false;
        Ok(())
    }

    fn end_page(&mut self) -> Result<(), OutputError> {
        let runs = std::mem::take(&mut self.runs);
        self.pages.push(Page { number: self.number, lines: lines(runs) });
        Ok(())
    }

    fn output_character(&mut self, transform: &Transform, width: f64, _: f64, font_size: f64, text: &str) -> Result<(), OutputError> {
        let scale = (transform.m11 * transform.m22 - transform.m12 * transform.m21).abs().sqrt();
        let size = font_size.abs() * scale;
        let upright = transform.m11 > 0.0 && transform.m12.abs() < 1e-3 * transform.m11;
        if size > 0.5 && upright {
            self.put(transform.m31 - self.left, self.top - transform.m32, width * font_size.abs() * transform.m11, size, text);
        }
        Ok(())
    }

    fn begin_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }

    fn end_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }

    fn end_line(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
}

fn lines(mut runs: Vec<Run>) -> Vec<Line> {
    runs.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.left.total_cmp(&b.left)));
    let mut rows: Vec<Vec<Run>> = Vec::new();
    for run in runs {
        match rows.last_mut() {
            Some(row) if (run.y - row[0].y).abs() <= SAME_LINE * row[0].size.max(run.size) => row.push(run),
            _ => rows.push(vec![run]),
        }
    }
    rows.into_iter().filter_map(line).collect()
}

fn line(mut row: Vec<Run>) -> Option<Line> {
    row.sort_by(|a, b| a.left.total_cmp(&b.left));
    let size = row.iter().map(|run| run.size).fold(0.0, f64::max);
    let y = row.iter().find(|run| run.size == size).map_or(0.0, |run| run.y);
    let mut cells: Vec<Cell> = Vec::new();
    for run in row {
        let text = run.text.trim().to_string();
        if text.is_empty() {
            continue;
        }
        let joins = |cell: &Cell| {
            let gap = run.left - cell.right;
            let alike = (cell.size - run.size).abs() <= SAME_SIZE * run.size && gap < CELL_GAP * run.size;
            let subscript = run.size < SUBSCRIPT * cell.size && run.y > cell.base + 0.05 * cell.size && gap.abs() < 0.25 * cell.size;
            let after_subscript = run.size > cell.size / SUBSCRIPT && gap.abs() < 0.25 * run.size;
            alike || subscript || after_subscript
        };
        if cells.iter().any(|cell| cell.text == text && (cell.left - run.left).abs() < 0.3 * run.size) {
            continue;
        }
        match cells.iter_mut().rev().find(|cell| joins(cell)) {
            Some(cell) => {
                if run.left - cell.right > WORD_GAP * run.size {
                    cell.text.push(' ');
                }
                cell.text.push_str(&text);
                cell.right = cell.right.max(run.right);
                if run.size > cell.size {
                    cell.size = run.size;
                    cell.base = run.y;
                }
            }
            None => cells.push(Cell { left: run.left, right: run.right, size: run.size, base: run.y, text }),
        }
    }
    cells.sort_by(|a, b| a.left.total_cmp(&b.left));
    (!cells.is_empty()).then_some(Line { y, size, cells })
}

pub fn pages(bytes: &[u8]) -> Result<Vec<Page>, PartError> {
    let unreadable = |cause: String| PartError::Datasheet(format!("the PDF cannot be read: {cause}"));
    if bytes.len() > MOST_BYTES {
        return Err(unreadable(format!("it is larger than {} MB", MOST_BYTES >> 20)));
    }
    if !bytes.starts_with(b"%PDF-") {
        return Err(unreadable("it is not a PDF file".to_string()));
    }
    let read = catch_unwind(AssertUnwindSafe(|| {
        let mut document = Document::load_mem(bytes).map_err(|error| error.to_string())?;
        if document.is_encrypted() {
            document.decrypt("").map_err(|error| format!("it is encrypted: {error}"))?;
        }
        if document.get_pages().len() > MOST_PAGES {
            return Err(format!("it has more than {MOST_PAGES} pages"));
        }
        Ok(document)
    }));
    let beyond = || unreadable("its fonts or streams are beyond the reader".to_string());
    let document = read.map_err(|_| beyond())?.map_err(unreadable)?;
    let whole = catch_unwind(AssertUnwindSafe(|| {
        let mut collected = Collected::default();
        output_doc(&document, &mut collected).map(|()| collected.pages)
    }));
    let pages = match whole {
        Ok(Ok(pages)) => pages,
        _ => {
            let pages = page_by_page(&document);
            if pages.iter().all(|page| page.lines.is_empty()) {
                return Err(beyond());
            }
            pages
        }
    };
    if pages.iter().all(|page| page.lines.is_empty()) {
        return Err(unreadable("it holds no text, only pictures; a scanned datasheet cannot be read".to_string()));
    }
    Ok(pages)
}

fn page_by_page(document: &Document) -> Vec<Page> {
    let read = |number: u32| {
        let mut collected = Collected::default();
        match catch_unwind(AssertUnwindSafe(|| output_doc_page(document, &mut collected, number))) {
            Ok(Ok(())) => collected.pages.pop(),
            _ => None,
        }
    };
    document.get_pages().into_keys().map(|number| read(number).unwrap_or(Page { number: number as usize, lines: Vec::new() })).collect()
}
