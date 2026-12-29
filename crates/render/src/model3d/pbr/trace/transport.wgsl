fn fresnel(f0: vec3f, cosine: f32) -> vec3f {
    return f0 + (1.0 - f0) * pow(clamp(1.0 - cosine, 0.0, 1.0), 5.0);
}

fn weight(a: f32, b: f32) -> f32 {
    return (a * a) / max(a * a + b * b, 1e-15);
}

fn microfacet(rough: f32, nv: f32, nl: f32, nh: f32, vh: f32) -> vec2f {
    let a = pow(max(0.09, rough), 4.0);
    let den = nh * nh * (a - 1.0) + 1.0;
    let distribution = a / (PI * den * den);
    let smith = 0.5 / max(1e-6, nl * sqrt(nv * nv * (1.0 - a) + a) + nv * sqrt(nl * nl * (1.0 - a) + a));
    return vec2f(distribution * smith, distribution * nh / (4.0 * vh));
}

fn ggx(m: Material, v: vec3f, l: vec3f, chance: f32) -> vec4f {
    let h = normalize(v + l);
    let nv = max(0.0001, dot(m.n, v));
    let nl = max(0.0, dot(m.n, l));
    let nh = max(0.0, dot(m.n, h));
    let vh = max(0.0001, dot(v, h));
    let surface = microfacet(m.rough, nv, nl, nh, vh);
    let spec = fresnel(m.f0, vh);
    var reflection = (1.0 - spec) * m.base / PI + spec * surface.x;
    var pdf = surface.y;
    if any(m.buried > vec3f(0.0)) {
        let copper = microfacet(0.54, nv, nl, nh, vh);
        let transmission = (1.0 - fresnel(m.f0, nv)) * (1.0 - fresnel(m.f0, nl));
        reflection += transmission * m.buried * copper.x;
        pdf = mix(pdf, copper.y, 0.4);
    }
    return vec4f(reflection * nl, mix(nl / PI, pdf, chance));
}

fn scatter(m: Material, v: vec3f, chance: f32) -> vec3f {
    let t = normalize(cross(m.n, select(vec3f(0, 0, 1), vec3f(0, 1, 0), abs(m.n.z) > 0.95)));
    let b = cross(m.n, t);
    let spec = rand() < chance;
    var rough = m.rough;
    if any(m.buried > vec3f(0.0)) && rand() < 0.4 { rough = 0.54; }
    let a = pow(max(0.09, rough), 4.0);
    let u = rand();
    let z = sqrt((1.0 - u) / select(1.0, 1.0 + (a - 1.0) * u, spec));
    let phi = 2.0 * PI * rand();
    let dir = z * m.n + sqrt(max(0.0, 1.0 - z * z)) * (cos(phi) * t + sin(phi) * b);
    return select(dir, reflect(-v, dir), spec);
}

fn light_count() -> u32 {
    return select(3u, 5u, f.base.w != 0.0);
}

fn panel_pdf(light: Panel, d: vec3f, distance: f32) -> f32 {
    let n = normalize(cross(light.u.xyz, light.v.xyz));
    return distance * distance / f32(light_count()) / (light.emission.w * max(1e-6, abs(dot(n, d))));
}

fn panel_uv(light: Panel, p: vec3f) -> vec2f {
    return vec2f(dot(p, light.u.xyz) / dot(light.u.xyz, light.u.xyz), dot(p, light.v.xyz) / dot(light.v.xyz, light.v.xyz));
}

