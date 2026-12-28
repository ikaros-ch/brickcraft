// BrickCraft's photo-real path tracer on the GPU: the same integrator as pathtrace.rs (one
// invocation per pixel, one sample per pass, added into `acc`). LDraw space: up is -Y.

struct Tri { v0: vec4<f32>, v1: vec4<f32>, v2: vec4<f32>, n0: vec4<f32>, n1: vec4<f32>, n2: vec4<f32> };
struct Node { lo: vec4<f32>, hi: vec4<f32> };
struct Mat { a: vec4<f32>, p: vec4<f32>, e: vec4<f32> }; // e.w = gain
struct U {
    inv_vp: mat4x4<f32>,
    view_dir: vec4<f32>, // xyz; w = lens radius
    lens_t: vec4<f32>,   // lens basis; w = focus distance
    lens_b: vec4<f32>,   // lens basis; w = 1 for orthographic
    size: vec4<u32>,     // width, height, pass, bounces
    opts: vec4<u32>,     // lighting (0 studio, 1 daylight, 2 dark, 3 absolute dark, 4 night, 5 sunset, 6 cloudy), background (0 surroundings, 1 colour, 2 transparent), floor, lights
    bg: vec4<f32>,       // background colour (linear); w = floor height
    l0d: vec4<f32>, l0r: vec4<f32>, l1d: vec4<f32>, l1r: vec4<f32>,
    extra: vec4<u32>,    // x = first material of the surroundings (they cast no shadows); y = endless plate (0 none, 1 studs, 2 pin holes); z = lit faces
    ground: vec4<f32>,   // the plate: top height, grid origin x, z; w = how far off something may be to darken a corner
    ground_c: vec4<f32>, // its colour (linear)
    plates: vec4<u32>,   // Play's plates (plates.rs): cells in a row (0: none), rows, the highest cell
    plates_at: vec4<f32>, // how they are turned (cosine, sine), where the first cell begins (x, z)
    plates_look: vec4<f32>, // how rough they are and how much they shine; z = how much of the sky is full of clouds; w = ambient occlusion
    heart: vec4<f32>, // what the picture is of; w = 1 / how far round it squared (Scene::near)
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var<storage, read> tris: array<Tri>;
@group(0) @binding(2) var<storage, read> nodes: array<Node>;
@group(0) @binding(3) var<storage, read> mats: array<Mat>;
@group(0) @binding(4) var<storage, read_write> acc: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> albedo_out: array<vec4<f32>>;
@group(0) @binding(6) var<storage, read_write> normal_out: array<vec4<f32>>;
@group(0) @binding(7) var<storage, read> lamps: array<vec4<f32>>; // lit faces: number, running sum of area times light

const PI: f32 = 3.14159265;
const TAU: f32 = 6.2831853;
const UP: vec3<f32> = vec3<f32>(0.0, -1.0, 0.0);

var<private> seed: u32;

fn rnd() -> f32 {
    seed = seed * 747796405u + 2891336453u;
    var w = ((seed >> ((seed >> 28u) + 4u)) ^ seed) * 277803737u;
    w = (w >> 22u) ^ w;
    return f32(w >> 8u) / 16777216.0;
}

struct Hit { t: f32, i: u32, u: f32, v: f32, ok: bool };

fn normal_at(t: Tri, a: f32, b: f32) -> vec3<f32> {
    return normalize(t.n0.xyz * (1.0 - a - b) + t.n1.xyz * a + t.n2.xyz * b);
}

var<private> way: vec3<f32>; // what is left of the light that a ray of kind 2 follows

// Kind 0: the nearest hit. 1: any (shadow rays; the surroundings let them pass). 2: any solid one, and
// each clear one tints `way` and reflects a little away.
fn hit(o: vec3<f32>, d: vec3<f32>, tmax: f32, kind: u32) -> Hit {
    var h: Hit;
    h.ok = false;
    h.t = tmax;
    let safe = select(d, vec3<f32>(1e-8), abs(d) < vec3<f32>(1e-8));
    let inv = 1.0 / safe;
    var stack: array<u32, 64>;
    var sp = 1u;
    stack[0] = 0u;
    loop {
        if (sp == 0u) { break; }
        sp -= 1u;
        let n = nodes[stack[sp]];
        let t0 = (n.lo.xyz - o) * inv;
        let t1 = (n.hi.xyz - o) * inv;
        let tn = max(max(min(t0.x, t1.x), min(t0.y, t1.y)), min(t0.z, t1.z));
        let tf = min(min(max(t0.x, t1.x), max(t0.y, t1.y)), max(t0.z, t1.z));
        if (tn > tf || tf < 0.0 || tn > h.t) { continue; }
        let start = bitcast<u32>(n.lo.w);
        let count = bitcast<u32>(n.hi.w);
        if (count > 0u) {
            for (var k = start; k < start + count; k++) {
                let tr = tris[k];
                if (kind == 1u && bitcast<u32>(tr.v0.w) >= u.extra.x) { continue; }
                let e1 = tr.v1.xyz - tr.v0.xyz;
                let e2 = tr.v2.xyz - tr.v0.xyz;
                let p = cross(d, e2);
                let det = dot(e1, p);
                if (abs(det) < 1e-9) { continue; }
                let id = 1.0 / det;
                let s = o - tr.v0.xyz;
                let uu = dot(s, p) * id;
                if (uu < 0.0 || uu > 1.0) { continue; }
                let q = cross(s, e1);
                let vv = dot(d, q) * id;
                if (vv < 0.0 || uu + vv > 1.0) { continue; }
                let dist = dot(e2, q) * id;
                if (dist > 1e-3 && dist < h.t) {
                    if (kind == 2u) {
                        let clear = mats[bitcast<u32>(tr.v0.w)].a;
                        if (u32(clear.w) == 1u) {
                            way *= pow(clear.xyz, vec3<f32>(0.5)) * (1.0 - schlick(0.05, abs(dot(normal_at(tr, uu, vv), d))));
                            continue;
                        }
                    }
                    h.t = dist;
                    h.i = k;
                    h.u = uu;
                    h.v = vv;
                    h.ok = true;
                    if (kind != 0u) { return h; }
                }
            }
        } else if (sp + 2u <= 64u) {
            stack[sp] = start;
            stack[sp + 1u] = start + 1u;
            sp += 2u;
        }
    }
    return h;
}

// Rays that are still to be sent, to see how much light comes from there: to a light, or as `far` as a lit face. Each
// brings its light if nothing is in its way.
var<private> waits: u32;
var<private> wait_o: vec3<f32>;
var<private> wait_n: vec3<f32>;
var<private> wait_d: array<vec3<f32>, 4>;
var<private> wait_far: array<f32, 4>; // 0: a light
var<private> wait_c: array<vec3<f32>, 4>;

fn send(d: vec3<f32>, far: f32, light: vec3<f32>) {
    if (waits >= 4u) { return; }
    wait_d[waits] = d;
    wait_far[waits] = far;
    wait_c[waits] = light;
    waits += 1u;
}

fn basis_t(n: vec3<f32>) -> vec3<f32> {
    let a = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(n.x) > 0.9);
    return normalize(cross(n, a));
}

