// Port of SGI libtess (Mesa GLU 9.0.3 src/libtess/render.c), the GLU tessellator that KiCad 10.0.8
// utils/idftools/vrml_layer.cpp calls. Rendering callbacks are collected as primitives; edge flags are not ported,
// because KiCad sets no edge flag callback.
// SGI FREE SOFTWARE LICENSE B (Version 2.0, Sept. 18, 2008). Copyright (C) 1991-2000 Silicon Graphics, Inc. All Rights
// Reserved. See the notice in mod.rs and http://oss.sgi.com/projects/FreeB/.

use super::mesh::{EId, F_HEAD, FId, Mesh, NONE};
use super::{Data, Primitive, PrimitiveKind, WindingRule};

#[derive(Clone, Copy)]
enum Render {
    Triangle,
    Fan,
    Strip,
}

struct FaceCount {
    size: i64,
    e_start: EId,
    render: Render,
}

struct Output<'a> {
    mesh: &'a mut Mesh,
    primitives: &'a mut Vec<Primitive>,
    lonely_tri_list: FId,
}

impl Output<'_> {
    fn begin(&mut self, kind: PrimitiveKind) {
        self.primitives.push(Primitive { kind, vertices: Vec::new() });
    }

    fn vertex(&mut self, data: Option<Data>) {
        let data = data.expect("libtess renders only vertices that carry client data");
        self.primitives.last_mut().expect("a primitive is open").vertices.push(data);
    }

    fn marked(&self, f: FId) -> bool {
        let face = self.mesh.fc(f);
        !face.inside || face.marked
    }

    fn add_to_trail(&mut self, f: FId, trail: &mut FId) {
        let face = self.mesh.fc_mut(f);
        face.trail = *trail;
        face.marked = true;
        *trail = f;
    }

    fn free_trail(&mut self, mut trail: FId) {
        while trail != NONE {
            let face = self.mesh.fc_mut(trail);
            face.marked = false;
            trail = face.trail;
        }
    }

    fn maximum_fan(&mut self, e_orig: EId) -> FaceCount {
        let mut new_face = FaceCount { size: 0, e_start: NONE, render: Render::Fan };
        let mut trail = NONE;
        let mut e = e_orig;
        while !self.marked(self.mesh.lface(e)) {
            self.add_to_trail(self.mesh.lface(e), &mut trail);
            new_face.size += 1;
            e = self.mesh.onext(e);
        }
        e = e_orig;
        while !self.marked(self.mesh.rface(e)) {
            self.add_to_trail(self.mesh.rface(e), &mut trail);
            new_face.size += 1;
            e = self.mesh.oprev(e);
        }
        new_face.e_start = e;
        self.free_trail(trail);
        new_face
    }

    fn maximum_strip(&mut self, e_orig: EId) -> FaceCount {
        let mut new_face = FaceCount { size: 0, e_start: NONE, render: Render::Strip };
        let mut head_size: i64 = 0;
        let mut tail_size: i64 = 0;
        let mut trail = NONE;

        let mut e = e_orig;
        while !self.marked(self.mesh.lface(e)) {
            self.add_to_trail(self.mesh.lface(e), &mut trail);
            tail_size += 1;
            e = self.mesh.dprev(e);
            if self.marked(self.mesh.lface(e)) {
                break;
            }
            self.add_to_trail(self.mesh.lface(e), &mut trail);
            tail_size += 1;
            e = self.mesh.onext(e);
        }
        let e_tail = e;

        e = e_orig;
        while !self.marked(self.mesh.rface(e)) {
            self.add_to_trail(self.mesh.rface(e), &mut trail);
            head_size += 1;
            e = self.mesh.oprev(e);
            if self.marked(self.mesh.rface(e)) {
                break;
            }
            self.add_to_trail(self.mesh.rface(e), &mut trail);
            head_size += 1;
            e = self.mesh.dnext(e);
        }
        let e_head = e;

        new_face.size = tail_size + head_size;
        if tail_size & 1 == 0 {
            new_face.e_start = super::mesh::sym(e_tail);
        } else if head_size & 1 == 0 {
            new_face.e_start = e_head;
        } else {
            new_face.size -= 1;
            new_face.e_start = self.mesh.onext(e_head);
        }
        self.free_trail(trail);
        new_face
    }

    fn render_maximum_face_group(&mut self, f_orig: FId) {
        let e = self.mesh.fc(f_orig).an_edge;
        let mut max = FaceCount { size: 1, e_start: e, render: Render::Triangle };
        let (lnext, lprev) = (self.mesh.lnext(e), self.mesh.lprev(e));
        for candidate in [e, lnext, lprev] {
            let new_face = self.maximum_fan(candidate);
            if new_face.size > max.size {
                max = new_face;
            }
        }
        for candidate in [e, lnext, lprev] {
            let new_face = self.maximum_strip(candidate);
            if new_face.size > max.size {
                max = new_face;
            }
        }
        match max.render {
            Render::Triangle => {
                let mut list = self.lonely_tri_list;
                self.add_to_trail(self.mesh.lface(max.e_start), &mut list);
                self.lonely_tri_list = list;
            }
            Render::Fan => self.render_fan(max.e_start),
            Render::Strip => self.render_strip(max.e_start),
        }
    }

    fn render_lonely_triangles(&mut self, mut f: FId) {
        self.begin(PrimitiveKind::Triangles);
        while f != NONE {
            let first = self.mesh.fc(f).an_edge;
            let mut e = first;
            loop {
                self.vertex(self.mesh.vx(self.mesh.org(e)).data);
                e = self.mesh.lnext(e);
                if e == first {
                    break;
                }
            }
            f = self.mesh.fc(f).trail;
        }
    }

    fn render_fan(&mut self, mut e: EId) {
        self.begin(PrimitiveKind::TriangleFan);
        self.vertex(self.mesh.vx(self.mesh.org(e)).data);
        self.vertex(self.mesh.vx(self.mesh.dst(e)).data);
        while !self.marked(self.mesh.lface(e)) {
            let lface = self.mesh.lface(e);
            self.mesh.fc_mut(lface).marked = true;
            e = self.mesh.onext(e);
            self.vertex(self.mesh.vx(self.mesh.dst(e)).data);
        }
    }

    fn render_strip(&mut self, mut e: EId) {
        self.begin(PrimitiveKind::TriangleStrip);
        self.vertex(self.mesh.vx(self.mesh.org(e)).data);
        self.vertex(self.mesh.vx(self.mesh.dst(e)).data);
        while !self.marked(self.mesh.lface(e)) {
            let lface = self.mesh.lface(e);
            self.mesh.fc_mut(lface).marked = true;
            e = self.mesh.dprev(e);
            self.vertex(self.mesh.vx(self.mesh.org(e)).data);
            if self.marked(self.mesh.lface(e)) {
                break;
            }
            let lface = self.mesh.lface(e);
            self.mesh.fc_mut(lface).marked = true;
            e = self.mesh.onext(e);
            self.vertex(self.mesh.vx(self.mesh.dst(e)).data);
        }
    }
}

