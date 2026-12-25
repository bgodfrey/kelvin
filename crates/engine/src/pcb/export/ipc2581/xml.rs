// Port of the parts of wxWidgets 3.2 src/xml/xml.cpp that KiCad 10.0.8 pcbnew/pcb_io/ipc2581/pcb_io_ipc2581.cpp
// uses: element nodes with attributes, child insertion and removal, and wxXmlDocument::Save with an indent step of 2.

use rustc_hash::FxHashMap;

const NONE: u32 = u32::MAX;
const PAGE_BITS: u32 = 16;
const VALUE_PAGE_BITS: u32 = 20;
const CHUNK: usize = 1 << 20;

struct Chunker<'a> {
    buf: String,
    sink: &'a mut dyn FnMut(Vec<u8>),
}

impl Chunker<'_> {
    fn flush_if_full(&mut self) {
        if self.buf.len() >= CHUNK {
            let full = std::mem::replace(&mut self.buf, String::with_capacity(CHUNK + 4096));
            (self.sink)(full.into_bytes());
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeId(u32);

#[derive(Debug, Clone, Copy)]
struct Node {
    run: u32,
    name: u32,
    first_attribute: u32,
    last_attribute: u32,
    parent: u32,
    first_child: u32,
    last_child: u32,
    prev: u32,
    next: u32,
}

#[derive(Debug)]
struct PointRun {
    x_name: u32,
    y_name: u32,
    scale: f64,
    sigfig: usize,
    points: Vec<[i32; 2]>,
}

#[derive(Debug, Clone, Copy)]
struct Attribute {
    name: u32,
    next: u32,
    value_at: u32,
    value_len: u32,
}

#[derive(Debug)]
struct Pages<T> {
    pages: Vec<Vec<T>>,
    len: u32,
}

impl<T> Default for Pages<T> {
    fn default() -> Pages<T> {
        Pages { pages: Vec::new(), len: 0 }
    }
}

impl<T> Pages<T> {
    fn push(&mut self, value: T) -> u32 {
        let index = self.len;
        assert!(index != NONE, "fewer than 4 billion XML entries");
        if index & ((1 << PAGE_BITS) - 1) == 0 {
            self.pages.push(Vec::with_capacity(1 << PAGE_BITS));
        }
        self.pages.last_mut().expect("a page").push(value);
        self.len += 1;
        index
    }

    fn get(&self, index: u32) -> &T {
        &self.pages[(index >> PAGE_BITS) as usize][(index & ((1 << PAGE_BITS) - 1)) as usize]
    }

    fn get_mut(&mut self, index: u32) -> &mut T {
        &mut self.pages[(index >> PAGE_BITS) as usize][(index & ((1 << PAGE_BITS) - 1)) as usize]
    }
}

#[derive(Debug, Default)]
pub struct XmlDoc {
    nodes: Pages<Node>,
    attributes: Pages<Attribute>,
    values: Vec<String>,
    runs: Vec<PointRun>,
    names: Vec<String>,
    name_index: FxHashMap<String, u32>,
}

impl XmlDoc {
    fn intern(&mut self, name: &str) -> u32 {
        if let Some(&index) = self.name_index.get(name) {
            return index;
        }
        let index = self.names.len() as u32;
        self.names.push(name.to_string());
        self.name_index.insert(name.to_string(), index);
        index
    }

    fn node(&self, node: NodeId) -> &Node {
        self.nodes.get(node.0)
    }

    fn node_mut(&mut self, node: u32) -> &mut Node {
        self.nodes.get_mut(node)
    }

    fn store_value(&mut self, value: &str) -> u32 {
        const PAGE: usize = 1 << VALUE_PAGE_BITS;
        let fits = self.values.last().is_some_and(|page| page.capacity() - page.len() >= value.len());
        if !fits {
            self.values.push(String::with_capacity(PAGE.max(value.len())));
        }
        let page_index = u32::try_from(self.values.len() - 1)
            .ok()
            .filter(|index| *index < 1 << (32 - VALUE_PAGE_BITS))
            .expect("fewer than 4 GB of XML attribute text");
        let page = self.values.last_mut().expect("a value page");
        let offset = page.len() as u32;
        page.push_str(value);
        page_index << VALUE_PAGE_BITS | offset
    }

    pub fn new_node(&mut self, name: &str) -> NodeId {
        let name = self.intern(name);
        let node = Node { run: NONE, name, first_attribute: NONE, last_attribute: NONE, parent: NONE, first_child: NONE, last_child: NONE, prev: NONE, next: NONE };
        NodeId(self.nodes.push(node))
    }

    pub fn add_point_run(&mut self, parent: NodeId, name: &str, x_name: &str, y_name: &str, scale: f64, sigfig: usize, points: impl Iterator<Item = [i32; 2]>) {
        let points: Vec<[i32; 2]> = points.collect();
        if points.is_empty() {
            return;
        }
        let node = self.new_node(name);
        let (x_name, y_name) = (self.intern(x_name), self.intern(y_name));
        self.runs.push(PointRun { x_name, y_name, scale, sigfig, points });
        let run = (self.runs.len() - 1) as u32;
        self.node_mut(node.0).run = run;
        self.add_child(parent, node);
    }

    pub fn name(&self, node: NodeId) -> &str {
        &self.names[self.node(node).name as usize]
    }

    pub fn add_attribute(&mut self, node: NodeId, name: &str, value: &str) {
        let name = self.intern(name);
        let value_at = self.store_value(value);
        let index = self.attributes.push(Attribute { name, next: NONE, value_at, value_len: value.len() as u32 });
        match self.node(node).last_attribute {
            NONE => self.node_mut(node.0).first_attribute = index,
            last => self.attributes.get_mut(last).next = index,
        }
        self.node_mut(node.0).last_attribute = index;
    }

    fn node_attributes(&self, node: NodeId) -> impl Iterator<Item = (&str, &str)> {
        let mut next = self.node(node).first_attribute;
        std::iter::from_fn(move || {
            if next == NONE {
                return None;
            }
            let attribute = self.attributes.get(next);
            next = attribute.next;
            let page = &self.values[(attribute.value_at >> VALUE_PAGE_BITS) as usize];
            let offset = (attribute.value_at & ((1 << VALUE_PAGE_BITS) - 1)) as usize;
            Some((self.names[attribute.name as usize].as_str(), &page[offset..offset + attribute.value_len as usize]))
        })
    }

    pub fn attribute(&self, node: NodeId, name: &str) -> String {
        self.node_attributes(node).find(|(n, _)| *n == name).map(|(_, v)| v.to_string()).unwrap_or_default()
    }

    pub fn children(&self, node: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        let mut next = self.node(node).first_child;
        std::iter::from_fn(move || {
            if next == NONE {
                return None;
            }
            let child = NodeId(next);
            next = self.node(child).next;
            Some(child)
        })
    }

    pub fn has_children(&self, node: NodeId) -> bool {
        self.node(node).first_child != NONE
    }

    fn link(&mut self, parent: u32, child: u32, prev: u32, next: u32) {
        let node = self.node_mut(child);
        node.parent = parent;
        node.prev = prev;
        node.next = next;
        match prev {
            NONE => self.node_mut(parent).first_child = child,
            prev => self.node_mut(prev).next = child,
        }
        match next {
            NONE => self.node_mut(parent).last_child = child,
            next => self.node_mut(next).prev = child,
        }
    }

    pub fn add_child(&mut self, parent: NodeId, child: NodeId) {
        let last = self.node(parent).last_child;
        self.link(parent.0, child.0, last, NONE);
    }

    pub fn insert_first(&mut self, parent: NodeId, child: NodeId) {
        let first = self.node(parent).first_child;
        self.link(parent.0, child.0, NONE, first);
    }

    pub fn insert_before(&mut self, parent: NodeId, child: NodeId, before: NodeId) {
        assert!(self.node(before).parent == parent.0, "the node is a child of its parent");
        let prev = self.node(before).prev;
        self.link(parent.0, child.0, prev, before.0);
    }

    pub fn insert_after(&mut self, prev: NodeId, child: NodeId) {
        let parent = self.node(prev).parent;
        assert!(parent != NONE, "the previous node has a parent");
        let next = self.node(prev).next;
        self.link(parent, child.0, prev.0, next);
    }

    pub fn remove_child(&mut self, parent: NodeId, child: NodeId) {
        let Node { parent: owner, prev, next, .. } = *self.node(child);
        assert!(owner == parent.0, "the node is a child of its parent");
        match prev {
            NONE => self.node_mut(parent.0).first_child = next,
            prev => self.node_mut(prev).next = next,
        }
        match next {
            NONE => self.node_mut(parent.0).last_child = prev,
            next => self.node_mut(next).prev = prev,
        }
        let node = self.node_mut(child.0);
        node.parent = NONE;
        node.prev = NONE;
        node.next = NONE;
    }

    pub fn save(&self, root: NodeId) -> String {
        let mut out = Vec::new();
        self.save_chunks(root, &mut |chunk| out.extend_from_slice(&chunk));
        String::from_utf8(out).expect("the XML is UTF-8")
    }

    pub fn save_chunks(&self, root: NodeId, sink: &mut dyn FnMut(Vec<u8>)) {
        let mut out = Chunker { buf: String::with_capacity(CHUNK + 4096), sink };
        out.buf.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        self.output_node(&mut out, root, 0);
        out.buf.push('\n');
        let rest = std::mem::take(&mut out.buf);
        (out.sink)(rest.into_bytes());
    }

    fn output_node(&self, out: &mut Chunker, node: NodeId, indent: usize) {
        out.buf.push('<');
        out.buf.push_str(self.name(node));
        for (name, value) in self.node_attributes(node) {
            out.buf.push(' ');
            out.buf.push_str(name);
            out.buf.push_str("=\"");
            escape(&mut out.buf, value);
            out.buf.push('"');
        }
        if !self.has_children(node) {
            out.buf.push_str("/>");
            return;
        }
        out.buf.push('>');
        for child in self.children(node) {
            match self.node(child).run {
                NONE => {
                    indentation(&mut out.buf, indent + 2);
                    self.output_node(out, child, indent + 2);
                }
                run => self.output_run(out, self.name(child), &self.runs[run as usize], indent + 2),
            }
            out.flush_if_full();
        }
        indentation(&mut out.buf, indent);
        out.buf.push_str("</");
        out.buf.push_str(self.name(node));
        out.buf.push('>');
    }
}

impl XmlDoc {
    fn output_run(&self, out: &mut Chunker, name: &str, run: &PointRun, indent: usize) {
        let (x_name, y_name) = (&self.names[run.x_name as usize], &self.names[run.y_name as usize]);
        for &[x, y] in &run.points {
            indentation(&mut out.buf, indent);
            out.buf.push('<');
            out.buf.push_str(name);
            out.buf.push(' ');
            out.buf.push_str(x_name);
            out.buf.push_str("=\"");
            super::write_float_val(&mut out.buf, run.scale * f64::from(x), run.sigfig);
            out.buf.push_str("\" ");
            out.buf.push_str(y_name);
            out.buf.push_str("=\"");
            super::write_float_val(&mut out.buf, -run.scale * f64::from(y), run.sigfig);
            out.buf.push_str("\"/>");
            out.flush_if_full();
        }
    }
}

fn indentation(out: &mut String, indent: usize) {
    out.push('\n');
    out.extend(std::iter::repeat_n(' ', indent));
}

fn escape(out: &mut String, value: &str) {
    for c in value.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#x9;"),
            '\n' => out.push_str("&#xA;"),
            '\r' => out.push_str("&#xD;"),
            c => out.push(c),
        }
    }
}
