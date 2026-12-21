// The bamboo grove in the wind put together by the graphics card (phai-os's bamboo.rs, Grove::compose
// lifted): its parts are made once by the CPU (the sky, each culm with its leaves in a strip of its
// own, the beams, the darkened edges); each moment the card lays them as the CPU does, in its order -
// the sky, the lights behind, the culms back to front each bent by the wind (its foot stays, its top
// goes furthest) with its glints, the beams after the far ones, the bubbles; then the mist at the
// foot and the edges. Colours are 0..1 here (the CPU's 0..255).

struct U {
    // width, height, the beams' shift, their strongest light
    size: vec4<f32>,
    // each culm: its strip's left on the screen, its width, the wind's push at its top, -
    culm: array<vec4<f32>, 64>,
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var sky: texture_2d<f32>;
@group(0) @binding(2) var beams: texture_2d<f32>;
@group(1) @binding(0) var strip: texture_2d<f32>;


fn clip(p: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(p.x / u.size.x * 2.0 - 1.0, 1.0 - p.y / u.size.y * 2.0, 0.0, 1.0);
}

fn corner(i: u32) -> vec2<f32> {
    var c = array<vec2<f32>, 6>(vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0), vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0));
    return c[i];
}

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}

@fragment
fn fs_sky(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(textureLoad(sky, vec2<i32>(p.xy), 0).rgb, 1.0);
}

// light falling between the far culms, drifting with the wind (added)
@fragment
fn fs_beams(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let x = i32(floor(p.x)) - i32(u.size.z);
    if (x < 0 || x >= i32(u.size.x)) {
        return vec4<f32>(0.0);
    }
    let a = textureLoad(beams, vec2<i32>(x, i32(p.y)), 0).r * u.size.w;
    return vec4<f32>(vec3<f32>(150.0, 255.0, 190.0) / 255.0 * a, 0.0);
}

// a soft disc of light, or one pixel's (added)
struct LightOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) at: vec4<f32>,
    @location(1) @interpolate(flat) col: vec4<f32>,
    @location(2) @interpolate(flat) kind: f32,
};

@vertex
fn vs_light(@builtin(vertex_index) i: u32, @location(0) at: vec4<f32>, @location(1) col: vec4<f32>, @location(2) kind: f32) -> LightOut {
    var lo: vec2<f32>;
    var hi: vec2<f32>;
    if (kind < 0.5) {
        let e = ceil(at.z + at.w);
        let c = trunc(at.xy);
        lo = c - e;
        hi = c + e + 1.0;
    } else {
        lo = at.xy;
        hi = at.xy + 1.0;
    }
    var o: LightOut;
    o.pos = clip(mix(lo, hi, corner(i)));
    o.at = at;
    o.col = col;
    o.kind = kind;
    return o;
}

@fragment
fn fs_light(v: LightOut) -> @location(0) vec4<f32> {
    var k = 1.0;
    if (v.kind < 0.5) {
        let d = distance(v.pos.xy, v.at.xy);
        k = clamp((v.at.z + v.at.w * 0.5 - d) / max(v.at.w, 0.5), 0.0, 1.0);
    }
    return vec4<f32>(v.col.rgb / 255.0 * v.col.a * k, 0.0);
}

// one culm, bent by the wind: each row slides by the push there, each pixel the strip's two nearest
struct CulmOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) ci: u32,
};

@vertex
fn vs_culm(@builtin(vertex_index) i: u32, @builtin(instance_index) ci: u32) -> CulmOut {
    let c = u.culm[ci];
    let lo = vec2<f32>(floor(c.x + min(c.z, 0.0)) - 2.0, 0.0);
    let hi = vec2<f32>(ceil(c.x + c.y + max(c.z, 0.0)) + 2.0, u.size.y);
    var o: CulmOut;
    o.pos = clip(mix(lo, hi, corner(i)));
    o.ci = ci;
    return o;
}

fn texel(j: i32, row: i32, width: i32) -> vec4<f32> {
    if (j < 0 || j >= width) {
        return vec4<f32>(0.0);
    }
    return textureLoad(strip, vec2<i32>(j, row), 0);
}

@fragment
fn fs_culm(v: CulmOut) -> @location(0) vec4<f32> {
    let c = u.culm[v.ci];
    let row = i32(floor(v.pos.y));
    let foot = max(1.0 - f32(row) / u.size.y, 0.0);
    let off = c.z * foot * foot;
    let whole = floor(off);
    let frac = off - whole;
    let j = i32(floor(v.pos.x)) - i32(c.x) - i32(whole);
    let width = i32(c.y);
    let q = texel(j, row, width);
    let p = texel(j - 1, row, width);
    // premultiplied: laid over what is behind it
    return q + (p - q) * frac;
}