fn cosine_dir(n: vec3<f32>) -> vec3<f32> {
    let u1 = rnd();
    let u2 = rnd();
    let r = sqrt(u1);
    let phi = u2 * TAU;
    let t = basis_t(n);
    let b = cross(n, t);
    return normalize(t * r * cos(phi) + b * r * sin(phi) + n * sqrt(max(1.0 - u1, 0.0)));
}

fn cone_dir(d: vec3<f32>, cmax: f32) -> vec3<f32> {
    let c = 1.0 - rnd() * (1.0 - cmax);
    let s = sqrt(max(1.0 - c * c, 0.0));
    let phi = rnd() * TAU;
    let t = basis_t(d);
    let b = cross(d, t);
    return normalize(t * s * cos(phi) + b * s * sin(phi) + d * c);
}

fn glossy(d: vec3<f32>, n: vec3<f32>, rough: f32) -> vec3<f32> {
    let m = reflect(d, n);
    if (rough <= 0.0) { return m; }
    let j = vec3<f32>(rnd() - 0.5, rnd() - 0.5, rnd() - 0.5) * 2.0 * rough;
    let g = normalize(m + j);
    return select(m, g, dot(g, n) > 0.0);
}

fn schlick(f0: f32, c: f32) -> f32 {
    return f0 + (1.0 - f0) * pow(1.0 - clamp(c, 0.0, 1.0), 5.0);
}

