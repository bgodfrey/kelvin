// Port of KiCad 10.0.8 common/plotters/PDF_plotter.cpp (the object, stream, page, outline and resource functions of
// PDF_PLOTTER).

use crate::font::strings::{EscapeContext, escape_string};
use crate::geom::box2::Box2I;
use crate::geom::{V2, V2D};

use super::pdf::{Deferred, OutlineNode, PdfPlotter, UserBox, encode_double, encode_string};
use super::plotter::clamp_to_i32;

const SHOW_MENU_JS: &str = r#"
function ShM(aEntries) {
    var aParams = [];
    for (var i = 0; i < aEntries.length; ++i) {
        aParams.push({
            cName: aEntries[i][0],
            cReturn: aEntries[i].length > 1 ? aEntries[i][1] : ''
        })
    }

    var cChoice = app.popUpMenuEx.apply(app, aParams);
    if (cChoice == null || cChoice == '') return;

    if (cChoice.substring(0, 1) == '#') {
        this.pageNum = parseInt(cChoice.slice(1));
        return;
    }

    // Fallback: some viewers return cName instead of cReturn
    var url = cChoice;
    if (url.substring(0, 4) != 'http' && url.substring(0, 4) != 'file') {
        var idx = url.indexOf('http');
        if (idx < 0) idx = url.indexOf('file:');
        if (idx >= 0) url = url.substring(idx);
        else return;
    }

    if (url.substring(0, 8) == 'file:///') app.openDoc(url.substring(7));
    else if (url.substring(0, 7) == 'file://') app.openDoc('//' + url.substring(7));
    else app.launchURL(url);
}
"#;

fn normalize_file_uri(uri: &str) -> String {
    let Some(rest) = uri.strip_prefix("file://") else { return uri.to_string() };
    let mut tmp = rest.replace('\\', "/").replace(':', "");
    if !tmp.is_empty() && !tmp.starts_with('/') {
        tmp.insert(0, '/');
    }
    format!("file://{tmp}")
}

fn js_entry(name: &str, href: &str) -> String {
    format!("[\"{}\", \"{}\"],\n", escape_string(name, EscapeContext::JsStr), escape_string(href, EscapeContext::JsStr))
}

fn is_drive_path(text: &str) -> bool {
    let mut chars = text.chars();
    matches!((chars.next(), chars.next()), (Some(first), Some(':')) if first.is_alphabetic())
}

fn compare_utf16(a: &str, b: &str) -> bool {
    a.encode_utf16().lt(b.encode_utf16())
}

pub struct Pdf3dView {
    pub name: &'static str,
    pub camera_matrix: [f32; 12],
    pub camera_center: f32,
    pub fov: f32,
}

impl PdfPlotter {
    fn out(&mut self, text: &str) {
        self.output.extend_from_slice(text.as_bytes());
    }

    pub(super) fn alloc_pdf_object(&mut self) -> i32 {
        self.xref_table.push(0);
        self.xref_table.len() as i32 - 1
    }

    fn start_pdf_object(&mut self, handle: i32) -> i32 {
        let handle = if handle < 0 { self.alloc_pdf_object() } else { handle };
        self.xref_table[handle as usize] = self.output.len();
        let line = format!("{handle} 0 obj\n");
        self.out(&line);
        handle
    }

    fn close_pdf_object(&mut self) {
        self.out("endobj\n");
    }

    fn start_pdf_stream(&mut self, handle: i32) -> i32 {
        let handle = self.start_pdf_object(handle);
        self.stream_length_handle = self.alloc_pdf_object();
        let line = format!("<< /Length {} 0 R /Filter /FlateDecode >>\nstream\n", self.stream_length_handle);
        self.out(&line);
        self.base.out.clear();
        self.in_stream = true;
        handle
    }

    fn close_pdf_stream(&mut self) {
        let data = std::mem::take(&mut self.base.out);
        self.in_stream = false;
        let stream = self.defer_stream(data);
        self.out("\nendstream\n");
        self.close_pdf_object();
        self.start_pdf_object(self.stream_length_handle);
        self.defer_length(stream);
        self.close_pdf_object();
    }

    fn defer_stream(&mut self, data: Vec<u8>) -> usize {
        let pending = crate::threads::pooled(move || compress_stream(&data));
        self.deferred.push((self.output.len(), Deferred::Stream(pending)));
        self.deferred.len() - 1
    }

    fn defer_length(&mut self, stream: usize) {
        self.deferred.push((self.output.len(), Deferred::Length(stream)));
    }

