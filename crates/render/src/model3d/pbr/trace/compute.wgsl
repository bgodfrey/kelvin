@group(0) @binding(1) var<storage, read> nodes: array<Node>;

fn inside(node: Node, o: vec3f, inv: vec3f, limit: f32) -> bool {
    let a = (node.lo - o) * inv;
    let b = (node.hi - o) * inv;
    let lo = min(a, b);
    let hi = max(a, b);
    return max(max(lo.x, lo.y), max(lo.z, 0.0)) <= min(min(hi.x, hi.y), min(hi.z, limit));
}

fn intersect(o: vec3f, d: vec3f, distance: f32, shadow: bool) -> Hit {
    var hit = ground(o, d, distance);
    let inv = reciprocal(d);
    var top = f.tree.x;
    while top < f.tree.y {
        let node = nodes[top];
        if !inside(node, o, inv, hit.t) {
            top = node.next;
            continue;
        }
        top++;
        if node.first == 0u { continue; }
        let id = node.first >> 3u;
        let obj = objects[id];
        let origin = (obj.inv * vec4f(o, 1.0)).xyz;
        let dir = (obj.inv * vec4f(d, 0.0)).xyz;
        let local_inv = reciprocal(dir);
        var j = obj.root;
        while j < obj.end {
            let leaf = nodes[j];
            if !inside(leaf, origin, local_inv, hit.t) {
                j = leaf.next;
                continue;
            }
            j++;
            let count = leaf.first & 7u;
            for (var i = 0u; i < count; i++) {
                let k = (leaf.first >> 3u) + i;
                let tri = triangles[k];
                let e = tri.b - tri.a;
                let g = tri.c - tri.a;
                let p = cross(dir, g);
                let det = dot(e, p);
                if abs(det) < 1e-14 { continue; }
                let s = origin - tri.a;
                let u = dot(s, p) / det;
                if u < 0.0 || u > 1.0 { continue; }
                let q = cross(s, e);
                let v = dot(dir, q) / det;
                if v < 0.0 || u + v > 1.0 { continue; }
                let flat = e.z == 0.0 && g.z == 0.0;
                let t = select(dot(g, q) / det, -s.z * local_inv.z, flat);
                if t > 0.000001 && t < hit.t {
                    if !visible(tri, obj.opacity, shadow) { continue; }
                    hit = Hit(t, k, id, vec2f(u, v));
                    if shadow { return hit; }
                }
            }
        }
    }
    return hit;
}
