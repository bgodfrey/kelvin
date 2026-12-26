// Port of SGI libtess (Mesa GLU 9.0.3 src/libtess/mesh.c), the GLU tessellator that KiCad 10.0.8
// utils/idftools/vrml_layer.cpp calls.
// SGI FREE SOFTWARE LICENSE B (Version 2.0, Sept. 18, 2008). Copyright (C) 1991-2000 Silicon Graphics, Inc. All Rights
// Reserved. See the notice in mod.rs and http://oss.sgi.com/projects/FreeB/.

use super::Data;
use super::priorityq::Handle;

pub type VId = u32;
pub type FId = u32;
pub type EId = u32;
pub type RId = u32;

pub const NONE: u32 = u32::MAX;
pub const V_HEAD: VId = 0;
pub const F_HEAD: FId = 0;
pub const E_HEAD: EId = 0;

#[derive(Debug, Clone)]
pub struct Vertex {
    pub next: VId,
    pub prev: VId,
    pub an_edge: EId,
    pub data: Option<Data>,
    pub coords: [f64; 3],
    pub s: f64,
    pub t: f64,
    pub pq_handle: Handle,
}

#[derive(Debug, Clone)]
pub struct Face {
    pub next: FId,
    pub prev: FId,
    pub an_edge: EId,
    pub trail: FId,
    pub marked: bool,
    pub inside: bool,
}

#[derive(Debug, Clone)]
pub struct HalfEdge {
    pub next: EId,
    pub onext: EId,
    pub lnext: EId,
    pub org: VId,
    pub ring: u32,
    pub active_region: RId,
    pub winding: i32,
}

#[derive(Debug, Clone)]
pub struct Mesh {
    pub v: Vec<Vertex>,
    pub f: Vec<Face>,
    pub e: Vec<HalfEdge>,
    ring_faces: Vec<FId>,
}

pub const fn sym(e: EId) -> EId {
    e ^ 1
}

fn blank_vertex() -> Vertex {
    Vertex { next: NONE, prev: NONE, an_edge: NONE, data: None, coords: [0.0; 3], s: 0.0, t: 0.0, pq_handle: Handle::Heap(0) }
}

fn blank_face() -> Face {
    Face { next: NONE, prev: NONE, an_edge: NONE, trail: NONE, marked: false, inside: false }
}

fn blank_edge() -> HalfEdge {
    HalfEdge { next: NONE, onext: NONE, lnext: NONE, org: NONE, ring: NONE, active_region: NONE, winding: 0 }
}

impl Mesh {
    pub fn new() -> Mesh {
        let mut head_v = blank_vertex();
        head_v.next = V_HEAD;
        head_v.prev = V_HEAD;
        let mut head_f = blank_face();
        head_f.next = F_HEAD;
        head_f.prev = F_HEAD;
        let mut e = blank_edge();
        e.next = E_HEAD;
        let mut e_sym = blank_edge();
        e_sym.next = sym(E_HEAD);
        Mesh { v: vec![head_v], f: vec![head_f], e: vec![e, e_sym], ring_faces: Vec::new() }
    }

    pub fn ed(&self, e: EId) -> &HalfEdge {
        &self.e[e as usize]
    }

    pub fn ed_mut(&mut self, e: EId) -> &mut HalfEdge {
        &mut self.e[e as usize]
    }

    pub fn vx(&self, v: VId) -> &Vertex {
        &self.v[v as usize]
    }

    pub fn vx_mut(&mut self, v: VId) -> &mut Vertex {
        &mut self.v[v as usize]
    }

    pub fn fc(&self, f: FId) -> &Face {
        &self.f[f as usize]
    }

    pub fn fc_mut(&mut self, f: FId) -> &mut Face {
        &mut self.f[f as usize]
    }

    pub fn onext(&self, e: EId) -> EId {
        self.ed(e).onext
    }

    pub fn lnext(&self, e: EId) -> EId {
        self.ed(e).lnext
    }

    pub fn org(&self, e: EId) -> VId {
        self.ed(e).org
    }

    pub fn dst(&self, e: EId) -> VId {
        self.ed(sym(e)).org
    }

    pub fn lface(&self, e: EId) -> FId {
        self.ring_faces[self.ed(e).ring as usize]
    }

    pub fn rface(&self, e: EId) -> FId {
        self.lface(sym(e))
    }

    pub fn oprev(&self, e: EId) -> EId {
        self.ed(sym(e)).lnext
    }

    pub fn lprev(&self, e: EId) -> EId {
        sym(self.ed(e).onext)
    }

    pub fn dprev(&self, e: EId) -> EId {
        sym(self.ed(e).lnext)
    }

    pub fn rprev(&self, e: EId) -> EId {
        self.ed(sym(e)).onext
    }

    pub fn dnext(&self, e: EId) -> EId {
        sym(self.rprev(e))
    }

    pub fn set_dst(&mut self, e: EId, v: VId) {
        self.ed_mut(sym(e)).org = v;
    }

    fn alloc_vertex(&mut self) -> VId {
        self.v.push(blank_vertex());
        (self.v.len() - 1) as VId
    }

