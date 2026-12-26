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
    opts: vec4<u32>,     // lighting (0 studio, 1 daylight, 2 dark, 3 absolute dark), background (0 surroundings, 1 colour, 2 transparent), floor, lights
    bg: vec4<f32>,       // background colour (linear); w = floor height
    l0d: vec4<f32>, l0r: vec4<f32>, l1d: vec4<f32>, l1r: vec4<f32>,
    extra: vec4<u32>,    // x = first material of the surroundings (they cast no shadows); y = endless plate (0 none, 1 studs, 2 pin holes); z = lit faces
    ground: vec4<f32>,   // the plate: top height, grid origin x, z
    ground_c: vec4<f32>, // its colour (linear)
    plates: vec4<u32>,   // Play's plates (plates.rs): cells in a row (0: none), rows, the highest cell
    plates_at: vec4<f32>, // how they are turned (cosine, sine), where the first cell begins (x, z)
    plates_look: vec4<f32>, // how rough they are and how much they shine
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var<storage, read> tris: array<Tri>;
@group(0) @binding(2) var<storage, read> nodes: array<Node>;
@group(0) @binding(3) var<storage, read> mats: array<Mat>;
@group(0) @binding(4) var<storage, read_write> acc: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> albedo_out: array<vec4<f32>>;
@group(0) @binding(6) var<storage, read_write> normal_out: array<vec4<f32>>;
@group(0) @binding(7) var<storage, read> lamps: array<vec4<f32>>; // lit faces: number, running sum of area times light
@group(0) @binding(8) var<storage, read> laid: array<u32>; // Play's plates: Plates::data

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

fn blocked(o: vec3<f32>, d: vec3<f32>) -> bool {
    if (u.plates.x > 0u) {
        if (plates_hit(o, d, 1e30)) { return true; }
    }
    return hit(o, d, 1e30, 1u).ok;
}

// Play's plates (plates.rs Plates::hit, the same walk): where a ray meets them, which way the face looks, its colour.
var<private> met_t: f32;
var<private> met_n: vec3<f32>;
var<private> met_c: vec3<f32>;

fn blocks(cells: u32, level: u32) -> u32 {
    let side = 1u << (3u * level);
    return (cells + side - 1u) / side;
}

fn plate_cell(x: i32, z: i32) -> u32 {
    if (x < 0 || z < 0 || x >= i32(u.plates.x) || z >= i32(u.plates.y)) { return 0u; }
    return laid[u32(z) * u.plates.x + u32(x)];
}

fn plate_high(level: u32, x: i32, z: i32) -> f32 {
    if (u.plates.z == 0u) { return 0.0; }
    var from = u.plates.x * u.plates.y;
    for (var l = 0u; l < level; l++) { from += blocks(u.plates.x, l) * blocks(u.plates.y, l); }
    return f32(laid[from + u32(z) * blocks(u.plates.x, level) + u32(x)]) * 8.0;
}

fn plate_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}

fn plate_chance(a: f32, b: f32) -> f32 {
    var h = (bitcast<u32>(i32(a)) * 0x9E3779B1u) ^ (bitcast<u32>(i32(b)) * 0x85EBCA77u);
    h ^= h >> 15u;
    h *= 0x2C1B3C6Du;
    h ^= h >> 12u;
    return f32(h & 0xFFFFu) / 65535.0;
}

// The end of a step's plates.
fn plate_end(me: u32, rgb: vec3<f32>, high: f32, q: vec3<f32>, axis: u32) -> vec3<f32> {
    let along = select(q.x, q.z, axis == 0u) / 20.0;
    let up = q.y / 8.0;
    let layer = floor(up);
    let edge = (up - layer) * 8.0;
    var gap = min(edge, 8.0 - edge);
    var c = plate_linear(rgb);
    if (high - q.y <= 8.0) {
        if ((me & select(0x4000000u, 0x8000000u, axis == 0u)) != 0u) { gap = min(gap, (along - floor(along)) * 20.0); }
    } else {
        let shift = (along + 2.0 * (layer - 2.0 * floor(layer / 2.0))) / 4.0;
        let s = (shift - floor(shift)) * 80.0;
        gap = min(gap, min(s, 80.0 - s));
        switch (me >> 29u) {
            case 1u: { c = plate_linear(vec3<f32>(0.37, 0.24, 0.15)); }
            case 2u: { c = plate_linear(vec3<f32>(0.40, 0.41, 0.40)); }
            case 3u: { c = plate_linear(vec3<f32>(0.62, 0.56, 0.44)); }
            case 4u: { c = plate_linear(vec3<f32>(0.66, 0.70, 0.74)); }
            case 5u: { c = plate_linear(vec3<f32>(0.14, 0.14, 0.15)); }
            default: {}
        }
        c *= 0.88 + 0.24 * plate_chance(floor(shift), layer);
    }
    return c * select(1.0, 0.35, gap < 0.4);
}