pub fn render_mesh(mesh: &mut Mesh, primitives: &mut Vec<Primitive>) {
    let mut out = Output { mesh, primitives, lonely_tri_list: NONE };
    let mut f = out.mesh.fc(F_HEAD).next;
    while f != F_HEAD {
        out.mesh.fc_mut(f).marked = false;
        f = out.mesh.fc(f).next;
    }
    f = out.mesh.fc(F_HEAD).next;
    while f != F_HEAD {
        let face = out.mesh.fc(f);
        if face.inside && !face.marked {
            out.render_maximum_face_group(f);
        }
        f = out.mesh.fc(f).next;
    }
    if out.lonely_tri_list != NONE {
        let list = out.lonely_tri_list;
        out.render_lonely_triangles(list);
    }
}

pub fn render_boundary(mesh: &Mesh, primitives: &mut Vec<Primitive>) {
    let mut f = mesh.fc(F_HEAD).next;
    while f != F_HEAD {
        if mesh.fc(f).inside {
            let mut vertices = Vec::new();
            let first = mesh.fc(f).an_edge;
            let mut e = first;
            loop {
                vertices.push(mesh.vx(mesh.org(e)).data.expect("libtess renders only vertices that carry client data"));
                e = mesh.lnext(e);
                if e == first {
                    break;
                }
            }
            primitives.push(Primitive { kind: PrimitiveKind::LineLoop, vertices });
        }
        f = mesh.fc(f).next;
    }
}

const SIGN_INCONSISTENT: i32 = 2;

fn check_orientation(cache: &[([f64; 3], Data)], norm: [f64; 3]) -> i32 {
    let [([x0, y0, z0], _), rest @ ..] = cache else { return 0 };
    let from_first = |([x, y, z], _): &([f64; 3], Data)| [x - x0, y - y0, z - z0];
    let [nx, ny, nz] = norm;
    let mut sign = 0;
    for [previous, current] in rest.array_windows() {
        let [xp, yp, zp] = from_first(previous);
        let [xc, yc, zc] = from_first(current);
        let dot = (yp * zc - zp * yc) * nx + (zp * xc - xp * zc) * ny + (xp * yc - yp * xc) * nz;
        if dot != 0.0 {
            if dot > 0.0 {
                if sign < 0 {
                    return SIGN_INCONSISTENT;
                }
                sign = 1;
            } else {
                if sign > 0 {
                    return SIGN_INCONSISTENT;
                }
                sign = -1;
            }
        }
    }
    sign
}

pub fn render_cache(
    cache: &[([f64; 3], Data)],
    normal: [f64; 3],
    winding_rule: WindingRule,
    boundary_only: bool,
    primitives: &mut Vec<Primitive>,
) -> bool {
    if cache.len() < 3 {
        return true;
    }
    let sign = check_orientation(cache, normal);
    if sign == SIGN_INCONSISTENT {
        return false;
    }
    if sign == 0 {
        return true;
    }
    match winding_rule {
        WindingRule::Odd | WindingRule::NonZero => {}
        WindingRule::Positive if sign < 0 => return true,
        WindingRule::Negative if sign > 0 => return true,
        WindingRule::AbsGeqTwo => return true,
        _ => {}
    }
    let kind = if boundary_only {
        PrimitiveKind::LineLoop
    } else if cache.len() > 3 {
        PrimitiveKind::TriangleFan
    } else {
        PrimitiveKind::Triangles
    };
    let mut vertices = vec![cache[0].1];
    if sign > 0 {
        vertices.extend(cache[1..].iter().map(|(_, data)| *data));
    } else {
        vertices.extend(cache[1..].iter().rev().map(|(_, data)| *data));
    }
    primitives.push(Primitive { kind, vertices });
    true
}
