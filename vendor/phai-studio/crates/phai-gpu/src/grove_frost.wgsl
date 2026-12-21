// The frost under a glass card, from the grove's own picture still on the card (no readback between):
// phai-os bamboo.rs `frost`, step for step, in whole steps of 255 as its integers.
//   down: a quarter of the size, each pixel the mean of its 4 x 4 (floored)
//   along / across: a box of 9 (radius 4) each way, three times, the edges held (floored)
//   up: enlarged smoothly from pixels' centres, with 40 of 256 of the sharp grove in it (floored)
// The quarter-size pictures hold 0..255 (16-bit floats hold every whole number to 2048).

@group(0) @binding(0) var a: texture_2d<f32>;
@group(0) @binding(1) var b: texture_2d<f32>;

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}

// the grove's picture (0..1) as whole steps 0..255
fn sharp(xy: vec2<i32>) -> vec3<f32> {
    return floor(textureLoad(a, xy, 0).rgb * 255.0 + 0.5);
}

@fragment
fn fs_down(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(a));
    let q = vec2<i32>(p.xy) * 4;
    var acc = vec3<f32>(0.0);
    for (var dy = 0; dy < 4; dy++) {
        for (var dx = 0; dx < 4; dx++) {
            acc += sharp(min(q + vec2<i32>(dx, dy), size - 1));
        }
    }
    return vec4<f32>(floor(acc / 16.0), 1.0);
}

fn box9(p: vec4<f32>, step: vec2<i32>) -> vec4<f32> {
    let size = vec2<i32>(textureDimensions(a));
    let xy = vec2<i32>(p.xy);
    var acc = vec3<f32>(0.0);
    for (var k = -4; k <= 4; k++) {
        acc += textureLoad(a, clamp(xy + step * k, vec2<i32>(0), size - 1), 0).rgb;
    }
    return vec4<f32>(floor(acc / 9.0), 1.0);
}

@fragment
fn fs_along(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return box9(p, vec2<i32>(1, 0));
}

@fragment
fn fs_across(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return box9(p, vec2<i32>(0, 1));
}

// a: the grove's picture, b: the blurred quarter
@fragment
fn fs_up(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let q = vec2<i32>(textureDimensions(b));
    let qf = vec2<f32>(q - 1);
    let xy = vec2<i32>(p.xy);
    let f = clamp((floor(p.xy) + 0.5) / 4.0 - 0.5, vec2<f32>(0.0), qf);
    let i0 = vec2<i32>(f);
    let t = f - floor(f);
    let i1 = min(i0 + 1, q - 1);
    let top = textureLoad(b, i0, 0).rgb * (1.0 - t.x) + textureLoad(b, vec2<i32>(i1.x, i0.y), 0).rgb * t.x;
    let bot = textureLoad(b, vec2<i32>(i0.x, i1.y), 0).rgb * (1.0 - t.x) + textureLoad(b, i1, 0).rgb * t.x;
    let blurred = top * (1.0 - t.y) + bot * t.y;
    let o = floor((sharp(xy) * 40.0 + blurred * 216.0) / 256.0);
    return vec4<f32>(o / 255.0, 0.0);
}