    fn resolve_deferred(&mut self) {
        let deferred = std::mem::take(&mut self.deferred);
        if deferred.is_empty() {
            return;
        }
        let mut positions = Vec::with_capacity(deferred.len());
        let mut kinds = Vec::with_capacity(deferred.len());
        for (at, entry) in deferred {
            positions.push(at);
            kinds.push(match entry {
                Deferred::Stream(pending) => Ok(pending.wait()),
                Deferred::Length(stream) => Err(stream),
            });
        }
        let mut resolved = Vec::with_capacity(self.output.len() + kinds.iter().map(|kind| kind.as_ref().map_or(16, Vec::len)).sum::<usize>());
        let mut added = Vec::with_capacity(positions.len());
        let mut copied = 0;
        for (&at, kind) in positions.iter().zip(&kinds) {
            resolved.extend_from_slice(&self.output[copied..at]);
            copied = at;
            match kind {
                Ok(bytes) => resolved.extend_from_slice(bytes),
                Err(stream) => {
                    let length = kinds[*stream].as_ref().map_or(0, Vec::len);
                    resolved.extend_from_slice(format!("{length}\n").as_bytes());
                }
            }
            added.push(resolved.len() - at);
        }
        resolved.extend_from_slice(&self.output[copied..]);
        for offset in self.xref_table.iter_mut().filter(|offset| **offset != 0) {
            let inserted = positions.partition_point(|&at| at <= *offset);
            if inserted > 0 {
                *offset += added[inserted - 1];
            }
        }
        self.output = resolved;
    }

    pub fn start_plot_named(&mut self, page_number: &str, page_name: &str) -> bool {
        self.xref_table.clear();
        self.xref_table.push(0);
        self.hyperlinks_in_page.clear();
        self.hyperlink_menus_in_page.clear();
        self.hyperlink_handles.clear();
        self.hyperlink_menu_handles.clear();
        self.bookmarks_in_page.clear();
        self.total_outline_nodes = 0;
        self.outline_nodes = vec![OutlineNode { action_handle: 0, title: String::new(), entry_handle: 0, children: Vec::new() }];
        self.stroke_fonts.reset();
        self.outline_fonts.reset();
        self.output.extend_from_slice(b"%PDF-1.5\n%\x80\x81\x82\x83\n");
        self.page_tree_handle = self.alloc_pdf_object();
        self.font_res_dict_handle = self.alloc_pdf_object();
        self.img_res_dict_handle = self.alloc_pdf_object();
        self.js_names_handle = self.alloc_pdf_object();
        self.start_page(page_number, page_name, "", "");
        true
    }

    pub(super) fn reset_page_state(&mut self) {
        let mils = self.base.page_info.size_mils;
        let factor = 10.0 / self.base.iu_per_device_unit;
        self.base.paper_size = V2D::new(f64::from(clamp_to_i32(mils.x)) * factor, f64::from(clamp_to_i32(mils.y)) * factor).to_v2();
        self.base.current_pen_width = 0;
    }

    pub fn start_page(&mut self, page_number: &str, page_name: &str, parent_page_number: &str, parent_page_name: &str) {
        self.page_numbers.push(page_number.to_string());
        let name = |name: &str, number: &str| if name.is_empty() { format!("Page {number}") } else { format!("{name} (Page {number})") };
        self.page_name = name(page_name, page_number);
        self.parent_page_name = name(parent_page_name, parent_page_number);
        self.reset_page_state();
        if !self.export_3d_mode {
            self.page_stream_handle = self.start_pdf_stream(-1);
            let line = format!(
                "{} 0 0 {} 0 0 cm 1 J 1 j 0 0 0 rg 0 0 0 RG {} w\n",
                encode_double(0.0072 * self.plot_scale_adj_x),
                encode_double(0.0072 * self.plot_scale_adj_y),
                encode_double(self.base.user_to_device_size(f64::from(self.base.render_settings.default_pen_width)))
            );
            self.base.write(&line);
        }
    }

    fn ps_paper_size(&self) -> V2D {
        const PTS_PER_MIL: f64 = 0.072;
        let mils = self.base.page_info.size_mils;
        V2D { x: mils.x * PTS_PER_MIL, y: mils.y * PTS_PER_MIL }
    }

    fn iu_to_pdf_user_space(&self, coord: V2) -> V2D {
        const PTS_PER_MIL: f64 = 0.072;
        let paper = self.ps_paper_size();
        let scale = self.base.ius_per_decimil * 10.0;
        let pos = V2D { x: f64::from(coord.x) * PTS_PER_MIL / scale, y: f64::from(coord.y) * PTS_PER_MIL / scale };
        let mut retval = V2D { x: pos.x, y: paper.y - pos.y };
        if self.base.plot_mirror {
            if self.base.mirror_is_horizontal {
                retval.x = paper.x - pos.x;
            } else {
                retval.y = pos.y;
            }
        }
        retval
    }

