struct Quad {
    rect: vec4<f32>,
    target_size: vec2<f32>,
    turn: vec2<f32>,
};

struct Corner {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@group(0) @binding(0) var<uniform> quad: Quad;
@group(0) @binding(1) var picture: texture_2d<f32>;

@vertex
fn image_vertex(@builtin(vertex_index) vi: u32) -> Corner {
    let corner = vec2<f32>(f32(vi & 1u), f32(vi >> 1u));
    var at = mix(quad.rect.xy, quad.rect.zw, corner);
    if quad.turn.y != 0.0 || quad.turn.x != 1.0 {
        let half = quad.target_size * 0.5;
        let offset = at - half;
        at = half + vec2<f32>(quad.turn.x * offset.x - quad.turn.y * offset.y, quad.turn.y * offset.x + quad.turn.x * offset.y);
    }
    let p = at / quad.target_size;
    return Corner(vec4<f32>(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0), corner);
}

@fragment
fn image_fragment(in: Corner) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(picture));
    let texel = clamp(vec2<i32>(floor(in.uv * vec2<f32>(size))), vec2<i32>(0), size - 1);
    let c = textureLoad(picture, texel, 0);
    if c.a <= 0.01 {
        discard;
    }
    return vec4<f32>(c.rgb * c.a, c.a);
}
