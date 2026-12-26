// What trace.wgsl needs for the ground of Play. Any other picture is made without it: it takes the card a while to
// get ready for this.

@group(0) @binding(8) var<storage, read> laid: array<u32>; // Play's plates: Plates::data

// Play's plates (plates.rs Plates::hit, the same walk): where a ray meets them, which way the face looks, its colour.
var<private> met_t: f32;
var<private> met_n: vec3<f32>;
// (and in their own frame: which cell, how high it is, the place, and what of it: its end across x (0), its top (1), its end
// across z (2) or its stud (3))
var<private> met_cell: vec2<i32>;
var<private> met_high: f32;
var<private> met_q: vec3<f32>;
var<private> met_what: u32;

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
    var begin = u.plates.x * u.plates.y;
    for (var l = 0u; l < level; l++) { begin += blocks(u.plates.x, l) * blocks(u.plates.y, l); }
    return f32(laid[begin + u32(z) * blocks(u.plates.x, level) + u32(x)]) * 8.0;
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
    met_cell = c;
    met_high = high;
    if (axis != 1u && o.y + d.y * t < high - 1e-3) {
        met_t = t;
        met_n = select(vec3<f32>(0.0, 0.0, -sign(d.z)), vec3<f32>(-sign(d.x), 0.0, 0.0), axis == 0u);
        met_q = o + d * t;
        met_what = axis;
        return true;
    }
    met_n = vec3<f32>(0.0, 1.0, 0.0);
    met_what = 3u;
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
    met_q = o + d * down;
    met_what = 1u;
    met_t = down;
    return true;
}

// The colour of what plates_hit met last. (Apart from it, as shadows need no colour.)
fn plates_colour() -> vec3<f32> {
    let c = met_cell;
    let me = plate_cell(c.x, c.y);
    let rgb = vec3<f32>(f32(me & 255u), f32((me >> 8u) & 255u), f32((me >> 16u) & 255u)) / 255.0;
    if (met_what == 3u) { return plate_linear(rgb); }
    if (met_what != 1u) { return plate_end(me, rgb, met_high, met_q, met_what); }
    let q = met_q.xz - vec2<f32>(c) * 20.0;
    let seam = ((me & 0x4000000u) != 0u && q.x < 0.4) || ((me & 0x8000000u) != 0u && q.y < 0.4)
        || ((plate_cell(c.x + 1, c.y) & 0x4000000u) != 0u && 20.0 - q.x < 0.4) || ((plate_cell(c.x, c.y + 1) & 0x8000000u) != 0u && 20.0 - q.y < 0.4);
    return plate_linear(rgb) * select(1.0, 0.35, seam);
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