// What a ray meets in one cell: the side of its step, its stud or its top.
fn plate_meet(c: vec2<i32>, high: f32, o: vec3<f32>, d: vec3<f32>, t: f32, leave: f32, axis: u32) -> bool {
    let me = plate_cell(c.x, c.y);
    if ((me & 0x1000000u) == 0u) { return false; }
    let rgb = vec3<f32>(f32(me & 255u), f32((me >> 8u) & 255u), f32((me >> 16u) & 255u)) / 255.0;
    if (axis != 1u && o.y + d.y * t < high - 1e-3) {
        met_t = t;
        met_n = select(vec3<f32>(0.0, 0.0, -sign(d.z)), vec3<f32>(-sign(d.x), 0.0, 0.0), axis == 0u);
        met_c = plate_end(me, rgb, high, o + d * t, axis);
        return true;
    }
    met_n = vec3<f32>(0.0, 1.0, 0.0);
    met_c = plate_linear(rgb);
    if ((me & 0x2000000u) != 0u) {
        let mid = (vec2<f32>(c) + 0.5) * 20.0;
        let p = o.xz - mid;
        let a = dot(d.xz, d.xz);
        let b = dot(p, d.xz);
        let e = dot(p, p) - 36.0;
        if (d.y < -1e-6) {
            let over = (high + 4.0 - o.y) / d.y;
            let q = p + d.xz * over;
            if (over > 1e-3 && dot(q, q) < 36.0) { met_t = over; return true; }
        }
        let disc = b * b - a * e;
        if (a > 1e-12 && disc > 0.0) {
            let into = (-b - sqrt(disc)) / a;
            let y = o.y + d.y * into;
            if (into > 1e-3 && y > high && y < high + 4.0) {
                let q = p + d.xz * into;
                met_t = into;
                met_n = normalize(vec3<f32>(q.x, 0.0, q.y));
                return true;
            }
        }
    }
    if (d.y > -1e-6) { return false; }
    let down = (high - o.y) / d.y;
    if (down < 1e-3 || down > leave + 0.02 + leave * 1e-5) { return false; }
    let q = (o + d * down).xz - vec2<f32>(c) * 20.0;
    let seam = ((me & 0x4000000u) != 0u && q.x < 0.4) || ((me & 0x8000000u) != 0u && q.y < 0.4)
        || ((plate_cell(c.x + 1, c.y) & 0x4000000u) != 0u && 20.0 - q.x < 0.4) || ((plate_cell(c.x, c.y + 1) & 0x8000000u) != 0u && 20.0 - q.y < 0.4);
    met_t = down;
    if (seam) { met_c *= 0.35; }
    return true;
}