    fn user_box(&self, bbox: &Box2I) -> UserBox {
        UserBox::new(self.iu_to_pdf_user_space(bbox.position()), self.iu_to_pdf_user_space(bbox.end()))
    }

    pub fn close_page(&mut self) {
        if self.page_stream_handle != -1 {
            self.close_pdf_stream();
        }
        let paper = self.ps_paper_size();
        let mut annot_handles = Vec::new();
        for (bbox, url) in std::mem::take(&mut self.hyperlinks_in_page) {
            let user_box = self.user_box(&bbox);
            let handle = self.alloc_pdf_object();
            annot_handles.push(handle);
            self.hyperlink_handles.insert(handle, (user_box, url));
        }
        for (bbox, urls) in std::mem::take(&mut self.hyperlink_menus_in_page) {
            let user_box = self.user_box(&bbox);
            let handle = self.alloc_pdf_object();
            annot_handles.push(handle);
            self.hyperlink_menu_handles.insert(handle, (user_box, urls));
        }
        let annot_3d_handle = if self.export_3d_mode {
            let handle = self.alloc_pdf_object();
            annot_handles.push(handle);
            handle
        } else {
            -1
        };
        let mut annot_array_handle = -1;
        if !annot_handles.is_empty() {
            annot_array_handle = self.start_pdf_object(-1);
            let refs: Vec<String> = annot_handles.iter().map(|handle| format!("{handle} 0 R")).collect();
            let line = format!("[{}]\n", refs.join(" "));
            self.out(&line);
            self.close_pdf_object();
        }
        let page_handle = self.start_pdf_object(-1);
        self.page_handles.push(page_handle);
        let mut s = format!(
            "<<\n/Type /Page\n/Parent {} 0 R\n/Resources <<\n    /ProcSet [/PDF /Text /ImageC /ImageB]\n    /Font {} 0 R\n    /XObject {} 0 R >>\n/MediaBox [0 0 {} {}]\n",
            self.page_tree_handle,
            self.font_res_dict_handle,
            self.img_res_dict_handle,
            encode_double(paper.x),
            encode_double(paper.y)
        );
        if let Some(handle) = self.alpha_dict_handle {
            s = s.replacen(" 0 R >>\n/MediaBox", &format!(" 0 R\n    /ExtGState {handle} 0 R >>\n/MediaBox"), 1);
        }
        if self.page_stream_handle != -1 {
            s.push_str(&format!("/Contents {} 0 R\n", self.page_stream_handle));
        }
        if !annot_handles.is_empty() {
            s.push_str(&format!("/Annots {annot_array_handle} 0 R"));
        }
        s.push_str(">>\n");
        self.out(&s);
        self.close_pdf_object();
        if self.export_3d_mode {
            self.start_pdf_object(annot_3d_handle);
            let line = format!(
                "<<\n/Type /Annot\n/Subtype /3D\n/Rect [0 0 {} {}]\n/NM (3D Annotation)\n/3DD {} 0 R\n/3DV 0\n/3DA<</A/PO/D/PC/TB true/NP true>>\n/3DI true\n/P {} 0 R\n>>\n",
                encode_double(paper.x),
                encode_double(paper.y),
                self.model_3d_handle,
                page_handle
            );
            self.out(&line);
            self.close_pdf_object();
        }
        self.page_stream_handle = -1;
        let mut action_handle = self.emit_go_to_page(page_handle);
        let mut parent_node = 0;
        if !self.parent_page_name.is_empty() {
            let mut nodes = vec![0];
            while let Some(node) = nodes.pop() {
                if self.outline_nodes[node].title == self.parent_page_name {
                    parent_node = node;
                    break;
                }
                nodes.extend(self.outline_nodes[node].children.iter().copied());
            }
        }
        let page_name = self.page_name.clone();
        let page_outline_node = self.add_outline_node(parent_node, action_handle, &page_name);
        for (_, (group_name, group)) in std::mem::take(&mut self.bookmarks_in_page) {
            let group_node = self.add_outline_node(page_outline_node, action_handle, &group_name);
            for (bbox, reference) in group {
                let bottom_left = self.iu_to_pdf_user_space(bbox.position());
                let top_right = self.iu_to_pdf_user_space(bbox.end());
                let bottom_left = V2::new(clamp_to_i32(bottom_left.x), clamp_to_i32(bottom_left.y));
                let top_right = V2::new(clamp_to_i32(top_right.x), clamp_to_i32(top_right.y));
                action_handle = self.emit_go_to_rect(page_handle, bottom_left, top_right);
                self.add_outline_node(group_node, action_handle, &reference);
            }
            let mut children = std::mem::take(&mut self.outline_nodes[group_node].children);
            let nodes = &self.outline_nodes;
            crate::geom::stl_sort::sort_by(&mut children, |&a, &b| compare_utf16(&nodes[a].title, &nodes[b].title));
            self.outline_nodes[group_node].children = children;
        }
        self.hyperlinks_in_page.clear();
        self.hyperlink_menus_in_page.clear();
    }