// A star in direction d (pathtrace.rs star, the same pattern).
fn star(d: vec3<f32>) -> f32 {
    let q = vec3<i32>(floor(d * 300.0));
    var h = (bitcast<u32>(q.x) * 73856093u) ^ (bitcast<u32>(q.y) * 19349663u) ^ (bitcast<u32>(q.z) * 83492791u);
    h ^= h >> 13u;
    h *= 0x5bd1e995u;
    h ^= h >> 15u;
    let v = f32(h & 0xFFFFu) / 65535.0;
    if (v > 0.9985) { return (v - 0.9985) / 0.0015 * 1.5; }
    return 0.0;
}

fn environment(d: vec3<f32>) -> vec3<f32> {
    let up = dot(d, UP);
    if (u.opts.x == 0u) {
        let t = clamp(up * 0.5 + 0.5, 0.0, 1.0);
        return vec3<f32>(0.22 + 0.33 * t * t);
    } else if (u.opts.x == 1u) {
        if (up < 0.0) { return vec3<f32>(0.30, 0.29, 0.26); }
        let h = pow(1.0 - up, 5.0);
        return vec3<f32>(0.12, 0.26, 0.72) * (1.0 - h) + vec3<f32>(0.66, 0.76, 0.92) * h;
    }
    if (u.opts.x == 4u) {
        if (up < 0.0) { return vec3<f32>(0.004, 0.005, 0.008); }
        let h = pow(1.0 - up, 3.0);
        return vec3<f32>(0.004, 0.008, 0.026) * (1.0 - h) + vec3<f32>(0.022, 0.032, 0.06) * h;
    }
    if (u.opts.x == 5u) {
        if (up < 0.0) { return vec3<f32>(0.20, 0.13, 0.09); }
        let h = pow(1.0 - up, 4.0);
        return vec3<f32>(0.09, 0.10, 0.23) * (1.0 - h) + vec3<f32>(0.95, 0.40, 0.15) * h;
    }
    if (u.opts.x == 6u) {
        if (up < 0.0) { return vec3<f32>(0.24); }
        return vec3<f32>(0.50, 0.56, 0.63) + vec3<f32>(0.16 * pow(1.0 - up, 3.0));
    }
    if (u.opts.x == 3u) { return vec3<f32>(0.0); }
    return vec3<f32>(0.035) + vec3<f32>(0.05 * max(up, 0.0));
}

// The surroundings with their clouds (pathtrace.rs clouds, the same squares).
fn hashed(p: vec2<i32>) -> f32 {
    var h = (bitcast<u32>(p.x) * 73856093u) ^ (bitcast<u32>(p.y) * 19349663u);
    h ^= h >> 13u;
    h *= 0x5bd1e995u;
    h ^= h >> 15u;
    return f32(h & 0xFFFFu) / 65535.0;
}
fn hashes(p: vec2<f32>) -> f32 {
    let b = vec2<i32>(floor(p));
    let f = fract(p);
    let t = f * f * (3.0 - 2.0 * f);
    return mix(mix(hashed(b), hashed(b + vec2<i32>(1, 0)), t.x), mix(hashed(b + vec2<i32>(0, 1)), hashed(b + vec2<i32>(1, 1)), t.x), t.y);
}
fn cloudy(d: vec3<f32>, eye: bool) -> vec3<f32> {
    var clear = environment(d);
    let up = dot(d, UP);
    // (the stars are only for the eye: what shines would have specks from them)
    if (eye && u.opts.x == 4u && up > 0.0) { clear += vec3<f32>(star(d)); }
    let much = u.plates_look.z;
    if (much <= 0.0 || up < 0.015) { return clear; }
    let c = floor(d.xz / (up + 0.12) * 3.5);
    if (0.7 * hashes(c * 0.21 + 7.0) + 0.3 * hashes(c * 0.53) <= 1.0 - much) { return clear; }
    var colour = vec3<f32>(1.15, 1.17, 1.20);
    if (u.opts.x == 5u) { colour = vec3<f32>(0.95, 0.30, 0.17); }
    else if (u.opts.x == 6u) { colour = vec3<f32>(0.42, 0.46, 0.51); }
    else if (u.opts.x == 4u) { colour = vec3<f32>(0.012, 0.015, 0.03); }
    else if (u.opts.x != 1u) { return clear; }
    return mix(clear, colour * (0.93 + 0.07 * hashed(vec2<i32>(c))), smoothstep(0.02, 0.10, up) * 0.92);
}

