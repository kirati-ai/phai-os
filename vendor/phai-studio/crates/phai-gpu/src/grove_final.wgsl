// The grove's last pass (grove.wgsl put it together): the mist and the edges, into the screen's pixels.

struct U {
    size: vec4<f32>,
    culm: array<vec4<f32>, 64>,
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var vignette: texture_2d<f32>;
@group(0) @binding(2) var accum: texture_2d<f32>;

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}

// the mist at the foot, the edges darkened; whole steps of 1/255 as the CPU's
@fragment
fn fs_final(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let xy = vec2<i32>(p.xy);
    let y = floor(p.y);
    let t = max(y / u.size.y - 0.82, 0.0) / 0.18 * 0.45;
    let c = mix(textureLoad(accum, xy, 0).rgb, vec3<f32>(8.0, 28.0, 18.0) / 255.0, t);
    let v = textureLoad(vignette, xy, 0).r;
    let o = floor(clamp(c * v, vec3<f32>(0.0), vec3<f32>(1.0)) * 255.0 + 0.002) / 255.0;
    return vec4<f32>(o, 0.0);
}
