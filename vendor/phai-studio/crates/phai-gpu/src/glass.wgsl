// Phai's water-drop glass, drawn by the graphics card: phai-os's glass.js fragment shader
// (crates/phai-admin/src/glass.js; as phai-form/src/glass.js gives it to web pages) in WGSL - a
// bamboo grove at dusk, its depths of culms with round shading, nodes and leaves, light through
// them from behind, fog between the depths, a slow sway; bent at the edges of every glass box as a
// lens would, with a rim of light where the light falls on it (the tilt or the pointer).

struct U {
    res: vec2f,
    t: f32,
    n: f32,
    tilt: vec2f,
    layers: f32,
    pad: f32,
    tint: vec4f,
    rect: array<vec4f, 16>,
    rad: array<vec4f, 4>,
};

@group(0) @binding(0) var<uniform> u: U;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    // one triangle over the whole picture
    let p = array<vec2f, 3>(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    return vec4f(p[i], 0.0, 1.0);
}

fn h1(n: f32) -> f32 {
    return fract(sin(n * 127.1) * 43758.5453);
}

fn leaf(p: vec2f, a: f32, l: f32, w: f32, c: vec3f, col: vec3f) -> vec3f {
    let s = sin(a);
    let k = cos(a);
    var v = vec2f(k * p.x + s * p.y, -s * p.x + k * p.y);
    v.y -= v.x * v.x * 1.6;
    if (v.x < 0.0 || v.x > l) {
        return col;
    }
    let e = w * pow(sin(3.1416 * v.x / l), 0.7);
    if (abs(v.y) > e) {
        return col;
    }
    let rib = 1.0 - smoothstep(0.0, e * 0.18, abs(v.y));
    return c * (0.75 + 0.25 * v.x / l) + c * rib * 0.35;
}

fn sky(q: vec2f) -> vec3f {
    let uv = q / u.res.y;
    let ar = u.res.x / u.res.y;
    let t = u.t;
    let lc = vec2f(ar * 0.5 + 0.15 * sin(t * 0.03), -0.05);
    let bl = exp(-2.2 * dot(uv - lc, uv - lc));
    var col = vec3f(0.01, 0.30, 0.13) * bl + vec3f(0.0, 0.035, 0.018) + vec3f(0.0, 0.12, 0.05) * exp(-4.0 * (1.0 - uv.y));
    let layers = i32(u.layers);
    let span = max(f32(layers - 1), 1.0);
    for (var L = 0; L < 8; L++) {
        if (L >= layers) {
            break;
        }
        // the theme's depths spread over Phai OS's four: far thin and many, near wide and few
        var fl = f32(L) * 3.0 / span;
        if (layers == 1) {
            fl = 2.0;
        }
        let sp = 0.20 + fl * 0.11;
        let w = 0.020 + fl * 0.020;
        let x = uv.x + (u.tilt.x * 0.025 + sin(t * 0.04) * 0.006) * (fl + 1.0) + fl * 0.37;
        let cell = floor(x / sp);
        let base = mix(vec3f(0.015, 0.10, 0.045), vec3f(0.09, 0.50, 0.24), (fl + 1.0) / 4.0);
        let fog = (3.0 - fl) / 3.0;
        let haze = col;
        for (var k = -1; k <= 1; k++) {
            let c = cell + f32(k);
            let r1 = h1(c * 1.7 + fl * 13.0);
            let r2 = h1(c * 3.1 + fl * 7.0);
            let r3 = h1(c * 5.3 + fl * 3.0);
            if (r3 < 0.22) {
                continue;
            }
            let ww = w * (0.7 + 0.6 * r2);
            let sway = sin(t * 0.35 + r1 * 6.28) * 0.010 * (1.0 - uv.y) * (fl * 0.5 + 0.5);
            let cx = (c + 0.2 + 0.6 * r1) * sp + sway;
            let d = (x - cx) / (ww * 0.5);
            let nh = 0.17 + 0.08 * r2 + fl * 0.04;
            if (abs(d) < 1.0) {
                let nr = sqrt(1.0 - d * d);
                let f = fract((uv.y + r1) / nh);
                let node = smoothstep(0.0, 0.014, f) * smoothstep(1.0, 0.986, f);
                var s = base * (0.22 + 0.78 * nr) + vec3f(0.45, 1.0, 0.65) * pow(max(-d, 0.0), 7.0) * 0.30 * (fl / 3.0 + 0.35);
                s *= 0.50 + 0.50 * node;
                s += vec3f(0.3, 0.9, 0.5) * smoothstep(0.975, 1.0, f) * 0.22 * nr;
                col = mix(s, haze + vec3f(0.0, 0.16, 0.08) * bl, fog * 0.55);
            }
            if (fl > 0.5) {
                let ny = floor((uv.y + r1) / nh);
                for (var m = 0; m < 2; m++) {
                    let nn = ny + f32(m);
                    let rl = h1(nn * 9.7 + c * 2.3 + fl);
                    if (rl < 0.45) {
                        continue;
                    }
                    let b = vec2f(cx, nn * nh - r1);
                    let p = vec2f(x, uv.y) - b;
                    let lcol = mix(base * 1.15, haze + vec3f(0.0, 0.16, 0.08) * bl, fog * 0.55);
                    var side = -1.0;
                    if (rl > 0.72) {
                        side = 1.0;
                    }
                    let ll = 0.06 + 0.04 * fl;
                    col = leaf(p * vec2f(side, 1.0), 0.35 + 0.3 * rl, ll, ll * 0.13, lcol, col);
                    col = leaf(p * vec2f(side, 1.0), 0.85 + 0.2 * rl, ll * 0.85, ll * 0.12, lcol * 0.92, col);
                    col = leaf(p * vec2f(-side, 1.0), 0.55 + 0.25 * rl, ll * 0.9, ll * 0.12, lcol * 0.85, col);
                }
            }
        }
    }
    let vc = (q - u.res * 0.5) / u.res.y;
    // Phai OS's emerald turned to the theme's colour, channel by channel
    return col * u.tint.rgb * 0.58 * (1.0 - 0.55 * dot(vc, vc));
}