fn light_dir(k: u32) -> vec4<f32> { return select(u.l0d, u.l1d, k == 1u); }
fn light_rad(k: u32) -> vec3<f32> { return select(u.l0r, u.l1r, k == 1u).xyz; }
fn solid_angle(cmax: f32) -> f32 { return TAU * (1.0 - cmax); }

// Light arriving straight from the lights at a matte point, `times` so much of it.
fn direct(n: vec3<f32>, times: vec3<f32>) {
    for (var k = 0u; k < u.opts.w; k++) {
        let l = light_dir(k);
        let d = cone_dir(l.xyz, l.w);
        let c = dot(d, n);
        if (c > 0.0) { send(d, 0.0, times * light_rad(k) * solid_angle(l.w) * c / PI); }
    }
}

// The share of the lights that a point on the floor sees, for shadows on a transparent background. (The soft dome
// shades too: a few rays upward.)
fn lit_share() {
    var all = 0.0;
    for (var k = 0u; k < u.opts.w; k++) { all += length(light_rad(k)) * solid_angle(light_dir(k).w); }
    for (var k = 0u; k < u.opts.w; k++) {
        let l = light_dir(k);
        send(cone_dir(l.xyz, l.w), 0.0, vec3<f32>(0.7 * length(light_rad(k)) * solid_angle(l.w) / max(all, 1e-9)));
    }
    for (var k = 0u; k < 2u; k++) { send(cosine_dir(UP), 0.0, vec3<f32>(select(0.5, 0.15, all > 0.0))); }
}

fn light_hit(d: vec3<f32>) -> vec3<f32> {
    var s = vec3<f32>(0.0);
    for (var k = 0u; k < u.opts.w; k++) {
        let l = light_dir(k);
        if (dot(d, l.xyz) >= l.w) { s += light_rad(k); }
    }
    return s;
}

// The endless plate (env.rs Ground::hit, the same test): studs (radius 6, 4 high) or pin
// holes (radius 6, 16 deep) every 20 LDU. x = distance (< 0: none), yzw = normal; shade out.
var<private> ground_shade: f32;

fn cell(x: f32, z: f32) -> vec2<f32> {
    return vec2<f32>(u.ground.y + round((x - u.ground.y) / 20.0) * 20.0, u.ground.z + round((z - u.ground.z) / 20.0) * 20.0);
}

// The ray's crossings of the upright circle (radius 6) round c: (enter, leave); x > y: none.
fn circle(o: vec3<f32>, d: vec3<f32>, c: vec2<f32>) -> vec2<f32> {
    let p = o.xz - c;
    let a = dot(d.xz, d.xz);
    if (a < 1e-12) {
        if (dot(p, p) < 36.0) { return vec2<f32>(-1e30, 1e30); }
        return vec2<f32>(1.0, 0.0);
    }
    let b = dot(p, d.xz);
    let disc = b * b - a * (dot(p, p) - 36.0);
    if (disc < 0.0) { return vec2<f32>(1.0, 0.0); }
    let q = sqrt(disc);
    return vec2<f32>((-b - q) / a, (-b + q) / a);
}