fn plates_hit(o_in: vec3<f32>, d_in: vec3<f32>, tmax: f32) -> bool {
    let cs = u.plates_at.xy;
    let f = o_in - vec3<f32>(u.plates_at.z, 0.0, u.plates_at.w);
    let o = vec3<f32>(f.x * cs.x + f.z * cs.y, -f.y, f.z * cs.x - f.x * cs.y);
    let d = vec3<f32>(d_in.x * cs.x + d_in.z * cs.y, -d_in.y, d_in.z * cs.x - d_in.x * cs.y);
    let size = vec3<f32>(f32(u.plates.x) * 20.0, f32(u.plates.z) * 8.0 + 4.0, f32(u.plates.y) * 20.0);
    var t = 1e-3;
    var end = tmax;
    var axis = 1u;
    for (var k = 0u; k < 3u; k++) {
        // (x, z, then y)
        let a = select(select(1u, 2u, k == 1u), 0u, k == 0u);
        if (abs(d[a]) < 1e-9) {
            if (o[a] < 0.0 || o[a] > size[a]) { return false; }
            continue;
        }
        let x = -o[a] / d[a];
        let y = (size[a] - o[a]) / d[a];
        if (min(x, y) > t) { t = min(x, y); axis = a; }
        end = min(end, max(x, y) + select(0.0, 0.01 + abs(max(x, y)) * 1e-5, a == 1u));
    }
    if (t >= end) { return false; }
    let top = select(0u, 3u, u.plates.z > 0u);
    var level = top;
    let most = vec2<i32>(u.plates.xy);
    var c = clamp(vec2<i32>(floor((o.xz + d.xz * t) / 20.0)), vec2<i32>(0), most - 1);
    for (var n = 0; n < 512; n++) {
        let shift = 3u * level;
        let side = 1i << shift;
        let b = vec2<i32>(c.x >> shift, c.y >> shift);
        var ex = 1e30;
        var ez = 1e30;
        if (abs(d.x) >= 1e-9) { ex = (f32((b.x + select(0, 1, d.x > 0.0)) * side) * 20.0 - o.x) / d.x; }
        if (abs(d.z) >= 1e-9) { ez = (f32((b.y + select(0, 1, d.z > 0.0)) * side) * 20.0 - o.z) / d.z; }
        let leave = min(min(ex, ez), end);
        let high = plate_high(level, b.x, b.y);
        if (min(o.y + d.y * t, o.y + d.y * leave) <= high + 4.0) {
            if (level > 0u) { level -= 1u; continue; }
            if (plate_meet(c, high, o, d, t, leave, axis)) {
                let m = met_n;
                met_n = vec3<f32>(m.x * cs.x - m.z * cs.y, -m.y, m.x * cs.y + m.z * cs.x);
                return met_t < tmax;
            }
        }
        if (leave >= end) { return false; }
        t = leave;
        let low = b * side;
        if (ez < ex) {
            c.y = select(low.y - 1, low.y + side, d.z > 0.0);
            c.x = clamp(i32(floor((o.x + d.x * t) / 20.0)), low.x, low.x + side - 1);
            axis = 2u;
        } else {
            c.x = select(low.x - 1, low.x + side, d.x > 0.0);
            c.y = clamp(i32(floor((o.z + d.z * t) / 20.0)), low.y, low.y + side - 1);
            axis = 0u;
        }
        if (any(c < vec2<i32>(0)) || any(c >= most)) { return false; }
        level = min(level + 1u, top);
    }
    return false;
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
        return vec3<f32>(0.004, 0.008, 0.026) * (1.0 - h) + vec3<f32>(0.022, 0.032, 0.06) * h + vec3<f32>(star(d));
    }
    if (u.opts.x == 3u) { return vec3<f32>(0.0); }
    return vec3<f32>(0.035) + vec3<f32>(0.05 * max(up, 0.0));
}

fn light_dir(k: u32) -> vec4<f32> { return select(u.l0d, u.l1d, k == 1u); }
fn light_rad(k: u32) -> vec3<f32> { return select(u.l0r, u.l1r, k == 1u).xyz; }
fn solid_angle(cmax: f32) -> f32 { return TAU * (1.0 - cmax); }

fn direct(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    for (var k = 0u; k < u.opts.w; k++) {
        let l = light_dir(k);
        let d = cone_dir(l.xyz, l.w);
        let c = dot(d, n);
        if (c <= 0.0 || blocked(p + n * 0.02, d)) { continue; }
        sum += light_rad(k) * solid_angle(l.w) * c / PI;
    }
    return sum;
}