    fn emit_go_to_rect(&mut self, page_handle: i32, bottom_left: V2, top_right: V2) -> i32 {
        let action_handle = self.alloc_pdf_object();
        self.start_pdf_object(action_handle);
        let line = format!("<</S /GoTo /D [{} 0 R /FitR {} {} {} {}]\n>>\n", page_handle, bottom_left.x, bottom_left.y, top_right.x, top_right.y);
        self.out(&line);
        self.close_pdf_object();
        action_handle
    }

    fn emit_go_to_page(&mut self, page_handle: i32) -> i32 {
        let action_handle = self.alloc_pdf_object();
        self.start_pdf_object(action_handle);
        let line = format!("<</S /GoTo /D [{page_handle} 0 R /Fit]\n>>\n");
        self.out(&line);
        self.close_pdf_object();
        action_handle
    }

    fn add_outline_node(&mut self, parent: usize, action_handle: i32, title: &str) -> usize {
        let entry_handle = self.alloc_pdf_object();
        self.outline_nodes.push(OutlineNode { action_handle, title: title.to_string(), entry_handle, children: Vec::new() });
        let index = self.outline_nodes.len() - 1;
        self.outline_nodes[parent].children.push(index);
        self.total_outline_nodes += 1;
        index
    }

    fn emit_outline_node(&mut self, node: usize, parent_handle: i32, next_node: i32, prev_node: i32) {
        let node_handle = self.outline_nodes[node].entry_handle;
        let children = self.outline_nodes[node].children.clone();
        let mut prev_handle = -1;
        for (index, &child) in children.iter().enumerate() {
            let next_handle = children.get(index + 1).map_or(-1, |&next| self.outline_nodes[next].entry_handle);
            self.emit_outline_node(child, node_handle, next_handle, prev_handle);
            prev_handle = self.outline_nodes[child].entry_handle;
        }
        if parent_handle != -1 {
            self.start_pdf_object(node_handle);
            let entry = &self.outline_nodes[node];
            let mut s = format!("<<\n/Title {}\n/Parent {} 0 R\n", encode_string(&entry.title), parent_handle);
            if next_node > 0 {
                s.push_str(&format!("/Next {next_node} 0 R\n"));
            }
            if prev_node > 0 {
                s.push_str(&format!("/Prev {prev_node} 0 R\n"));
            }
            if let (Some(&first), Some(&last)) = (entry.children.first(), entry.children.last()) {
                s.push_str(&format!("/Count {}\n", -(entry.children.len() as i32)));
                s.push_str(&format!("/First {} 0 R\n", self.outline_nodes[first].entry_handle));
                s.push_str(&format!("/Last {} 0 R\n", self.outline_nodes[last].entry_handle));
            }
            if entry.action_handle != -1 {
                s.push_str(&format!("/A {} 0 R\n", entry.action_handle));
            }
            s.push_str(">>\n");
            self.out(&s);
            self.close_pdf_object();
        }
    }

    fn emit_outline(&mut self) -> i32 {
        if self.outline_nodes[0].children.is_empty() {
            return -1;
        }
        let root_handle = self.alloc_pdf_object();
        self.outline_nodes[0].entry_handle = root_handle;
        self.emit_outline_node(0, -1, -1, -1);
        self.start_pdf_object(root_handle);
        let root = &self.outline_nodes[0];
        let first = self.outline_nodes[*root.children.first().expect("the root has children")].entry_handle;
        let last = self.outline_nodes[*root.children.last().expect("the root has children")].entry_handle;
        let s = format!("<< /Type /Outlines\n   /Count {}\n   /First {} 0 R\n   /Last {} 0 R\n>>\n", self.total_outline_nodes, first, last);
        self.out(&s);
        self.close_pdf_object();
        root_handle
    }