fn radiance(light: Panel, uv: vec2f, point: vec3f, index: u32) -> vec3f {
    var beam = 1.0;
    if f.stage.w > 0.0 {
        let centre = f.eye[3].xyz - f.eye[2].xyz * f.lens.z;
        let v = (point - centre) / f.stage.w;
        let q = vec2f(dot(v, f.eye[0].xyz), dot(v, f.eye[1].xyz));
        let radial = dot(q, q * vec2f(0.83, 1.0));
        beam = 0.09 + 0.91 * exp(-2.72 * radial);
        if f.stage.x == 2.0 {
            beam = 0.032 + 0.968 * exp(-3.8 * radial);
        }
        if f.base.w != 0.0 {
            let h = (point.z - f.base.z) * f.plane.y / abs(f.base.w);
            let lid = smoothstep(0.11, 0.83, h);
            let mask = select(0.69, 0.31, f.stage.x == 2.0);
            let span = max(f.edge.z, f.edge.w);
            let across = dot(point.xy - f.base.xy, f.eye[0].xy + f.eye[1].xy * 0.58) / span;
            let softbox = mix(0.10, 2.85, smoothstep(-0.90, 0.91, across));
            let key = mix(mask, softbox, lid);
            beam = key * (0.54 + 0.46 * exp(-1.4 * radial));
            if index != 0u { beam = mix(0.46, 0.60 + softbox * 0.28, lid) * (0.55 + 0.45 * exp(-1.5 * radial)); }
        } else if index == 2u && f.stage.x > 0.0 {
            let warm = q + vec2f(0.42, 0.07);
            beam = 0.013 + 0.987 * exp(-dot(warm, warm * vec2f(14.0, 4.5)));
        }
    }
    let edge = max(abs(uv.x), abs(uv.y));
    return beam * light.emission.rgb * (1.0 - 0.44 * uv.y) * (1.0 - smoothstep(0.63, 1.0, edge));
}

fn local_xy(point: vec3f) -> vec2f {
    let d = point.xy - f.base.xy;
    return vec2f(dot(d, f.edge.xy), dot(d, vec2f(-f.edge.y, f.edge.x)));
}

fn footlight(o: vec3f, view: vec3f, m: Material, chance: f32, sample: vec2f) -> vec3f {
    let height = f.base.w;
    let h = (o.z - f.base.z) * f.plane.y;
    let xy = local_xy(o);
    let gap = abs(xy) - f.edge.zw;
    let dist = max(gap.x, gap.y);
    let width = 2.0 * min(f.edge.z, f.edge.w);
    let size = min(0.20 * f.plane.z, height * 0.24);
    if h < -0.001 * f.plane.z || dist < -size || max(dist, h) > width { return vec3f(0.0); }
    let x = gap.x > gap.y;
    let side = select(vec2f(-f.edge.y, f.edge.x), f.edge.xy, x);
    let tangent = select(f.edge.xy, vec2f(-f.edge.y, f.edge.x), x);
    let normal = sign(select(xy.y, xy.x, x)) * side;
    let b = select(xy.x, xy.y, x);
    let extent = select(f.edge.z, f.edge.w, x) * 0.88;
    let across = dist - 0.20 * size;
    let z = size * (0.05 + sample.y) - h;
    let r = max(length(vec2f(across, z)), size * 0.05);
    let angles = atan(vec2f(-extent - b, extent - b) / r);
    let along = r * tan(mix(angles.x, angles.y, sample.x));
    let delta = vec3f(tangent * along - normal * across, z * f.plane.y);
    let distance = max(length(delta), 1e-7);
    let l = delta / distance;
    if dot(l, m.n) <= 0.0 || dot(l, m.geometric) <= 0.0 || intersect(o, l, distance, true).index != MISS { return vec3f(0.0); }
    let area = size * (angles.y - angles.x) * (r * r + along * along) / r;
    let solid = area * abs(dot(l.xy, normal)) / (distance * distance);
    let falloff = (1.0 - smoothstep(0.6, 1.0, distance / width)) * (1.0 - smoothstep(0.86, 1.0, abs(b + along) / extent));
    let power = 0.10 + 0.90 * smoothstep(-0.24, 0.40, dot(normal, f.eye[2].xy));
    return power * vec3f(470.0, 110.0, 14.0) * ggx(m, view, l, chance).rgb * solid * falloff;
}

