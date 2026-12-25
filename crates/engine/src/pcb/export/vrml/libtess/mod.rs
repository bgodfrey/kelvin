// Port of SGI libtess (Mesa GLU 9.0.3 src/libtess/tess.c and normal.c), the GLU tessellator that KiCad 10.0.8
// utils/idftools/vrml_layer.cpp calls through gluNewTess. Callbacks are collected: the combine requests in the order
// GLU makes them, then the rendered primitives. Only a polygon normal given by the caller is ported, because KiCad
// always sets one.
//
// SGI FREE SOFTWARE LICENSE B (Version 2.0, Sept. 18, 2008)
// Copyright (C) 1991-2000 Silicon Graphics, Inc. All Rights Reserved.
//
// Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated
// documentation files (the "Software"), to deal in the Software without restriction, including without limitation the
// rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to
// permit persons to whom the Software is furnished to do so, subject to the following conditions:
//
// The above copyright notice including the dates of first publication and either this permission notice or a
// reference to http://oss.sgi.com/projects/FreeB/ shall be included in all copies or substantial portions of the
// Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO
// THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL SILICON
// GRAPHICS, INC. BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
//
// Except as contained in this notice, the name of Silicon Graphics, Inc. shall not be used in advertising or otherwise
// to promote the sale, use or other dealings in this Software without prior written authorization from Silicon
// Graphics, Inc.
//
// Author: Eric Veach, July 1994.

mod dict;
mod geom;
mod mesh;
mod priorityq;
mod render;
mod sweep;
mod tessmono;

use crate::geom::xyz::dot;
use mesh::{EId, Mesh, NONE, V_HEAD};

pub const MAX_COORD: f64 = 1.0e150;

const MAX_CACHE: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindingRule {
    Odd,
    NonZero,
    Positive,
    Negative,
    AbsGeqTwo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Data {
    Client(usize),
    Combined(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Combine {
    pub coords: [f64; 3],
    pub data: [Option<Data>; 4],
    pub weights: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimitiveKind {
    LineLoop,
    TriangleFan,
    TriangleStrip,
    Triangles,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Primitive {
    pub kind: PrimitiveKind,
    pub vertices: Vec<Data>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TessOutput {
    pub combined: Vec<Combine>,
    pub primitives: Vec<Primitive>,
}

#[derive(Debug, Clone)]
pub struct Tesselator {
    pub winding_rule: WindingRule,
    pub boundary_only: bool,
    pub normal: [f64; 3],
    mesh: Option<Mesh>,
    last_edge: EId,
    cache: Vec<([f64; 3], Data)>,
    empty_cache: bool,
}

impl Default for Tesselator {
    fn default() -> Self {
        Tesselator::new()
    }
}

fn long_axis(v: [f64; 3]) -> usize {
    let abs = |x: f64| if x < 0.0 { -x } else { x };
    let mut i = 0;
    if abs(v[1]) > abs(v[0]) {
        i = 1;
    }
    if abs(v[2]) > abs(v[i]) {
        i = 2;
    }
    i
}

fn project_polygon(mesh: &mut Mesh, norm: [f64; 3]) {
    assert!(norm != [0.0; 3], "KiCad always gives the tessellator a normal");
    let i = long_axis(norm);
    let mut s_unit = [0.0; 3];
    let mut t_unit = [0.0; 3];
    s_unit[(i + 1) % 3] = 1.0;
    s_unit[(i + 2) % 3] = 0.0;
    t_unit[(i + 1) % 3] = if norm[i] > 0.0 { -0.0 } else { 0.0 };
    t_unit[(i + 2) % 3] = if norm[i] > 0.0 { 1.0 } else { -1.0 };
    let mut v = mesh.vx(V_HEAD).next;
    while v != V_HEAD {
        let coords = mesh.vx(v).coords;
        let vertex = mesh.vx_mut(v);
        vertex.s = dot(coords, s_unit);
        vertex.t = dot(coords, t_unit);
        v = vertex.next;
    }
}

impl Tesselator {
    pub fn new() -> Tesselator {
        Tesselator {
            winding_rule: WindingRule::Odd,
            boundary_only: false,
            normal: [0.0; 3],
            mesh: None,
            last_edge: NONE,
            cache: Vec::new(),
            empty_cache: false,
        }
    }

    fn add_vertex(&mut self, coords: [f64; 3], data: Data) {
        let mesh = self.mesh.as_mut().expect("the mesh exists");
        let mut e = self.last_edge;
        if e == NONE {
            e = mesh.make_edge_loop();
            mesh.mesh_splice(e, mesh::sym(e));
        } else {
            mesh.split_edge(e);
            e = mesh.lnext(e);
        }
        let org = mesh.org(e);
        let vertex = mesh.vx_mut(org);
        vertex.data = Some(data);
        vertex.coords = coords;
        mesh.ed_mut(e).winding = 1;
        mesh.ed_mut(mesh::sym(e)).winding = -1;
        self.last_edge = e;
    }

    fn empty_cache(&mut self) {
        self.mesh = Some(Mesh::new());
        for (coords, data) in std::mem::take(&mut self.cache) {
            self.add_vertex(coords, data);
        }
        self.empty_cache = false;
    }

    pub fn begin_polygon(&mut self) {
        self.cache.clear();
        self.empty_cache = false;
        self.mesh = None;
    }

    pub fn begin_contour(&mut self) {
        self.last_edge = NONE;
        if !self.cache.is_empty() {
            self.empty_cache = true;
        }
    }

    pub fn vertex(&mut self, coords: [f64; 3], data: usize) {
        let data = Data::Client(data);
        if self.empty_cache {
            self.empty_cache();
            self.last_edge = NONE;
        }
        if self.mesh.is_none() {
            if self.cache.len() < MAX_CACHE {
                self.cache.push((coords, data));
                return;
            }
            self.empty_cache();
        }
        self.add_vertex(coords, data);
    }

    pub fn end_contour(&mut self) {}

    pub fn end_polygon(&mut self) -> TessOutput {
        let mut output = TessOutput::default();
        if self.mesh.is_none() {
            if render::render_cache(&self.cache, self.normal, self.winding_rule, self.boundary_only, &mut output.primitives) {
                return output;
            }
            self.empty_cache();
        }
        let mut mesh = self.mesh.take().expect("the mesh exists");
        project_polygon(&mut mesh, self.normal);
        sweep::compute_interior(&mut mesh, self.winding_rule, &mut output.combined);
        if self.boundary_only {
            tessmono::set_winding_number(&mut mesh, 1, true);
            render::render_boundary(&mesh, &mut output.primitives);
        } else {
            tessmono::tessellate_interior(&mut mesh);
            render::render_mesh(&mut mesh, &mut output.primitives);
        }
        output
    }
}