fn ground_hit(o: vec3<f32>, d: vec3<f32>, tmax: f32) -> vec4<f32> {
    let none = vec4<f32>(-1.0, 0.0, 0.0, 0.0);
    let y = u.ground.x;
    ground_shade = 1.0;
    if (u.extra.y == 2u) {
        var c = cell(o.x, o.z);
        let inside = o.y > y - 1e-3 && o.y < y + 16.0 && dot(o.xz - c, o.xz - c) < 36.0;
        var t0 = 0.0;
        if (!inside) {
            if (d.y <= 1e-6 || o.y >= y) { return none; }
            let t = (y - o.y) / d.y;
            if (t <= 1e-3 || t >= tmax) { return none; }
            let p = o + d * t;
            c = cell(p.x, p.z);
            if (dot(p.xz - c, p.xz - c) >= 36.0) { return vec4<f32>(t, UP); }
            t0 = t;
        }
        let cr = circle(o, d, c);
        let leave = select(1e30, cr.y, cr.x <= cr.y);
        let fl = select(1e30, (y + 16.0 - o.y) / d.y, d.y > 1e-6);
        if (fl <= leave && fl > max(t0, 1e-3) && fl < tmax) { ground_shade = 0.08; return vec4<f32>(fl, UP); }
        if (leave > max(t0, 1e-3) && leave < tmax) {
            let p = o + d * leave;
            if (p.y > y && p.y < y + 16.0) {
                ground_shade = 0.25 + 0.5 * (y + 16.0 - p.y) / 16.0;
                let r = vec3<f32>(c.x - p.x, 0.0, c.y - p.z);
                return vec4<f32>(leave, select(UP, normalize(r), dot(r, r) > 1e-8));
            }
        }
        return none;
    }
    let top = y - 4.0;
    var plate = -1.0;
    if (d.y > 1e-6 && o.y < y) {
        let t = (y - o.y) / d.y;
        if (t > 1e-3 && t < tmax) { plate = t; }
    }
    var ta = 0.0;
    var tb = 1e30;
    if (abs(d.y) < 1e-6) {
        if (!(o.y > top && o.y < y)) { return none; }
    } else {
        let t1 = (top - o.y) / d.y;
        let t2 = (y - o.y) / d.y;
        ta = max(min(t1, t2), 1e-3);
        tb = min(max(t1, t2), tmax);
    }
    if (ta < tb) {
        let p = o + d * ta;
        var c = cell(p.x, p.z);
        let s = vec2<f32>(select(-20.0, 20.0, d.x > 0.0), select(-20.0, 20.0, d.z > 0.0));
        for (var k = 0; k < 48; k++) {
            let cr = circle(o, d, c);
            if (cr.x <= cr.y) {
                if (d.y > 1e-6 && o.y < top) {
                    let t = (top - o.y) / d.y;
                    let q = o + d * t;
                    if (t > 1e-3 && t < tmax && dot(q.xz - c, q.xz - c) < 36.0) { return vec4<f32>(t, UP); }
                }
                if (cr.x > 1e-3 && cr.x < tmax) {
                    let q = o + d * cr.x;
                    if (q.y > top && q.y < y) {
                        let r = vec3<f32>(q.x - c.x, 0.0, q.z - c.y);
                        return vec4<f32>(cr.x, select(UP, normalize(r), dot(r, r) > 1e-8));
                    }
                }
            }
            let ex = select(1e30, (c.x + s.x * 0.5 - o.x) / d.x, abs(d.x) > 1e-9);
            let ez = select(1e30, (c.y + s.y * 0.5 - o.z) / d.z, abs(d.z) > 1e-9);
            if (min(ex, ez) > tb) { break; }
            if (ex < ez) { c.x += s.x; } else { c.y += s.y; }
        }
    }
    if (plate > 0.0) { return vec4<f32>(plate, UP); }
    return none;
}

// The sun or moon seen in the sky: its disc and a soft glow round it (pathtrace.rs sky_light).
fn sky_light(d: vec3<f32>) -> vec3<f32> {
    var glow = 0.0;
    if (u.opts.x == 1u || u.opts.x == 5u) { glow = 0.5; } else if (u.opts.x == 4u) { glow = 0.08; } else { return vec3<f32>(0.0); }
    var s = vec3<f32>(0.0);
    for (var k = 0u; k < u.opts.w; k++) {
        let l = light_dir(k);
        let rad = light_rad(k);
        let c = dot(d, l.xyz);
        let tint = rad / max(max(max(rad.x, rad.y), rad.z), 1e-6);
        if (c >= l.w) { s += rad; } else { s += tint * glow * (pow(max(c, 0.0), 400.0) + 0.15 * pow(max(c, 0.0), 16.0)); }
    }
    return s;
}

struct Surf { p: vec3<f32>, n: vec3<f32>, albedo: vec3<f32>, emit: vec3<f32>, gain: f32, kind: u32, rough: f32, f0: f32, floor: bool, ok: bool, tri: u32 };