    fn emit_stroke_fonts(&mut self) {
        let mut fonts = std::mem::take(&mut self.stroke_fonts);
        for subset in fonts.all_subsets_mut() {
            if subset.glyph_count() <= 1 {
                subset.char_procs_handle = -1;
                subset.font_handle = -1;
                subset.to_unicode_handle = -1;
                continue;
            }
            for glyph in &mut subset.glyphs {
                let handle = self.start_pdf_stream(-1);
                if !glyph.stream.is_empty() {
                    self.base.write(&glyph.stream);
                    self.base.write("\n");
                }
                self.close_pdf_stream();
                glyph.char_proc_handle = handle;
            }
            let dict_handle = self.start_pdf_object(-1);
            let mut s = String::from("<<\n");
            for glyph in &subset.glyphs {
                s.push_str(&format!("    /{} {} 0 R\n", glyph.name, glyph.char_proc_handle));
            }
            s.push_str(">>\n");
            self.out(&s);
            self.close_pdf_object();
            subset.char_procs_handle = dict_handle;
            let to_unicode_handle = self.start_pdf_stream(-1);
            let cmap = subset.build_to_unicode_cmap();
            self.base.write(&cmap);
            self.close_pdf_stream();
            subset.to_unicode_handle = to_unicode_handle;
            let scale = 1.0 / subset.units_per_em();
            let font_handle = self.start_pdf_object(-1);
            let s = format!(
                "<<\n/Type /Font\n/Subtype /Type3\n/Name {}\n/FontBBox [ {} {} {} {} ]\n/FontMatrix [ {} 0 0 {} 0 0 ]\n/CharProcs {} 0 R\n/Encoding << /Type /Encoding /Differences {} >>\n/FirstChar {}\n/LastChar {}\n/Widths {}\n/ToUnicode {} 0 R\n/Resources << /ProcSet [/PDF /Text] >>\n>>\n",
                subset.resource_name(),
                encode_double(subset.bbox_min_x),
                encode_double(subset.bbox_min_y),
                encode_double(subset.bbox_max_x),
                encode_double(subset.bbox_max_y),
                encode_double(scale),
                encode_double(scale),
                subset.char_procs_handle,
                subset.build_differences_array(),
                subset.first_char(),
                subset.last_char(),
                subset.build_widths_array(),
                subset.to_unicode_handle
            );
            self.out(&s);
            self.close_pdf_object();
            subset.font_handle = font_handle;
        }
        self.stroke_fonts = fonts;
    }

    fn emit_images(&mut self) {
        let images = std::mem::take(&mut self.image_handles);
        for (&img_handle, image) in &images {
            self.start_pdf_object(img_handle);
            let len_handle = self.alloc_pdf_object();
            let smask_handle = if image.has_alpha || image.mask.is_some() { self.alloc_pdf_object() } else { -1 };
            let mut s = format!(
                "<<\n/Type /XObject\n/Subtype /Image\n/BitsPerComponent 8\n/ColorSpace {}\n/Width {}\n/Height {}\n/Filter /FlateDecode\n/Length {} 0 R\n",
                if self.base.color_mode { "/DeviceRGB" } else { "/DeviceGray" },
                image.width,
                image.height,
                len_handle
            );
            if smask_handle != -1 {
                s.push_str(&format!("/SMask {smask_handle} 0 R\n"));
            }
            s.push_str(">>\nstream\n");
            self.out(&s);
            let background = self.base.render_settings.background_color.to_colour();
            let background = [background.red, background.green, background.blue];
            let mut pixels = Vec::new();
            for &[r, g, b, _] in image.rgba.as_chunks().0 {
                let [r, g, b] = if image.mask == Some([r, g, b]) { background } else { [r, g, b] };
                if self.base.color_mode {
                    pixels.extend_from_slice(&[r, g, b]);
                } else {
                    pixels.push(crate::geom::util::ki_round(f64::from(r) * 0.2126 + f64::from(g) * 0.7152 + f64::from(b) * 0.0722) as u8);
                }
            }
            let stream = self.defer_stream(pixels);
            self.out("\nendstream\n");
            self.close_pdf_object();
            self.start_pdf_object(len_handle);
            self.defer_length(stream);
            self.close_pdf_object();
            if smask_handle != -1 {
                self.start_pdf_object(smask_handle);
                let smask_len_handle = self.alloc_pdf_object();
                let s = format!(
                    "<<\n/Type /XObject\n/Subtype /Image\n/BitsPerComponent 8\n/ColorSpace /DeviceGray\n/Width {}\n/Height {}\n/Length {} 0 R\n/Filter /FlateDecode\n>>\nstream\n",
                    image.width, image.height, smask_len_handle
                );
                self.out(&s);
                let alpha: Vec<u8> = match image.mask {
                    Some(mask) => image.rgba.as_chunks().0.iter().map(|&[r, g, b, _]| if [r, g, b] == mask { 0 } else { 255 }).collect(),
                    None => image.rgba.as_chunks().0.iter().map(|&[_, _, _, alpha]| alpha).collect(),
                };
                let stream = self.defer_stream(alpha);
                self.out("\nendstream\n");
                self.close_pdf_object();
                self.start_pdf_object(smask_len_handle);
                self.defer_length(stream);
                self.close_pdf_object();
            }
        }
        self.image_handles = images;
    }