fn path(pixel: vec2u) -> Pixel {
    let uv = (vec2f(pixel) + sequence(vec2f(0.414213562, 0.732050808))) / vec2f(f.tree.zw);
    let offset = (uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0)) * f.lens.xy;
    let disc = sequence(vec2f(0.754877666, 0.569840291));
    let angle = 2.0 * PI * disc.x;
    let lens = select(vec2f(cos(angle), sin(angle)) * sqrt(disc.y) * f.lens.w, offset, f.lens.w < 0.0);
    var o = (f.eye * vec4f(lens, 0.0, 1.0)).xyz;
    let ray = select(offset - lens / f.lens.z, vec2f(0.0), f.lens.w < 0.0);
    var d = normalize((f.eye * vec4f(ray, -1.0, 0.0)).xyz);
    let first_light = sequence(vec2f(0.236067978, 0.645751311));
    let choice = fract(rand() + f32(sample_id % light_count()) / f32(light_count()));
    seed = hash(seed ^ hash(sample_id));
    var throughput = vec3f(1.0);
    var sum = vec3f(0.0);
    var previous_pdf = 0.0;
    var reflection_range = 0.0;
    var result: Pixel;
    for (var depth = 0u; depth <= 7u; depth++) {
        let hit = intersect(o, d, 1e8, false);
        if reflection_range > 0.0 {
            let height = hit.t * abs(d.z);
            if hit.index == MISS || height >= reflection_range { break; }
            throughput *= 1.0 - smoothstep(0.0, reflection_range, height);
            reflection_range = 0.0;
        } else if depth > 0u {
            for (var i = 0u; i < light_count(); i++) {
                let panel = f.lights[i];
                let n = cross(panel.u.xyz, panel.v.xyz);
                let t = dot(panel.center.xyz - o, n) / dot(n, d);
                if t > 0.0 && t < hit.t {
                    let st = panel_uv(panel, (o - panel.center.xyz) + d * t);
                    if all(abs(st) < vec2f(1.0)) {
                        sum += throughput * radiance(panel, st, o, i) * weight(previous_pdf, panel_pdf(panel, d, t));
                        result.light = vec4f(sum, 1.0);
                        return result;
                    }
                }
            }
        }
        if hit.index == MISS {
            if depth == 0u && f.plane.w > 0.5 { return result; }
            let azimuth = dot(d, f.eye[0].xyz);
            let flag = smoothstep(-0.72, 0.42, azimuth);
            let height = d.z * f.plane.y;
            let card = smoothstep(0.56, 0.91, -azimuth) * (1.0 - smoothstep(0.22, 0.64, abs(height)));
            sum += throughput * f.sky.rgb * ((0.23 + 1.25 * flag) * (0.65 + 0.35 * height) + 5.5 * card);
            break;
        }
        if depth == 0u && hit.index == GROUND && f.plane.w > 0.5 { return result; }
        let pos = o + d * hit.t;
        let m = material(hit, pos, -d);
        if depth == 0u {
            result.color = vec4f(m.base + m.f0 + m.buried, select(0.0, 0.04, hit.index == GROUND));
            let depth_ratio = -hit.t * dot(d, f.eye[2].xyz) / f.lens.z;
            let radius = max(0.0, f.lens.w) * abs(1.0 - 1.0 / depth_ratio) * f32(f.tree.z) / (2.0 * f.lens.z * f.lens.x);
            let detail = 1.0 - smoothstep(0.7, 3.5, radius);
            result.color = vec4f(mix(vec3f(0.18), result.color.rgb, detail), result.color.w);
            result.normal = vec4f(m.n * detail, select(depth_ratio, -depth_ratio, hit.index == GROUND));
        }
        if hit.index != GROUND && (triangles[hit.index].material & 255u) == 7u {
            let tri = triangles[hit.index];
            let local_ray = (objects[hit.object].inv * vec4f(d, 0.0)).xyz;
            let entering = dot(local_ray, cross(tri.b - tri.a, tri.c - tri.a)) < 0.0;
            let frost = unpack4x8unorm(tri.material).z;
            var facing = m.n;
            if frost > 0.3 { facing = normalize(m.n + frost * (vec3f(rand(), rand(), rand()) * 2.0 - 1.0)); }
            let transmitted = refract(d, facing, select(1.5, 1.0 / 1.5, entering));
            let reflectance = fresnel(vec3f(0.04), abs(dot(d, facing))).x;
            if dot(transmitted, m.geometric) >= 0.0 || rand() < reflectance {
                d = reflect(d, facing);
            } else {
                let tint = unpack4x8unorm(tri.color);
                let dyed = unpack4x8unorm(tri.material).w > 0.5;
                if dyed {
                    sum += throughput * srgb(tint.rgb) * f.sky.rgb * 0.24;
                    throughput *= mix(vec3f(1.0), srgb(tint.rgb), 0.58);
                } else {
                    throughput *= mix(vec3f(1.0), srgb(tint.rgb), tint.w);
                }
                d = transmitted;
            }
            o = pos + m.geometric * sign(dot(d, m.geometric)) * max(0.000006, f.plane.z * 0.00035);
            previous_pdf = 1e8;
            continue;
        }
        if hit.index == GROUND && depth == 0u {
            let phi = 2.0 * PI * rand();
            let r = sqrt(rand());
            let probe = vec3f(r * cos(phi), r * sin(phi), sqrt(1.0 - r * r) * f.plane.y);
            let range = min(27.0 * f.plane.z, max(f.board.z, f.board.w) * 0.29);
            let blocker = intersect(pos + m.n * 0.000006, probe, range, false);
            if blocker.index != MISS { throughput *= 0.035 + 0.965 * smoothstep(0.0, range, blocker.t); }
            if f.stage.x > 0.0 {
                let key = f.lights[0];
                let delta = key.center.xyz + key.u.xyz * (2.0 * first_light.x - 1.0) + key.v.xyz * (2.0 * first_light.y - 1.0) - pos;
                let direction = normalize(delta);
                let lit = intersect(pos + m.geometric * 0.000006, direction, length(delta), true).index == MISS;
                var shade = vec3f(0.14);
                if f.stage.x == 3.0 { shade = vec3f(0.24, 0.31, 0.49); }
                if f.stage.x == 4.0 { shade = vec3f(0.11, 0.09, 0.20); }
                var light = m.base;
                if f.stage.x == 2.0 {
                    let gloss = pow(max(0.0, dot(reflect(d, m.n), direction)), 6.0 / m.rough);
                    light *= 0.38 + 1.18 * max(0.0, dot(m.n, direction)) + 1.5 * gloss;
                }
                sum += throughput * light * select(shade, vec3f(1.0), lit);
                if f.stage.x != 1.0 { break; }
                reflection_range = max(f.stage.z * 1.65, f.plane.z * 2.0);
                o = pos + m.n * 0.000006;
                d = normalize(reflect(d, m.n) + probe * 0.055);
                throughput = vec3f(0.123 + 0.12 * pow(1.0 - abs(d.z), 3.0));
                continue;
            }
            if f.floor.w == 1.0 {
                let key = f.lights[0];
                let direction = normalize(key.center.xyz + key.u.xyz * (2.0 * rand() - 1.0) + key.v.xyz * (2.0 * rand() - 1.0) - pos);
                let shadow = intersect(pos + m.n * 0.000006, direction, range * 2.0, true);
                let grazing = normalize(probe * vec3f(1.0, 1.0, 0.23));
                let nearby = intersect(pos + m.n * 0.000006, grazing, range, false);
                let contact = select(0.05 + 0.95 * smoothstep(0.0, 0.60 * range, nearby.t), 1.0, nearby.index == MISS);
                sum += throughput * m.base * contact * select(0.24, 1.0, shadow.index == MISS);
                if f.boardz.w <= 0.0 { break; }
                reflection_range = f.boardz.w;
                o = pos + m.n * 0.000006;
                d = normalize(reflect(d, m.n) + probe * 0.21);
                throughput = vec3f(0.12 * contact);
                continue;
            }
        }
        let chance = select(select(0.27, 0.68, any(m.buried > vec3f(0.0))), 1.0, dot(m.base, vec3f(1.0)) < 0.00001);
        o = pos + m.geometric * max(0.000006, f.plane.z * 0.00035);
        if f.base.w > 0.0 && depth <= 1u {
            sum += throughput * footlight(o, -d, m, chance, sequence(vec2f(0.569840291, 0.754877666)));
        }
        let panel_index = min(light_count() - 1u, u32(select(rand(), choice, depth == 0u) * f32(light_count())));
        let panel = f.lights[panel_index];
        let st = select(vec2f(rand(), rand()), first_light, depth == 0u) * 2.0 - 1.0;
        let delta = panel.center.xyz - o + st.x * panel.u.xyz + st.y * panel.v.xyz;
        let distance = length(delta);
        let l = delta / distance;
        if dot(l, m.geometric) > 0.0 && dot(l, m.n) > 0.0 && intersect(o, l, distance, true).index == MISS {
            let brdf = ggx(m, -d, l, chance);
            let pdf = panel_pdf(panel, l, distance);
            var transmission = 1.0;
            if f.stage.x == 1.0 && f.stage.w == 0.0 && panel_index != 2u {
                let offset = (o.xy - f.board.xy - 0.5 * f.board.zw) / f.stage.y;
                transmission = 0.20 + 0.80 * smoothstep(-0.52, 0.30, dot(offset, f.eye[0].xy) + 0.42 * dot(offset, f.eye[1].xy));
            }
            if f.stage.x == 2.0 && panel_index == 0u && f.stage.w == 0.0 {
                let offset = (o.xy - f.board.xy - 0.5 * f.board.zw) / f.stage.y;
                transmission = 1.0 - 0.93 * smoothstep(0.29, 0.65, abs(dot(offset, f.eye[0].xy) + 0.13));
            }
            sum += throughput * transmission * radiance(panel, st, o, panel_index) * brdf.rgb * (weight(pdf, brdf.w) / pdf);
        }
        let next = scatter(m, -d, chance);
        if dot(next, m.geometric) <= 0.0 || dot(next, m.n) <= 0.0 { break; }
        let brdf = ggx(m, -d, next, chance);
        if brdf.w < 1e-8 { break; }
        previous_pdf = brdf.w;
        throughput = min(throughput * brdf.rgb / previous_pdf, vec3f(5.0));
        if depth >= 2u {
            let survive = clamp(max(throughput.r, max(throughput.g, throughput.b)), 0.08, 0.94);
            if rand() >= survive { break; }
            throughput /= survive;
        }
        d = next;
    }
    result.light = vec4f(sum, 1.0);
    return result;
}

@compute @workgroup_size(8, 8)
fn trace(@builtin(global_invocation_id) id: vec3u) {
    let pixel = f.tile.xy + id.xy;
    if any(pixel >= f.tree.zw) { return; }
    let i = id.x + id.y * 128u;
    var p: Pixel;
    if f.tile.z != 0u { p = film[i]; }
    for (var j = 0u; j < f.tile.w; j++) {
        sample_id = f.tile.z + j;
        seed = hash(pixel.x + pixel.y * f.tree.z);
        let s = path(pixel);
        let peak = max(s.light.r, max(s.light.g, s.light.b));
        let light = s.light.rgb * (10.0 / max(peak, 10.0));
        p.light += vec4f(light, s.light.a);
        let luminance = dot(light, vec3f(0.2126, 0.7152, 0.0722));
        p.color += vec4f(s.color.rgb, luminance * luminance + s.color.w * dot(f.floor.rgb, f.floor.rgb));
        p.normal += s.normal;
    }
    film[i] = p;
}
