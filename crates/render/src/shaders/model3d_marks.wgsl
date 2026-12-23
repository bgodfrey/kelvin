struct Place {
    mvp: mat4x4<f32>,
    rect: vec4<f32>,
    target_size: vec2<f32>,
    linear_out: u32,
    pad: u32,
};

@group(0) @binding(0) var<uniform> place: Place;

struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) colour: vec4<f32>,
};

@vertex
fn marks_vertex(@location(0) at: vec3<f32>, @location(1) colour: vec4<f32>) -> Out {
    let clip = place.mvp * vec4<f32>(at, 1.0);
    let scale = place.rect.zw / place.target_size;
    let centre = (2.0 * place.rect.xy + place.rect.zw) / place.target_size - vec2<f32>(1.0);
    return Out(vec4<f32>(clip.x * scale.x + clip.w * centre.x, clip.y * scale.y - clip.w * centre.y, 0.5 * clip.w, clip.w), colour);
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}

@fragment
fn marks_fragment(in: Out) -> @location(0) vec4<f32> {
    let low = place.rect.xy;
    let high = place.rect.xy + place.rect.zw;
    if any(in.position.xy < low) || any(in.position.xy >= high) {
        discard;
    }
    let c = in.colour;
    if place.linear_out == 0u || c.a <= 0.0 {
        return c;
    }
    return vec4<f32>(to_linear(c.rgb / c.a) * c.a, c.a);
}