    fn annot_rect(user_box: &UserBox) -> String {
        format!(
            "<<\n/Type /Annot\n/Subtype /Link\n/Rect [{} {} {} {}]\n/Border [16 16 0]\n",
            encode_double(user_box.left()),
            encode_double(user_box.bottom()),
            encode_double(user_box.right()),
            encode_double(user_box.top())
        )
    }

    fn menu_js(&self, urls: &[String]) -> String {
        let mut js = String::from("ShM([\n");
        for url in urls {
            if let Some(property) = url.strip_prefix('!') {
                let scheme = ["http:", "https:", "file:"].iter().find_map(|scheme| property.find(scheme).map(|at| (*scheme, at)));
                match scheme {
                    Some(("file:", at)) => {
                        let href = normalize_file_uri(&(self.resolve_uri)(&property[at..]));
                        let display = format!("{}{}", &property[..at], href);
                        js.push_str(&js_entry(&display, &href));
                    }
                    Some((_, at)) => {
                        let href = (self.resolve_uri)(&property[at..]);
                        js.push_str(&js_entry(property, &href));
                    }
                    None => {
                        let mut converted = None;
                        if let Some(eq) = property.find(" = ") {
                            let mut href = (self.resolve_uri)(&property[eq + 3..]);
                            if href.starts_with('/') || href.starts_with("${") || is_drive_path(&href) || href.starts_with("\\\\") {
                                if !href.starts_with('/') {
                                    href = href.replace('\\', "/");
                                    href = if href.starts_with("//") { format!("file:{href}") } else { format!("file:///{href}") };
                                } else {
                                    href = format!("file://{href}");
                                }
                                converted = Some(normalize_file_uri(&href));
                            }
                        }
                        match converted {
                            Some(href) => js.push_str(&js_entry(property, &href)),
                            None => js.push_str(&format!("[\"{}\"],\n", escape_string(property, EscapeContext::JsStr))),
                        }
                    }
                }
            } else if let Some(page_number) = url.strip_prefix('#') {
                if let Some(index) = self.page_numbers.iter().position(|number| number == page_number) {
                    let menu_text = format!("Show Page {page_number}");
                    js.push_str(&format!("[\"{}\", \"#{}\"],\n", escape_string(&menu_text, EscapeContext::JsStr), index));
                }
            } else {
                let mut href = (self.resolve_uri)(url);
                if !href.starts_with("http:") && !href.starts_with("https:") && !href.starts_with("file:") {
                    if href.starts_with('/') || href.starts_with("${") {
                        href = format!("file://{href}");
                    } else if is_drive_path(&href) {
                        href = format!("file:///{}", href.replace('\\', "/"));
                    } else if href.starts_with("\\\\") {
                        href = format!("file:{}", href.replace('\\', "/"));
                    }
                }
                if href.starts_with("file:") {
                    href = normalize_file_uri(&href);
                }
                if href.starts_with("http:") || href.starts_with("https:") || href.starts_with("file:") {
                    js.push_str(&js_entry(&format!("Open {href}"), &href));
                }
            }
        }
        js.push_str("]);");
        js
    }

    fn emit_links(&mut self) {
        for (handle, (user_box, url)) in std::mem::take(&mut self.hyperlink_handles) {
            self.start_pdf_object(handle);
            let mut s = Self::annot_rect(&user_box);
            if let Some(page_number) = url.strip_prefix('#') {
                match self.page_numbers.iter().position(|number| number == page_number) {
                    Some(index) => s.push_str(&format!("/Dest [{} 0 R /FitB]\n>>\n", self.page_handles[index])),
                    None => s.push_str("/A << /Type /Action /S /NOP >>\n>>\n"),
                }
            } else {
                let url = (self.resolve_uri)(&url);
                s.push_str(&format!("/A << /Type /Action /S /URI /URI {} >>\n>>\n", encode_string(&url)));
            }
            self.out(&s);
            self.close_pdf_object();
        }
        for (handle, (user_box, urls)) in std::mem::take(&mut self.hyperlink_menu_handles) {
            let js = self.menu_js(&urls);
            self.start_pdf_object(handle);
            let mut s = Self::annot_rect(&user_box);
            s.push_str(&format!("/A << /Type /Action /S /JavaScript /JS {} >>\n>>\n", encode_string(&js)));
            self.out(&s);
            self.close_pdf_object();
        }
        self.start_pdf_object(self.js_names_handle);
        let s = format!(
            "<< /JavaScript\n << /Names\n    [ (JSInit) << /Type /Action /S /JavaScript /JS {} >> ]\n >>\n>>\n",
            encode_string(SHOW_MENU_JS)
        );
        self.out(&s);
        self.close_pdf_object();
    }