    fn alloc_face(&mut self) -> FId {
        self.f.push(blank_face());
        (self.f.len() - 1) as FId
    }

    fn make_edge(&mut self, mut e_next: EId) -> EId {
        let e = self.e.len() as EId;
        self.e.push(blank_edge());
        self.e.push(blank_edge());
        let e_sym = sym(e);
        if e_next & 1 == 1 {
            e_next = sym(e_next);
        }
        let e_prev = self.ed(sym(e_next)).next;
        self.ed_mut(e_sym).next = e_prev;
        self.ed_mut(sym(e_prev)).next = e;
        self.ed_mut(e).next = e_next;
        self.ed_mut(sym(e_next)).next = e_sym;
        let half = self.ed_mut(e);
        half.onext = e;
        half.lnext = e_sym;
        let half = self.ed_mut(e_sym);
        half.onext = e_sym;
        half.lnext = e;
        e
    }

    fn splice(&mut self, a: EId, b: EId) {
        let a_onext = self.onext(a);
        let b_onext = self.onext(b);
        self.ed_mut(sym(a_onext)).lnext = b;
        self.ed_mut(sym(b_onext)).lnext = a;
        self.ed_mut(a).onext = b_onext;
        self.ed_mut(b).onext = a_onext;
    }

    fn make_vertex(&mut self, v_new: VId, e_orig: EId, v_next: VId) {
        let v_prev = self.vx(v_next).prev;
        self.vx_mut(v_new).prev = v_prev;
        self.vx_mut(v_prev).next = v_new;
        self.vx_mut(v_new).next = v_next;
        self.vx_mut(v_next).prev = v_new;
        self.vx_mut(v_new).an_edge = e_orig;
        self.vx_mut(v_new).data = None;
        let mut e = e_orig;
        loop {
            self.ed_mut(e).org = v_new;
            e = self.onext(e);
            if e == e_orig {
                break;
            }
        }
    }

    fn link_face(&mut self, f_new: FId, e_orig: EId, f_next: FId) {
        let f_prev = self.fc(f_next).prev;
        let inside = self.fc(f_next).inside;
        let face = self.fc_mut(f_new);
        face.prev = f_prev;
        face.next = f_next;
        face.an_edge = e_orig;
        face.trail = NONE;
        face.marked = false;
        face.inside = inside;
        self.fc_mut(f_prev).next = f_new;
        self.fc_mut(f_next).prev = f_new;
    }

    fn set_ring(&mut self, e_start: EId, ring: u32) {
        let mut e = e_start;
        loop {
            self.ed_mut(e).ring = ring;
            e = self.lnext(e);
            if e == e_start {
                break;
            }
        }
    }

    fn is_shorter(&self, a: EId, b: EId) -> bool {
        let (mut x, mut y) = (a, b);
        loop {
            x = self.lnext(x);
            if x == a {
                return true;
            }
            y = self.lnext(y);
            if y == b {
                return false;
            }
        }
    }

    fn make_face(&mut self, f_new: FId, e_orig: EId, f_next: FId) {
        self.link_face(f_new, e_orig, f_next);
        let rest = self.fc(f_next).an_edge;
        let (ring, added) = (self.ed(e_orig).ring, self.ring_faces.len() as u32);
        if self.is_shorter(e_orig, rest) {
            self.ring_faces.push(f_new);
            self.set_ring(e_orig, added);
        } else {
            self.ring_faces[ring as usize] = f_new;
            self.ring_faces.push(f_next);
            self.set_ring(rest, added);
        }
    }

    fn kill_edge(&mut self, mut e_del: EId) {
        if e_del & 1 == 1 {
            e_del = sym(e_del);
        }
        let e_next = self.ed(e_del).next;
        let e_prev = self.ed(sym(e_del)).next;
        self.ed_mut(sym(e_next)).next = e_prev;
        self.ed_mut(sym(e_prev)).next = e_next;
    }

    fn kill_vertex(&mut self, v_del: VId, new_org: VId) {
        let e_start = self.vx(v_del).an_edge;
        let mut e = e_start;
        loop {
            self.ed_mut(e).org = new_org;
            e = self.onext(e);
            if e == e_start {
                break;
            }
        }
        let v_prev = self.vx(v_del).prev;
        let v_next = self.vx(v_del).next;
        self.vx_mut(v_next).prev = v_prev;
        self.vx_mut(v_prev).next = v_next;
    }

    fn kill_face(&mut self, f_del: FId, new_lface: FId) {
        let e_start = self.fc(f_del).an_edge;
        let ring = self.ed(e_start).ring;
        if new_lface == NONE {
            self.ring_faces[ring as usize] = NONE;
        } else {
            let kept = self.fc(new_lface).an_edge;
            let kept_ring = self.ed(kept).ring;
            if self.is_shorter(e_start, kept) {
                self.set_ring(e_start, kept_ring);
            } else {
                self.ring_faces[ring as usize] = new_lface;
                self.set_ring(kept, ring);
            }
        }
        let f_prev = self.fc(f_del).prev;
        let f_next = self.fc(f_del).next;
        self.fc_mut(f_next).prev = f_prev;
        self.fc_mut(f_prev).next = f_next;
    }

