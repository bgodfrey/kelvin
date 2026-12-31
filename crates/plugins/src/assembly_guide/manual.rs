use kelvin_engine::font::{Font, HAlign, Metrics, TextAttributes, VAlign, get_font, strings::escape_html};
use kelvin_engine::geom::{V2, V2D};
use kelvin_engine::pcb::units::{IU_PER_MILS, mm_to_iu};
use kelvin_engine::plot::{
    PageSettings, Plotter,
    pdf::PdfPlotter,
    plotter::{BitmapType, PlotImage},
};
use kelvin_engine::sch::items::base64_encode;
use kelvin_engine::settings::color4d::Color4d;

use super::{Section, Table};

fn wire(row: &[String]) -> (String, String, [u8; 3]) {
    let pin = |s: &str| s.rsplit_once('.').map_or_else(|| s.to_owned(), |(name, n)| format!("{}  pin {n}", name.replace(':', " ")));
    let rgb = match row[4].as_str() {
        "Black" => [29, 35, 40],
        "Red" => [210, 52, 47],
        "Green" => [22, 148, 84],
        "Yellow" => [242, 195, 24],
        "Orange" => [230, 113, 31],
        "Blue" => [40, 110, 209],
        "Violet" => [127, 71, 191],
        "White" => [255; 3],
        _ => [88, 113, 122],
    };
    (pin(&row[1]), pin(&row[2]), rgb)
}