    fn emit_outline_fonts(&mut self) {
        let mut fonts = std::mem::take(&mut self.outline_fonts);
        for subset in fonts.all_subsets_mut() {
            if !subset.has_glyphs() {
                continue;
            }
            let font_data = std::fs::read(&subset.font.file).unwrap_or_default();
            if font_data.is_empty() {
                continue;
            }
            let font_file_handle = self.start_pdf_stream(-1);
            self.base.out.extend_from_slice(&font_data);
            self.close_pdf_stream();
            let cid_map_handle = self.start_pdf_stream(-1);
            self.base.out.extend_from_slice(&subset.build_cid_to_gid_stream());
            self.close_pdf_stream();
            let to_unicode_handle = self.start_pdf_stream(-1);
            self.base.write(&subset.build_to_unicode_cmap());
            self.close_pdf_stream();
            let descriptor_handle = self.start_pdf_object(-1);
            let s = format!(
                "<<\n/Type /FontDescriptor\n/FontName /{}\n/Flags {}\n/ItalicAngle {}\n/Ascent {}\n/Descent {}\n/CapHeight {}\n/StemV {}\n/FontBBox [ {} {} {} {} ]\n/FontFile2 {} 0 R\n>>\n",
                subset.base_font_name(),
                subset.flags,
                encode_double(subset.italic_angle),
                encode_double(subset.ascent),
                encode_double(subset.descent),
                encode_double(subset.cap_height),
                encode_double(subset.stem_v),
                encode_double(subset.bbox_min_x),
                encode_double(subset.bbox_min_y),
                encode_double(subset.bbox_max_x),
                encode_double(subset.bbox_max_y),
                font_file_handle
            );
            self.out(&s);
            self.close_pdf_object();
            let cid_font_handle = self.start_pdf_object(-1);
            let s = format!(
                "<<\n/Type /Font\n/Subtype /CIDFontType2\n/BaseFont /{}\n/CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >>\n/FontDescriptor {} 0 R\n/W {}\n/CIDToGIDMap {} 0 R\n>>\n",
                subset.base_font_name(),
                descriptor_handle,
                subset.build_widths_array(),
                cid_map_handle
            );
            self.out(&s);
            self.close_pdf_object();
            let font_handle = self.start_pdf_object(-1);
            let s = format!(
                "<<\n/Type /Font\n/Subtype /Type0\n/BaseFont /{}\n/Encoding /Identity-H\n/DescendantFonts [ {} 0 R ]\n/ToUnicode {} 0 R\n>>\n",
                subset.base_font_name(),
                cid_font_handle,
                to_unicode_handle
            );
            self.out(&s);
            self.close_pdf_object();
            subset.font_handle = font_handle;
        }
        self.outline_fonts = fonts;
    }

    fn end_plot_emit_resources(&mut self) {
        self.emit_outline_fonts();
        self.emit_stroke_fonts();
        self.start_pdf_object(self.font_res_dict_handle);
        let mut s = String::from("<<\n");
        for subset in self.outline_fonts.all_subsets() {
            if subset.font_handle >= 0 {
                s.push_str(&format!("    {} {} 0 R\n", subset.resource_name(), subset.font_handle));
            }
        }
        for subset in self.stroke_fonts.all_subsets() {
            if subset.font_handle >= 0 {
                s.push_str(&format!("    {} {} 0 R\n", subset.resource_name(), subset.font_handle));
            }
        }
        s.push_str(">>\n");
        self.out(&s);
        self.close_pdf_object();
        self.start_pdf_object(self.img_res_dict_handle);
        let mut s = String::from("<<\n\n");
        for handle in self.image_handles.keys() {
            s.push_str(&format!("    /Im{handle} {handle} 0 R\n"));
        }
        s.push_str(">>\n");
        self.out(&s);
        self.close_pdf_object();
        if let Some(dict) = self.alpha_dict_handle {
            let states = self.alpha_states.clone();
            for (&bits, &handle) in &states {
                let alpha = encode_double(f64::from_bits(bits));
                self.start_pdf_object(handle);
                self.out(&format!("<< /Type /ExtGState /ca {alpha} /CA {alpha} >>\n"));
                self.close_pdf_object();
            }
            self.start_pdf_object(dict);
            let refs: String = states.values().map(|handle| format!("    /GS{handle} {handle} 0 R\n")).collect();
            self.out(&format!("<<\n{refs}>>\n"));
            self.close_pdf_object();
        }
        self.emit_images();
        self.emit_links();
    }