    pub fn make_edge_loop(&mut self) -> EId {
        let v1 = self.alloc_vertex();
        let v2 = self.alloc_vertex();
        let f = self.alloc_face();
        let e = self.make_edge(E_HEAD);
        self.make_vertex(v1, e, V_HEAD);
        self.make_vertex(v2, sym(e), V_HEAD);
        self.link_face(f, e, F_HEAD);
        self.ring_faces.push(f);
        self.set_ring(e, self.ring_faces.len() as u32 - 1);
        e
    }

    pub fn mesh_splice(&mut self, e_org: EId, e_dst: EId) {
        if e_org == e_dst {
            return;
        }
        let mut joining_vertices = false;
        let mut joining_loops = false;
        if self.org(e_dst) != self.org(e_org) {
            joining_vertices = true;
            self.kill_vertex(self.org(e_dst), self.org(e_org));
        }
        if self.lface(e_dst) != self.lface(e_org) {
            joining_loops = true;
            self.kill_face(self.lface(e_dst), self.lface(e_org));
        }
        self.splice(e_dst, e_org);
        if !joining_vertices {
            let v = self.alloc_vertex();
            self.make_vertex(v, e_dst, self.org(e_org));
            let org = self.org(e_org);
            self.vx_mut(org).an_edge = e_org;
        }
        if !joining_loops {
            let f = self.alloc_face();
            let lface = self.lface(e_org);
            self.fc_mut(lface).an_edge = e_org;
            self.make_face(f, e_dst, lface);
        }
    }

    pub fn mesh_delete(&mut self, e_del: EId) {
        let e_del_sym = sym(e_del);
        let mut joining_loops = false;
        if self.lface(e_del) != self.rface(e_del) {
            joining_loops = true;
            self.kill_face(self.lface(e_del), self.rface(e_del));
        }
        if self.onext(e_del) == e_del {
            self.kill_vertex(self.org(e_del), NONE);
        } else {
            let rface = self.rface(e_del);
            self.fc_mut(rface).an_edge = self.oprev(e_del);
            let org = self.org(e_del);
            self.vx_mut(org).an_edge = self.onext(e_del);
            self.splice(e_del, self.oprev(e_del));
            if !joining_loops {
                let f = self.alloc_face();
                self.make_face(f, e_del, self.lface(e_del));
            }
        }
        if self.onext(e_del_sym) == e_del_sym {
            self.kill_vertex(self.org(e_del_sym), NONE);
            self.kill_face(self.lface(e_del_sym), NONE);
        } else {
            let lface = self.lface(e_del);
            self.fc_mut(lface).an_edge = self.oprev(e_del_sym);
            let org = self.org(e_del_sym);
            self.vx_mut(org).an_edge = self.onext(e_del_sym);
            self.splice(e_del_sym, self.oprev(e_del_sym));
        }
        self.kill_edge(e_del);
    }

    pub fn add_edge_vertex(&mut self, e_org: EId) -> EId {
        let e_new = self.make_edge(e_org);
        let e_new_sym = sym(e_new);
        self.splice(e_new, self.lnext(e_org));
        self.ed_mut(e_new).org = self.dst(e_org);
        let v = self.alloc_vertex();
        self.make_vertex(v, e_new_sym, self.org(e_new));
        let ring = self.ed(e_org).ring;
        self.ed_mut(e_new).ring = ring;
        self.ed_mut(e_new_sym).ring = ring;
        e_new
    }

    pub fn split_edge(&mut self, e_org: EId) -> EId {
        let temp = self.add_edge_vertex(e_org);
        let e_new = sym(temp);
        self.splice(sym(e_org), self.oprev(sym(e_org)));
        self.splice(sym(e_org), e_new);
        self.set_dst(e_org, self.org(e_new));
        let new_dst = self.dst(e_new);
        self.vx_mut(new_dst).an_edge = sym(e_new);
        self.ed_mut(sym(e_new)).ring = self.ed(sym(e_org)).ring;
        self.ed_mut(e_new).winding = self.ed(e_org).winding;
        self.ed_mut(sym(e_new)).winding = self.ed(sym(e_org)).winding;
        e_new
    }

    pub fn connect(&mut self, e_org: EId, e_dst: EId) -> EId {
        let e_new = self.make_edge(e_org);
        let e_new_sym = sym(e_new);
        let mut joining_loops = false;
        if self.lface(e_dst) != self.lface(e_org) {
            joining_loops = true;
            self.kill_face(self.lface(e_dst), self.lface(e_org));
        }
        self.splice(e_new, self.lnext(e_org));
        self.splice(e_new_sym, e_dst);
        self.ed_mut(e_new).org = self.dst(e_org);
        self.ed_mut(e_new_sym).org = self.org(e_dst);
        let ring = self.ed(e_org).ring;
        self.ed_mut(e_new).ring = ring;
        self.ed_mut(e_new_sym).ring = ring;
        let lface = self.lface(e_org);
        self.fc_mut(lface).an_edge = e_new_sym;
        if !joining_loops {
            let f = self.alloc_face();
            self.make_face(f, e_new, lface);
        }
        e_new
    }
}
