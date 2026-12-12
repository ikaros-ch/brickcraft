// BrickCraft's photo-real path tracer on the GPU: the same integrator as pathtrace.rs (one
// invocation per pixel, one sample per pass, added into `acc`). LDraw space: up is -Y.

struct Tri { v0: vec4<f32>, v1: vec4<f32>, v2: vec4<f32>, n0: vec4<f32>, n1: vec4<f32>, n2: vec4<f32> };
struct Node { lo: vec4<f32>, hi: vec4<f32> };
struct Mat { a: vec4<f32>, p: vec4<f32>, e: vec4<f32> };
struct U {
    inv_vp: mat4x4<f32>,
    view_dir: vec4<f32>, // xyz; w = lens radius
    lens_t: vec4<f32>,   // lens basis; w = focus distance
    lens_b: vec4<f32>,   // lens basis; w = 1 for orthographic
    size: vec4<u32>,     // width, height, pass, bounces
    opts: vec4<u32>,     // lighting (0 studio, 1 daylight, 2 dark), background (0 surroundings, 1 colour, 2 transparent), floor, lights
    bg: vec4<f32>,       // background colour (linear); w = floor height
    l0d: vec4<f32>, l0r: vec4<f32>, l1d: vec4<f32>, l1r: vec4<f32>,
    extra: vec4<u32>,    // x = first material of the surroundings (they cast no shadows)
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var<storage, read> tris: array<Tri>;
@group(0) @binding(2) var<storage, read> nodes: array<Node>;
@group(0) @binding(3) var<storage, read> mats: array<Mat>;
@group(0) @binding(4) var<storage, read_write> acc: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> albedo_out: array<vec4<f32>>;
@group(0) @binding(6) var<storage, read_write> normal_out: array<vec4<f32>>;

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

fn hit(o: vec3<f32>, d: vec3<f32>, tmax: f32, any: bool) -> Hit {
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
                if (any && bitcast<u32>(tr.v0.w) >= u.extra.x) { continue; }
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
                    h.t = dist;
                    h.i = k;
                    h.u = uu;
                    h.v = vv;
                    h.ok = true;
                    if (any) { return h; }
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
    return hit(o, d, 1e30, true).ok;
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

fn environment(d: vec3<f32>) -> vec3<f32> {
    let up = dot(d, UP);
    if (u.opts.x == 0u) {
        let t = clamp(up * 0.5 + 0.5, 0.0, 1.0);
        return vec3<f32>(0.22 + 0.33 * t * t);
    } else if (u.opts.x == 1u) {
        if (up < 0.0) { return vec3<f32>(0.32, 0.30, 0.27); }
        let h = pow(1.0 - up, 3.0);
        return vec3<f32>(0.25, 0.45, 0.95) * (1.0 - h) + vec3<f32>(0.85, 0.9, 1.0) * h;
    }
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

struct Surf { p: vec3<f32>, n: vec3<f32>, albedo: vec3<f32>, emit: vec3<f32>, kind: u32, rough: f32, f0: f32, floor: bool, ok: bool };

fn intersect(o: vec3<f32>, d: vec3<f32>) -> Surf {
    var s: Surf;
    s.ok = false;
    var tmax = 1e30;
    var floor_t = -1.0;
    if (u.opts.z == 1u && abs(d.y) > 1e-6) {
        let t = (u.bg.w - o.y) / d.y;
        if (t > 1e-3) { floor_t = t; tmax = t; }
    }
    let h = hit(o, d, tmax, false);
    if (h.ok) {
        let tr = tris[h.i];
        var n = normalize(tr.n0.xyz * (1.0 - h.u - h.v) + tr.n1.xyz * h.u + tr.n2.xyz * h.v);
        if (dot(n, d) > 0.0) { n = -n; }
        let m = mats[bitcast<u32>(tr.v0.w)];
        s.p = o + d * h.t;
        s.n = n;
        s.albedo = m.a.xyz;
        s.emit = m.e.xyz;
        s.kind = u32(m.a.w);
        s.rough = m.p.x;
        s.f0 = m.p.y;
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

// Radiance and alpha along a camera ray; writes the first surface's colour and normal on pass 0.
fn trace(o_in: vec3<f32>, d_in: vec3<f32>, idx: u32) -> vec4<f32> {
    var d = d_in;
    var o = o_in;
    var s = intersect(o, d);
    if (!s.ok) {
        var c = vec3<f32>(0.0);
        var a = 1.0;
        if (u.opts.y == 0u) {
            c = environment(d) * select(1.0, 2.2, u.opts.x == 0u);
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
        radiance += through * s.emit * (0.3 + 0.7 * cos_i);
        if (s.kind == 2u) {
            through *= s.albedo + (vec3<f32>(1.0) - s.albedo) * pow(1.0 - cos_i, 5.0);
            d = glossy(d, s.n, s.rough);
            o = s.p + s.n * 0.02;
            specular = s.rough < 0.1;
        } else if (s.kind == 1u) {
            let f = schlick(0.05, cos_i);
            if (rnd() < f) {
                d = glossy(d, s.n, s.rough * 0.5);
                o = s.p + s.n * 0.02;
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
            } else {
                through *= s.albedo;
                radiance += through * direct(s.p + s.n * 0.02, s.n);
                d = cosine_dir(s.n);
                o = s.p + s.n * 0.02;
                specular = false;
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