    pub fn plot_3d_model(&mut self, model: &[u8], views: &[Pdf3dView]) {
        let mut fov_handles: Vec<(f32, i32)> = Vec::new();
        let mut view_handles = Vec::new();
        for view in views {
            let fov_handle = match fov_handles.iter().find(|(fov, _)| *fov == view.fov) {
                Some((_, handle)) => *handle,
                None => {
                    let handle = self.alloc_pdf_object();
                    fov_handles.push((view.fov, handle));
                    self.start_pdf_object(handle);
                    let line = format!("<<\n/FOV {}\n/PS /Min\n/Subtype /P\n>>\n", encode_double(f64::from(view.fov)));
                    self.out(&line);
                    self.close_pdf_object();
                    handle
                }
            };
            let view_handle = self.alloc_pdf_object();
            self.start_pdf_object(view_handle);
            let matrix: Vec<String> = view.camera_matrix.iter().map(|value| format!("{:.6}", f64::from(*value))).collect();
            let line = format!(
                "<<\n/Type /3DView\n/XN ({})\n/IN ({})\n/MS /M\n/C2W [{}]\n/CO {:.6}\n/NR false\n/BG<<\n/Type /3DBG\n/Subtype /SC\n/CS /DeviceRGB\n/C [1.000000 1.000000 1.000000]>>\n/P {} 0 R\n/LS<<\n/Type /3DLightingScheme\n/Subtype /CAD>>\n>>\n",
                view.name,
                view.name,
                matrix.join(" "),
                f64::from(view.camera_center),
                fov_handle
            );
            self.out(&line);
            self.close_pdf_object();
            view_handles.push(view_handle);
        }
        self.model_3d_handle = self.start_pdf_object(-1);
        let length_handle = self.alloc_pdf_object();
        let references: String = view_handles.iter().map(|handle| format!("{handle} 0 R ")).collect();
        let line = format!("<<\n/Type /3D\n/Subtype /U3D\n/DV 0\n/VA [{references}]\n/Length {length_handle} 0 R\n/Filter /FlateDecode\n>>\nstream\n");
        self.out(&line);
        let stream = self.defer_stream(model.to_vec());
        self.out("\nendstream\n");
        self.close_pdf_object();
        self.start_pdf_object(length_handle);
        self.defer_length(stream);
        self.close_pdf_object();
    }

    pub(super) fn end_plot_document(&mut self) -> bool {
        self.close_page();
        if !self.export_3d_mode {
            self.end_plot_emit_resources();
        }
        self.start_pdf_object(self.page_tree_handle);
        let mut s = String::from("<<\n/Type /Pages\n/Kids [\n");
        for handle in &self.page_handles {
            s.push_str(&format!("{handle} 0 R\n"));
        }
        s.push_str(&format!("]\n/Count {}\n>>\n", self.page_handles.len()));
        self.out(&s);
        self.close_pdf_object();
        let info_dict_handle = self.start_pdf_object(-1);
        if self.base.title.is_empty() {
            let name = self.base.filename.rsplit('\\').next().unwrap_or("");
            self.base.title = name.rsplit('/').next().unwrap_or("").to_string();
        }
        let s = format!(
            "<<\n/Producer (KiCad PDF)\n/CreationDate ({})\n/Creator {}\n/Title {}\n/Author {}\n/Subject {}\n>>\n",
            self.creation_date,
            encode_string(&self.base.creator),
            encode_string(&self.base.title),
            encode_string(&self.base.author),
            encode_string(&self.base.subject)
        );
        self.out(&s);
        self.close_pdf_object();
        let outline_handle = if self.export_3d_mode { -1 } else { self.emit_outline() };
        let catalog_handle = self.start_pdf_object(-1);
        let s = if outline_handle > 0 {
            format!(
                "<<\n/Type /Catalog\n/Pages {} 0 R\n/Version /1.5\n/PageMode /UseOutlines\n/Outlines {} 0 R\n/Names {} 0 R\n/PageLayout /SinglePage\n>>\n",
                self.page_tree_handle, outline_handle, self.js_names_handle
            )
        } else {
            format!("<<\n/Type /Catalog\n/Pages {} 0 R\n/Version /1.5\n/PageMode /UseNone\n/PageLayout /SinglePage\n>>\n", self.page_tree_handle)
        };
        self.out(&s);
        self.close_pdf_object();
        self.resolve_deferred();
        let xref_start = self.output.len();
        let mut s = format!("xref\n0 {}\n0000000000 65535 f \n", self.xref_table.len());
        for offset in &self.xref_table[1..] {
            s.push_str(&format!("{offset:010} 00000 n \n"));
        }
        s.push_str(&format!(
            "trailer\n<< /Size {} /Root {} 0 R /Info {} 0 R >>\nstartxref\n{}\n%%EOF\n",
            self.xref_table.len(),
            catalog_handle,
            info_dict_handle,
            xref_start
        ));
        self.out(&s);
        true
    }
}

fn compress_stream(data: &[u8]) -> Vec<u8> {
    crate::sch::wx_image::deflate(data, 9, 15, libz_sys::Z_DEFAULT_STRATEGY)
}