// What a ray meets first (kind 0); of one to a light (1) or to a lit face (2) only whether anything stops it before `far`,
// and `way`.
fn intersect(o: vec3<f32>, d: vec3<f32>, far: f32, kind: u32) -> Surf {
    var s: Surf;
    s.ok = false;
    var tmax = far;
    var floor_t = -1.0;
    if (kind == 0u && u.opts.z == 1u && abs(d.y) > 1e-6) {
        let t = (u.bg.w - o.y) / d.y;
        if (t > 1e-3) { floor_t = t; tmax = t; }
    }
    var g = vec4<f32>(-1.0, 0.0, 0.0, 0.0);
    if (kind != 1u && u.extra.y != 0u) {
        g = ground_hit(o, d, tmax);
        if (g.x > 0.0) { tmax = g.x; }
    }
    // (the lowest plates lie as high as the floor, and are what is seen there)
    var plates = false;
    if (u.plates.x > 0u) {
        plates = plates_hit(o, d, select(tmax, tmax * 1.00001 + 0.01, kind == 0u));
        if (plates) { tmax = met_t; }
    }
    way = vec3<f32>(1.0);
    if (kind != 0u && (plates || g.x > 0.0)) {
        s.ok = true;
        return s;
    }
    let h = hit(o, d, tmax, kind);
    if (kind != 0u) {
        s.ok = h.ok;
        return s;
    }
    if (h.ok) {
        let tr = tris[h.i];
        var n = normal_at(tr, h.u, h.v);
        if (dot(n, d) > 0.0) { n = -n; }
        let m = mats[bitcast<u32>(tr.v0.w)];
        s.p = o + d * h.t;
        s.n = n;
        s.albedo = m.a.xyz;
        s.emit = m.e.xyz;
        s.gain = m.e.w;
        s.kind = u32(m.a.w);
        s.rough = m.p.x;
        s.f0 = m.p.y;
        s.floor = false;
        s.ok = true;
        s.tri = h.i;
        return s;
    }
    if (plates) {
        s.p = o + d * met_t;
        s.n = met_n;
        s.albedo = plates_colour();
        s.emit = vec3<f32>(0.0);
        s.kind = 0u;
        s.rough = u.plates_look.x;
        s.f0 = u.plates_look.y;
        s.floor = false;
        s.ok = true;
        return s;
    }
    if (g.x > 0.0) {
        s.p = o + d * g.x;
        s.n = g.yzw;
        s.albedo = u.ground_c.xyz * ground_shade;
        s.emit = vec3<f32>(0.0);
        s.kind = 0u;
        s.rough = 0.5;
        s.f0 = 0.03;
        s.floor = false;
        s.ok = true;
        return s;
    }
    if (floor_t > 0.0) {
        s.p = o + d * floor_t;
        s.n = UP;
        s.albedo = vec3<f32>(0.8);
        s.emit = vec3<f32>(0.0);
        s.kind = 3u;
        s.rough = 1.0;
        s.f0 = 0.0;
        s.floor = true;
        s.ok = true;
    }
    return s;
}

// How many times its light a lit face counts for a ray from the matte point p (as in pathtrace.rs).
fn cast_times(s: Surf, p: vec3<f32>, d: vec3<f32>, cos_p: f32) -> f32 {
    if (u.extra.z == 0u) { return s.gain; }
    let t = tris[s.tri];
    let facing = abs(dot(normalize(cross(t.v1.xyz - t.v0.xyz, t.v2.xyz - t.v0.xyz)), d));
    let way = s.p - p;
    let off = t.v0.xyz - u.heart.xyz;
    let near = 1.0 / (1.0 + dot(off, off) * u.heart.w);
    let aimed_p = s.gain * (s.emit.x + s.emit.y + s.emit.z) * near / lamps[u.extra.z - 1u].y * dot(way, way) / max(facing, 1e-9);
    let chance = cos_p / PI;
    return s.gain * chance / (chance + aimed_p);
}

// Light from the lit faces at a matte point: one ray to a spot on one of them (as in pathtrace.rs).
fn aimed(p: vec3<f32>, n: vec3<f32>, times: vec3<f32>) {
    if (u.extra.z == 0u) { return; }
    let x = rnd() * lamps[u.extra.z - 1u].y;
    var lo = 0u;
    var hi = u.extra.z - 1u;
    while (lo < hi) {
        let mid = (lo + hi) / 2u;
        if (lamps[mid].y <= x) { lo = mid + 1u; } else { hi = mid; }
    }
    var s: Surf;
    s.tri = bitcast<u32>(lamps[lo].x);
    let t = tris[s.tri];
    let a = sqrt(rnd());
    let b = rnd();
    s.p = t.v0.xyz * (1.0 - a) + t.v1.xyz * (a * (1.0 - b)) + t.v2.xyz * (a * b);
    let d = normalize(s.p - p);
    let cos_p = dot(d, n);
    // Just short of the light's own face.
    let far = distance(p, s.p) * 0.9999 - 0.01;
    let under = u.opts.z == 1u && (p.y < u.bg.w) != (s.p.y < u.bg.w);
    if (!(cos_p > 0.0) || under) { return; }
    let e = mats[bitcast<u32>(t.v0.w)].e;
    s.emit = e.xyz;
    s.gain = e.w;
    send(d, max(far, 1e-6), times * s.emit * (0.3 + 0.7 * abs(dot(normal_at(t, a * (1.0 - b), a * b), d))) * cast_times(s, p, d, cos_p));
}

