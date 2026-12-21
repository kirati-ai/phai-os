// WGSL shader matching phai-3d's CPU rasterizer (phase 3D-2, ready for phai-gpu).

struct Uniforms {
    mvp: mat4x4<f32>,
    model: mat4x4<f32>,
    base_color: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    ambient: vec4<f32>,
    eye: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var tex_samp: sampler;
@group(0) @binding(2) var tex_img: texture_2d<f32>;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_n: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var out: VsOut;
    let wp = u.model * vec4<f32>(v.pos, 1.0);
    out.clip = u.mvp * vec4<f32>(v.pos, 1.0);
    out.world_pos = wp.xyz;
    out.world_n = normalize((u.model * vec4<f32>(v.normal, 0.0)).xyz);
    out.uv = v.uv;
    return out;
}

@fragment
fn fs_main(f: VsOut) -> @location(0) vec4<f32> {
    let n = normalize(f.world_n);
    let l = normalize(-u.light_dir.xyz);
    let ndotl = max(dot(n, l), 0.0);
    let tex = textureSample(tex_img, tex_samp, f.uv);
    let light_k = u.ambient.rgb * u.ambient.w + u.light_color.rgb * (ndotl * u.light_color.w);
    return vec4<f32>(clamp(tex.rgb * u.base_color.rgb * light_k, vec3<f32>(0.0), vec3<f32>(1.0)), tex.a * u.base_color.a);
}