// signed distance to a rounded rectangle (x, y, w, h in pixels, y down)
fn sdr(q: vec2f, r: vec4f, k: f32) -> f32 {
    let c = r.xy + r.zw * 0.5;
    let d = abs(q - c) - r.zw * 0.5 + k;
    return length(max(d, vec2f(0.0))) + min(max(d.x, d.y), 0.0) - k;
}

@fragment
fn fs(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    // y down already, as glass.js turns gl_FragCoord
    let q = pos.xy;
    var off = vec2f(0.0);
    var rim = 0.0;
    let n = i32(u.n);
    for (var i = 0; i < 16; i++) {
        if (i >= n) {
            break;
        }
        let r = u.rect[i];
        let k = u.rad[i / 4][i % 4];
        let d = sdr(q, r, k);
        if (d < 0.0) {
            let e = 0.6;
            let g = vec2f(sdr(q + vec2f(e, 0.0), r, k) - sdr(q - vec2f(e, 0.0), r, k), sdr(q + vec2f(0.0, e), r, k) - sdr(q - vec2f(0.0, e), r, k));
            let nrm = normalize(g + vec2f(1e-5));
            // a thick drop: the edge (within 18 px) bends the light inward the most
            let lens = 1.0 - smoothstep(0.0, 18.0, -d);
            off -= nrm * lens * lens * 22.0;
            let sp = pow(max(dot(nrm, normalize(vec2f(-0.35, -1.0) + u.tilt)), 0.0), 3.0);
            rim += sp * (1.0 - smoothstep(0.0, 3.5, -d)) * 0.9 + lens * 0.04;
        }
    }
    var c = sky(q + off);
    c += mix(vec3f(1.0), u.tint.rgb, 0.35) * vec3f(0.75, 1.0, 0.85) * rim;
    return vec4f(c, 1.0);
}