fn lit_share(p: vec3<f32>) -> f32 {
    var seen = 0.0;
    var all = 0.0;
    for (var k = 0u; k < u.opts.w; k++) {
        let l = light_dir(k);
        let w = length(light_rad(k)) * solid_angle(l.w);
        all += w;
        if (!blocked(p + UP * 0.02, cone_dir(l.xyz, l.w))) { seen += w; }
    }
    var sky = 0.0;
    for (var k = 0u; k < 2u; k++) {
        if (!blocked(p + UP * 0.02, cosine_dir(UP))) { sky += 0.5; }
    }
    if (all > 0.0) { return 0.7 * seen / all + 0.3 * sky; }
    return sky;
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
    if (u.opts.x == 1u) { glow = 0.5; } else if (u.opts.x == 4u) { glow = 0.08; } else { return vec3<f32>(0.0); }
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

fn intersect(o: vec3<f32>, d: vec3<f32>) -> Surf {
    var s: Surf;
    s.ok = false;
    var tmax = 1e30;
    var floor_t = -1.0;
    if (u.opts.z == 1u && abs(d.y) > 1e-6) {
        let t = (u.bg.w - o.y) / d.y;
        if (t > 1e-3) { floor_t = t; tmax = t; }
    }
    var g = vec4<f32>(-1.0, 0.0, 0.0, 0.0);
    if (u.extra.y != 0u) {
        g = ground_hit(o, d, tmax);
        if (g.x > 0.0) { tmax = g.x; }
    }
    // (the lowest plates lie as high as the floor, and are what is seen there)
    var plates = false;
    if (u.plates.x > 0u) {
        plates = plates_hit(o, d, tmax * 1.00001 + 0.01);
        if (plates) { tmax = met_t; }
    }
    let h = hit(o, d, tmax, 0u);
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
        s.albedo = met_c;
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
    let aimed_p = s.gain * (s.emit.x + s.emit.y + s.emit.z) / lamps[u.extra.z - 1u].y * dot(way, way) / max(facing, 1e-9);
    let chance = cos_p / PI;
    return s.gain * chance / (chance + aimed_p);
}

// Light from the lit faces at a matte point: one ray to a spot on one of them (as in pathtrace.rs).
fn aimed(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    if (u.extra.z == 0u) { return vec3<f32>(0.0); }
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
    if (!(cos_p > 0.0) || under) { return vec3<f32>(0.0); }
    if (u.extra.y != 0u) {
        if (ground_hit(p, d, far).x > 0.0) { return vec3<f32>(0.0); }
    }
    if (u.plates.x > 0u) {
        if (plates_hit(p, d, far)) { return vec3<f32>(0.0); }
    }
    way = vec3<f32>(1.0);
    if (hit(p, d, far, 2u).ok) { return vec3<f32>(0.0); }
    let e = mats[bitcast<u32>(t.v0.w)].e;
    s.emit = e.xyz;
    s.gain = e.w;
    return way * s.emit * (0.3 + 0.7 * abs(dot(normal_at(t, a * (1.0 - b), a * b), d))) * cast_times(s, p, d, cos_p);
}

// Radiance and alpha along a camera ray; writes the first surface's colour and normal on pass 0.
fn trace(o_in: vec3<f32>, d_in: vec3<f32>, idx: u32) -> vec4<f32> {
    var d = d_in;
    var o = o_in;
    var s = intersect(o, d);
    if (!s.ok) {
        var c = vec3<f32>(0.0);
        var a = 1.0;
        if (u.opts.y == 0u) {
            c = environment(d) * select(1.0, 2.2, u.opts.x == 0u) + sky_light(d);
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
        let shade = lit_share(s.p);
        if (u.size.z == 0u) { albedo_out[idx] = vec4<f32>(0.0); normal_out[idx] = vec4<f32>(UP, 0.0); }
        if (u.opts.y == 2u) { return vec4<f32>(0.0, 0.0, 0.0, clamp(1.0 - shade, 0.0, 1.0) * 0.75); }
        return vec4<f32>(u.bg.xyz * (0.35 + 0.65 * shade), 1.0);
    }
    if (u.size.z == 0u) { albedo_out[idx] = vec4<f32>(s.albedo, 0.0); normal_out[idx] = vec4<f32>(s.n, 0.0); }
    var radiance = vec3<f32>(0.0);
    var through = vec3<f32>(1.0);
    var specular = true;
    // The ray comes from a matte surface, straight or through clear walls: from where, and the cosine
    // it left at.
    var matte = false;
    var from_p = vec3<f32>(0.0);
    var from_cos = 0.0;
    var alive = true;
    for (var bounce = 0u; bounce < max(u.size.w, 1u); bounce++) {
        if (!alive) { break; }
        if (!s.ok) {
            radiance += through * environment(d);
            if (specular) { radiance += through * light_hit(d); }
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
                through *= s.albedo;
                o = s.p + s.n * 0.02;
                radiance += through * direct(o, s.n);
                d = cosine_dir(s.n);
                radiance += through * aimed(o, s.n);
                specular = false;
                matte = true;
                from_p = o;
                from_cos = max(dot(d, s.n), 0.0);
            }
        }
        if (bounce > 2u) {
            let q = clamp(max(max(through.x, through.y), through.z), 0.05, 0.95);
            if (rnd() > q) { alive = false; break; }
            through /= q;
        }
        s = intersect(o, d);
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