// Radiance and alpha along a camera ray; writes the first surface's colour and normal on pass 0.
fn trace(o_in: vec3<f32>, d_in: vec3<f32>, idx: u32) -> vec4<f32> {
    var d = d_in;
    var o = o_in;
    var s: Surf;
    var radiance = vec3<f32>(0.0);
    var through = vec3<f32>(1.0);
    var specular = true;
    // The ray comes from a matte surface, straight or through clear walls: from where, and the cosine
    // it left at.
    var matte = false;
    var from_p = vec3<f32>(0.0);
    var from_cos = 0.0;
    var alive = true;
    // Ambient occlusion (as in pathtrace.rs): 0 before the first matte surface, 1 until its ray meets something.
    var corner = select(2u, 0u, u.plates_look.w > 0.0);
    var before = vec3<f32>(0.0);
    // The rays that wait tell how much light the floor gets, and that is all there is to know.
    var sharing = false;
    waits = 0u;
    let most = max(u.size.w, 1u);
    var next = 0u;
    // One ray each time round, whatever it is for, and all are sent from here: all that a ray may meet is built in anew
    // wherever one is sent, and with six such places the card took long to get ready, or made nothing of it.
    for (var turn = 0u; turn < most * 5u; turn++) {
        let shadow = waits > 0u;
        if (!shadow && (sharing || !alive || next >= most)) { break; }
        var ro = o;
        var rd = d;
        var far = 1e30;
        var kind = 0u;
        if (shadow) {
            waits -= 1u;
            rd = wait_d[waits];
            let face = wait_far[waits] > 0.0;
            kind = select(1u, 2u, face);
            far = select(1e30, wait_far[waits], face);
            ro = wait_o + wait_n * select(0.02, 0.0, face);
        }
        let met = intersect(ro, rd, far, kind);
        if (shadow) {
            if (!met.ok) { radiance += wait_c[waits] * way; }
            continue;
        }
        s = met;
        if (corner == 1u) {
            corner = 2u;
            let near = 1.0 - pow(distance(s.p, o) / u.ground.w, 2.0);
            if (s.ok && near > 0.0 && dot(s.emit, vec3<f32>(1.0)) == 0.0 && s.kind != 1u) {
                let left = 1.0 - u.plates_look.w * near;
                radiance = before + (radiance - before) * left;
                through *= left;
            }
        }
        let bounce = next;
        next += 1u;
        if (bounce == 0u) {
            if (!s.ok) {
                var c = vec3<f32>(0.0);
                var a = 1.0;
                if (u.opts.y == 0u) {
                    c = cloudy(d, true) * select(1.0, 2.2, u.opts.x == 0u) + sky_light(d);
                    c = min(c, vec3<f32>(1.2));
                } else if (u.opts.y == 1u) {
                    c = u.bg.xyz;
                } else {
                    a = 0.0;
                }
                if (u.size.z == 0u) { albedo_out[idx] = vec4<f32>(c, 0.0); normal_out[idx] = vec4<f32>(0.0); }
                return vec4<f32>(c, a);
            }
            if (s.floor && u.opts.y != 0u) {
                if (u.size.z == 0u) { albedo_out[idx] = vec4<f32>(0.0); normal_out[idx] = vec4<f32>(UP, 0.0); }
                wait_o = s.p;
                wait_n = UP;
                lit_share();
                sharing = true;
                continue;
            }
            if (u.size.z == 0u) { albedo_out[idx] = vec4<f32>(s.albedo, 0.0); normal_out[idx] = vec4<f32>(s.n, 0.0); }
        }
        if (!s.ok) {
            if (specular) { radiance += through * (cloudy(d, false) + light_hit(d)); } else { radiance += through * environment(d); }
            break;
        }
        let cos_i = max(dot(-d, s.n), 0.0);
        // Glowing surfaces add their light (a little brighter face-on) over their own shading.
        // A lit spot falls `gain` times (Material::cast) on the matte surfaces around it.
        var times = 1.0;
        if (matte && s.gain > 0.0) { times = cast_times(s, from_p, d, from_cos); }
        radiance += through * s.emit * (0.3 + 0.7 * cos_i) * times;
        if (s.kind == 2u) {
            through *= s.albedo + (vec3<f32>(1.0) - s.albedo) * pow(1.0 - cos_i, 5.0);
            d = glossy(d, s.n, s.rough);
            o = s.p + s.n * 0.02;
            specular = s.rough < 0.1;
            matte = false;
        } else if (s.kind == 1u) {
            let f = schlick(0.05, cos_i);
            if (rnd() < f) {
                d = glossy(d, s.n, s.rough * 0.5);
                o = s.p + s.n * 0.02;
                matte = false;
            } else {
                if (s.rough > 0.0) {
                    d = normalize(d + vec3<f32>(rnd() - 0.5, rnd() - 0.5, rnd() - 0.5) * s.rough);
                }
                o = s.p - s.n * 0.02;
                through *= pow(s.albedo, vec3<f32>(0.5));
            }
            specular = true;
        } else {
            // Rubber (kind 3) is matte: no shine at any angle.
            let f = select(schlick(s.f0, cos_i), 0.0, s.kind == 3u);
            if (rnd() < f) {
                d = glossy(d, s.n, s.rough);
                o = s.p + s.n * 0.02;
                specular = s.rough < 0.1;
                matte = false;
            } else {
                if (corner == 0u) {
                    corner = 1u;
                    before = radiance;
                }
                through *= s.albedo;
                o = s.p + s.n * 0.02;
                wait_o = o;
                wait_n = s.n;
                direct(s.n, through);
                d = cosine_dir(s.n);
                aimed(o, s.n, through);
                specular = false;
                matte = true;
                from_p = o;
                from_cos = max(dot(d, s.n), 0.0);
            }
        }
        if (bounce > 2u) {
            let q = clamp(max(max(through.x, through.y), through.z), 0.05, 0.95);
            if (rnd() > q) {
                alive = false;
                continue;
            }
            through /= q;
        }
    }
    if (sharing) {
        if (u.opts.y == 2u) { return vec4<f32>(0.0, 0.0, 0.0, clamp(1.0 - radiance.x, 0.0, 1.0) * 0.75); }
        return vec4<f32>(u.bg.xyz * (0.35 + 0.65 * radiance.x), 1.0);
    }
    return vec4<f32>(radiance, 1.0);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let w = u.size.x;
    let h = u.size.y;
    if (gid.x >= w || gid.y >= h) { return; }
    let idx = gid.y * w + gid.x;
    seed = (idx + 1u) * 2654435761u ^ (u.size.z + 1u) * 2246822519u;
    rnd();
    rnd();
    let ndc = vec2<f32>((f32(gid.x) + rnd()) / f32(w) * 2.0 - 1.0, 1.0 - (f32(gid.y) + rnd()) / f32(h) * 2.0);
    let a = u.inv_vp * vec4<f32>(ndc, 0.0, 1.0);
    let b = u.inv_vp * vec4<f32>(ndc, 1.0, 1.0);
    var o = a.xyz / a.w;
    var d = normalize(b.xyz / b.w - o);
    let lens = u.view_dir.w;
    if (lens > 0.0 && u.lens_b.w < 0.5) {
        let fp = o + d * (u.lens_t.w / max(dot(d, u.view_dir.xyz), 1e-3));
        let ra = sqrt(rnd()) * lens;
        let an = rnd() * TAU;
        o += u.lens_t.xyz * ra * cos(an) + u.lens_b.xyz * ra * sin(an);
        d = normalize(fp - o);
    }
    var c = trace(o, d, idx);
    if (any(c.xyz != c.xyz)) { c = vec4<f32>(0.0, 0.0, 0.0, c.w); }
    acc[idx] += vec4<f32>(min(c.xyz, vec3<f32>(40.0)), c.w);
}