pub(super) fn html(name: &str, sections: &[Section]) -> String {
    let mut out = format!(
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{}</title><style>{}</style><body>"#,
        escape_html(name),
        include_str!("manual.css")
    );
    for (i, s) in sections.iter().enumerate() {
        let tag = if i == 0 { "h1" } else { "h2" };
        out.push_str(&format!("<section><small>{}</small><{tag}>{}</{tag}>", escape_html(&s.label), escape_html(&s.title)));
        if let Some(pic) = &s.image {
            out.push_str(&format!(
                r#"<figure><div class="view"><img alt="{}" src="data:image/png;base64,{}">"#,
                escape_html(&s.title),
                base64_encode(&pic.png)
            ));
            if let Some(pins) = s.tables.iter().find(|t| t.header.len() == 8) {
                out.push_str(r#"<svg viewBox="0 0 1280 720" aria-hidden="true">"#);
                for (n, [[x, y, _], [u, v, _]]) in &pic.paths {
                    let (_, _, [r, g, b]) = wire(&pins.rows[*n]);
                    for (stroke, w) in [("white".to_string(), 15), ("black".to_string(), 11), (format!("rgb({r},{g},{b})"), 8)] {
                        out.push_str(&format!(r#"<line x1="{x}" y1="{y}" x2="{u}" y2="{v}" stroke="{stroke}" stroke-width="{w}"/>"#));
                    }
                }
                for (n, path) in &pic.paths {
                    for [x, y, _] in path {
                        out.push_str(&format!(r#"<circle cx="{x}" cy="{y}" r="13" fill="white" stroke="black" stroke-width="2"/><text x="{x}" y="{y}" dy=".35em" text-anchor="middle" font-size="20" font-weight="700">{}</text>"#,n+1));
                    }
                }
                out.push_str("</svg>");
            }
            out.push_str("</div>");
            if !pic.labels.is_empty() {
                out.push_str("<figcaption>");
                for (x, name) in &pic.labels {
                    out.push_str(&format!(r#"<span style="left:{}%">{}</span>"#, x * 100., escape_html(name)));
                }
                out.push_str("</figcaption>");
            }
            out.push_str("</figure>");
        }
        for line in &s.lines {
            out.push_str(&format!("<p>{}</p>", escape_html(line)));
        }
        if !s.detail.is_empty() {
            out.push_str(&format!("<aside>{}</aside>", escape_html(&s.detail)));
        }
        for (title, lines) in &s.groups {
            out.push_str(&format!("<h3>{}</h3>", escape_html(title)));
            for line in lines {
                out.push_str(&format!("<p>{}</p>", escape_html(line)));
            }
        }
        for table in &s.tables {
            if table.header.len() == 8 {
                for (n, row) in table.rows.iter().enumerate() {
                    let (a, b, [r, g, blue]) = wire(row);
                    let k = n + 1;
                    out.push_str(&format!(r#"<div class="pair"><b>{}</b><strong>{k}</strong><i style="background:rgb({r},{g},{blue})"></i><strong>{k}</strong><b>{}</b></div>"#,escape_html(&a),escape_html(&b)));
                }
            }
            out.push_str("<table><thead><tr>");
            for h in &table.header {
                out.push_str(&format!("<th>{}</th>", escape_html(h)));
            }
            out.push_str("</tr></thead><tbody>");
            for row in &table.rows {
                out.push_str("<tr>");
                for (cell, h) in row.iter().zip(&table.header) {
                    let mut value = escape_html(cell);
                    if value.contains('_') {
                        value = format!("<span>{}</span>", value.replace('_', "_<wbr>"));
                    }
                    out.push_str(&format!(r#"<td data-label="{}">{value}</td>"#, escape_html(h)));
                }
                out.push_str("</tr>");
            }
            out.push_str("</tbody></table>");
        }
        out.push_str("</section>");
    }
    out.push_str("</body></html>");
    out
}

pub(super) fn pixels(png: &[u8]) -> Result<PlotImage, String> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().map_err(|e| e.to_string())?;
    let mut rgba = vec![0; reader.output_buffer_size().ok_or("Image too large")?];
    let info = reader.next_frame(&mut rgba).map_err(|e| e.to_string())?;
    match info.color_type {
        png::ColorType::Rgb => rgba = rgba.chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::Rgba => (),
        _ => return Err("Render an RGB image for the guide.".into()),
    }
    Ok(PlotImage {
        kind: BitmapType::Png,
        width: info.width as i32,
        height: info.height as i32,
        rgba,
        has_alpha: true,
        mask: None,
        palette: false,
        resolution: None,
        opacity: 1.,
    })
}

fn point(x: f64, y: f64) -> V2 {
    V2::new(mm_to_iu(x), mm_to_iu(y))
}

struct Print<'a> {
    plot: PdfPlotter,
    font: Font,
    bold: Font,
    name: &'a str,
    page: usize,
    y: f64,
}

const INK: Color4d = Color4d::new(0.09, 0.15, 0.18, 1.);
const ACCENT: Color4d = Color4d::new(0.06, 0.34, 0.32, 1.);

impl Print<'_> {
    fn text(&mut self, x: f64, y: f64, size: f64, value: &str, bold: bool, color: Color4d) {
        let font = if bold { &self.bold } else { &self.font };
        let attrs = TextAttributes {
            size: point(size, size),
            halign: HAlign::Left,
            valign: VAlign::Center,
            stroke_width: mm_to_iu(size * 0.12),
            ..Default::default()
        };
        self.plot.plot_text(point(x, y), &color, value, &attrs, Some(font.clone()), &Metrics::DEFAULT, None);
    }

    fn wrap(&self, value: &str, width: f64, size: f64, bold: bool) -> Vec<String> {
        let font = if bold { &self.bold } else { &self.font };
        let fits = |s: &str| font.string_boundary_limits(s, point(size, size), 0, false, false, &Metrics::DEFAULT).x <= mm_to_iu(width);
        let mut lines = Vec::new();
        for line in value.lines() {
            let mut current = String::new();
            for word in line.split_whitespace() {
                if !current.is_empty() {
                    if fits(&format!("{current} {word}")) {
                        current.push(' ');
                    } else {
                        lines.push(std::mem::take(&mut current));
                    }
                }
                if word.len() < 100 && fits(word) {
                    current.push_str(word);
                } else {
                    for piece in word.split_inclusive(['_', '-', '/']) {
                        if !current.is_empty() && !fits(&format!("{current}{piece}")) {
                            lines.push(std::mem::take(&mut current));
                        }
                        for ch in piece.chars() {
                            if !fits(&format!("{current}{ch}")) {
                                lines.push(std::mem::take(&mut current));
                            }
                            current.push(ch);
                        }
                    }
                }
            }
            lines.push(current);
        }
        lines
    }

    fn page(&mut self, label: &str) {
        self.page += 1;
        if self.page == 1 {
            self.plot.start_plot_named("1", label);
        } else {
            self.plot.close_page();
            self.plot.start_page(&self.page.to_string(), label, "", "");
        }
        let name = self.wrap(self.name, 142., 2.4, false);
        self.text(16., 266., 2.4, name.first().map_or("", String::as_str), false, INK);
        self.text(181., 266., 2.4, &format!("{:02}", self.page), false, INK);
        self.y = 17.;
        self.heading(label);
    }

    fn heading(&mut self, label: &str) {
        for line in self.wrap(label, 177., 2.65, true) {
            self.text(16., self.y, 2.65, &line, true, ACCENT);
            self.y += 6.;
        }
        self.y += 3.;
    }

    fn paragraph(&mut self, label: &str, text: &str, title: bool) {
        let size = if title { 5. } else { 2.85 };
        for line in self.wrap(text, 177., size, title) {
            if self.y > 252. {
                self.page(label);
            }
            self.text(16., self.y, size, &line, title, INK);
            self.y += size * 2.;
        }
        self.y += 2.;
    }

    fn widths(table: &Table) -> &'static [f64] {
        match table.header.len() {
            4 => &[82., 66., 15., 15.],
            5 => &[41., 63., 44., 15., 15.],
            8 => &[23., 28., 28., 25., 22., 24., 14., 14.],
            _ => unreachable!("parts or wiring"),
        }
    }

    fn rows(&self, table: &Table) -> Vec<Vec<Vec<String>>> {
        table.rows.iter().map(|row| row.iter().zip(Self::widths(table)).map(|(c, w)| self.wrap(c, w - 3., 2.35, false)).collect()).collect()
    }

    fn extent(&self, s: &Section) -> f64 {
        let mut height = 11. + self.wrap(&s.title, 177., 5., true).len() as f64 * 10.;
        if let Some(pic) = &s.image {
            height += 58. + if pic.labels.is_empty() { 0. } else { 6. };
        }
        for line in &s.lines {
            height += self.wrap(line, 177., 2.85, false).len() as f64 * 5.7 + 2.;
        }
        if !s.detail.is_empty() {
            height += self.wrap(&s.detail, 177., 2.35, false).len() as f64 * 5. + 2.;
        }
        for table in &s.tables {
            height += 10.;
            for cells in self.rows(table) {
                height += cells.iter().map(Vec::len).max().unwrap_or(1) as f64 * 4.65 + 1.5;
                if table.header.len() == 8 {
                    height += 8.;
                }
            }
        }
        height
    }

    fn table(&mut self, label: &str, table: &Table) {
        let widths = Self::widths(table);
        if table.header.len() == 8 {
            for (n, row) in table.rows.iter().enumerate() {
                let (a, b, rgb) = wire(row);
                let k = (n + 1).to_string();
                let left = self.wrap(&a, 53., 2.5, true);
                let right = self.wrap(&b, 53., 2.5, true);
                let h = left.len().max(right.len()) as f64 * 5. + 3.;
                if self.y + h > 254. {
                    self.page(label);
                }
                for (x, lines) in [(16., left), (141., right)] {
                    for (i, line) in lines.iter().enumerate() {
                        self.text(x, self.y + i as f64 * 5., 2.5, line, true, INK);
                    }
                }
                self.text(71., self.y, 2.5, &k, true, INK);
                self.text(133., self.y, 2.5, &k, true, INK);
                let [r, g, b] = rgb.map(|c| f64::from(c) / 255.);
                for (width, col) in [(1.9, INK), (1.4, Color4d::new(r, g, b, 1.))] {
                    self.plot.set_color(&col);
                    self.plot.thick_segment(point(79., self.y), point(129., self.y), mm_to_iu(width), None);
                }
                self.y += h;
            }
            self.y += 2.;
        }
        let header = |this: &mut Self| {
            let mut x = 16.;
            for (h, w) in table.header.iter().zip(widths) {
                this.text(x, this.y, 2.25, h, true, ACCENT);
                x += w;
            }
            this.y += 7.;
        };
        if self.y > 238. {
            self.page(label);
        }
        header(self);
        for cells in self.rows(table) {
            let n = cells.iter().map(Vec::len).max().unwrap_or(1);
            if self.y + n as f64 * 4.65 > 254. && self.y > 36. {
                self.page(label);
                header(self);
            }
            for i in 0..n {
                if self.y > 253. {
                    self.page(label);
                    header(self);
                }
                let mut x = 16.;
                for (cell, w) in cells.iter().zip(widths) {
                    if let Some(line) = cell.get(i) {
                        self.text(x, self.y, 2.35, line, false, INK);
                    }
                    x += w;
                }
                self.y += 4.65;
            }
            self.y += 1.5;
        }
        self.y += 3.;
    }
}

pub(super) fn pdf(name: &str, sections: &[Section], dir: &std::path::Path, letter: bool) -> Result<Vec<u8>, String> {
    let files = [dir.join("Inter-Regular.ttf"), dir.join("Inter-SemiBold.ttf")];
    std::fs::write(&files[0], include_bytes!("../../../app/assets/fonts/Inter-Regular.ttf")).map_err(|e| e.to_string())?;
    std::fs::write(&files[1], include_bytes!("../../../app/assets/fonts/Inter-SemiBold.ttf")).map_err(|e| e.to_string())?;
    let mut plot = PdfPlotter::new();
    let (w, h) = if letter { (215.9, 279.4) } else { (210., 297.) };
    plot.set_page_settings(PageSettings {
        size_mils: V2D::new(w / 0.0254, h / 0.0254),
        type_name: if letter { "Letter" } else { "A4" }.into(),
        portrait: true,
    });
    plot.set_viewport(V2::ZERO, IU_PER_MILS / 10., 1., false);
    plot.set_creator("Kelvin");
    plot.set_color_mode(true);
    let mut p = Print { plot, name, font: get_font("Inter", false, false, &files), bold: get_font("Inter", true, false, &files), page: 0, y: 0. };
    let mut paired = None;
    for (i, s) in sections.iter().enumerate() {
        let mut width = if s.tables.iter().any(|t| t.header.len() == 8) { 133. } else { 178. };
        if let Some(w) = paired.take() {
            width = w;
            p.y += 6.;
            p.heading(&s.label);
        } else {
            p.page(&s.label);
            if s.label.starts_with("Step ")
                && let Some(next) = sections.get(i + 1)
                && next.label.starts_with("Step ")
                && s.image.is_some()
                && next.image.is_some()
                && s.tables.iter().chain(&next.tables).all(|t| t.header.len() <= 5)
            {
                let space = 254. - 17. - 6. - p.extent(s) - p.extent(next);
                let fit = 96. + space * 8. / 9.;
                if fit >= 72. {
                    width = fit.min(140.);
                    paired = Some(width);
                }
            }
        }
        p.paragraph(&s.label, &s.title, true);
        if let Some(pic) = &s.image {
            let image = pixels(&pic.png)?;
            let height = width * f64::from(image.height) / f64::from(image.width);
            p.plot.plot_image(&image, point(105., p.y + height / 2.), width * 1e6 / f64::from(image.width));
            if let Some(pins) = s.tables.iter().find(|t| t.header.len() == 8) {
                let top = p.y;
                let project = |[x, y, _]: [f64; 3]| (105. + (x - 640.) * width / 1280., top + y * width / 1280.);
                for (n, [a, b]) in &pic.paths {
                    let (_, _, rgb) = wire(&pins.rows[*n]);
                    let [r, g, bv] = rgb.map(|c| f64::from(c) / 255.);
                    let (x, y) = project(*a);
                    let (u, v) = project(*b);
                    for (w, col) in [(1.55, Color4d::new(1., 1., 1., 1.)), (1.15, INK), (0.85, Color4d::new(r, g, bv, 1.))] {
                        p.plot.set_color(&col);
                        p.plot.thick_segment(point(x, y), point(u, v), mm_to_iu(w), None);
                    }
                }
                for (n, path) in &pic.paths {
                    for pin in path {
                        let (x, y) = project(*pin);
                        p.plot.set_color(&INK);
                        p.plot.rect(point(x - 1.45, y - 1.45), point(x + 1.45, y + 1.45), kelvin_engine::plot::FillT::FilledShape, 0, 0);
                        p.text(x - 0.7, y, 1.9, &(n + 1).to_string(), true, Color4d::new(1., 1., 1., 1.));
                    }
                }
            }
            p.y += height + 4.;
            if !pic.labels.is_empty() {
                let mut end = 16.;
                for (at, name) in &pic.labels {
                    let w = f64::from(p.bold.string_boundary_limits(name, point(2.5, 2.5), 0, false, false, &Metrics::DEFAULT).x) / 1e6;
                    let mut x = (105. + (at - 0.5) * width - w / 2.).max(end);
                    if x + w > 194. {
                        p.y += 5.;
                        x = 16.;
                    }
                    for line in p.wrap(name, 177., 2.5, true) {
                        p.text(x, p.y, 2.5, &line, true, ACCENT);
                        if w > 177. {
                            p.y += 5.;
                        }
                    }
                    end = x + w + 5.;
                }
                p.y += 6.;
            }
        }
        for line in &s.lines {
            p.paragraph(&s.label, line, false);
        }
        if !s.detail.is_empty() {
            for line in p.wrap(&s.detail, 177., 2.35, false) {
                if p.y > 252. {
                    p.page(&s.label);
                }
                p.text(16., p.y, 2.35, &line, false, ACCENT);
                p.y += 5.;
            }
            p.y += 2.;
        }
        for (title, lines) in &s.groups {
            p.y += 5.;
            if p.y > 237. {
                p.page(&s.label);
            }
            p.text(16., p.y, 3.2, title, true, ACCENT);
            p.y += 8.;
            for line in lines {
                p.paragraph(&s.label, line, false);
            }
        }
        for table in &s.tables {
            p.table(&s.label, table);
        }
    }
    if !p.plot.end_plot() {
        return Err("Could not finish the guide PDF.".into());
    }
    Ok(p.plot.output)
}
