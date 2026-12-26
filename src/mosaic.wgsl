// The plates and tiles on the floor (`Mosaic`), and once more darker for where a shadow lies on them.
@group(1) @binding(0) var cells: texture_2d<f32>;
@group(1) @binding(1) var small: texture_2d<f32>;
@group(1) @binding(2) var soft: sampler;
struct MOut { @builtin(position) p: vec4<f32>, @location(0) at: vec3<f32>, @location(1) own: vec3<f32> };
fn laid(v: VIn) -> MOut {
    var o: MOut;
    o.at = (u.at * vec4<f32>(v.pos, 1.0)).xyz;
    o.p = u.view * vec4<f32>(o.at, 1.0);
    // (the place in cells)
    o.own = v.nrm;
    return o;
}
@vertex fn vs_mosaic(v: VIn) -> MOut { return laid(v); }
// (behind the marks of the shadows and before all else)
@vertex fn vs_shade(v: VIn) -> MOut {
    var o = laid(v);
    o.p.z = 1e-3 * o.p.w;
    return o;
}

struct Cell { c: vec4<f32>, stud: bool, left: bool, above: bool };
fn cell(i: vec2<i32>) -> Cell {
    var o: Cell;
    let size = vec2<i32>(textureDimensions(cells));
    if (any(i < vec2<i32>(0)) || any(i >= size)) { return o; }
    let t = textureLoad(cells, i, 0);
    let bits = u32(t.a * 255.0 + 0.5);
    o.c = vec4<f32>(t.rgb, f32(bits & 1u));
    o.stud = (bits & 2u) != 0u;
    o.left = (bits & 4u) != 0u;
    o.above = (bits & 8u) != 0u;
    return o;
}

// How a stud of the cell `i` changes the light at `p` (LDU from the corner of the first cell): seen along `see`.
fn studs(p: vec2<f32>, see: vec3<f32>, w: f32, k: f32) -> f32 {
    let r = 6.0;
    let high = 4.0;
    // (towards the light)
    var light = normalize(vec3<f32>(LIGHT));
    if (light.y > 0.0) { light = -light; }
    // Where the look passes the height of a stud's top, and what it meets on the way down.
    let top = p - see.xz * (high / max(see.y, 0.12));
    let it = vec2<i32>(floor(top / 20.0));
    let ib = vec2<i32>(floor(p / 20.0));
    let ct = (vec2<f32>(it) + 0.5) * 20.0;
    if (cell(it).stud) {
        let d = length(top - ct) - r;
        let on = 1.0 - smoothstep(-0.5 * w, 0.5 * w, d);
        if (on > 0.5) { return mix(k, mix(1.12, 0.72, smoothstep(r - 1.2, r, d + r) * 0.45), on); }
    }
    for (var n = 0; n < 2; n++) {
        let i = select(ib, it, n == 1);
        if (!cell(i).stud) { continue; }
        let c = (vec2<f32>(i) + 0.5) * 20.0;
        let way = top - p;
        let t = clamp(dot(c - p, way) / max(dot(way, way), 1e-4), 0.0, 1.0);
        let near = p + way * t - c;
        if (length(near) < r) {
            // Its side: the first point of it that is met.
            let b = dot(top - c, normalize(-way));
            let q = dot(top - c, top - c) - r * r;
            let hit = top - normalize(way) * (-b - sqrt(max(b * b - q, 0.0)));
            let s = normalize(hit - c);
            return 0.62 + 0.22 * dot(vec3<f32>(s.x, 0.0, s.y), vec3<f32>(light.x, 0.0, light.z));
        }
        // Its shadow on the plate.
        let to = p - light.xz * (high / light.y);
        let v = to - p;
        let g = clamp(dot(c - p, v) / max(dot(v, v), 1e-4), 0.0, 1.0);
        if (length(p + v * g - c) < r) { return k * 0.70; }
    }
    return k;
}

// The plates at `q` (in cells), where one sample covers `w` of a cell: the colour times how much is there, and that.
fn plates(q: vec2<f32>, w: f32, look: vec3<f32>) -> vec4<f32> {
    // Between two cells the colours meet over one point of the picture.
    let h = q - 0.5;
    let b = vec2<i32>(floor(h));
    let t = clamp((h - floor(h) - 0.5) / max(w, 1e-4) + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
    let c00 = cell(b).c; let c10 = cell(b + vec2<i32>(1, 0)).c; let c01 = cell(b + vec2<i32>(0, 1)).c; let c11 = cell(b + vec2<i32>(1, 1)).c;
    let sum = mix(mix(c00 * vec4<f32>(c00.aaa, 1.0), c10 * vec4<f32>(c10.aaa, 1.0), t.x), mix(c01 * vec4<f32>(c01.aaa, 1.0), c11 * vec4<f32>(c11.aaa, 1.0), t.x), t.y);
    let at = vec2<i32>(floor(q));
    let f = fract(q) * 20.0;
    let me = cell(at);
    // Seams between the pieces.
    var gap = 20.0;
    if (me.left) { gap = min(gap, f.x); }
    if (me.above) { gap = min(gap, f.y); }
    if (cell(at + vec2<i32>(1, 0)).left) { gap = min(gap, 20.0 - f.x); }
    if (cell(at + vec2<i32>(0, 1)).above) { gap = min(gap, 20.0 - f.y); }
    let wl = w * 20.0;
    let half = max(0.45, 0.5 * wl);
    var k = 1.0 - 0.42 * (1.0 - smoothstep(half - 0.5 * wl, half + 0.5 * wl, gap)) * min(1.0, 0.9 / max(wl, 0.001));
    // Studs, and as dark as they are on the whole where they are too small to be seen.
    let s = 1.0 - smoothstep(5.0, 11.0, wl);
    let all = select(k * 0.98, k * 0.92, me.stud);
    if (s > 0.0) { k = mix(all, studs(q * 20.0, look, wl, k), s); } else { k = all; }
    return vec4<f32>(sum.rgb * k, sum.a);
}

fn mosaic(i: MOut, dark: f32) -> vec4<f32> {
    let q = i.own.xy;
    let dx = dpdx(q);
    let dy = dpdy(q);
    let size = vec2<f32>(textureDimensions(cells));
    let far = textureSampleGrad(small, soft, q / size, dx / size, dy / size);
    var out = vec4<f32>(far.rgb / max(far.a, 0.004), far.a);
    // Seen from low down, a point of the picture is a long narrow strip of the floor: several samples along it keep
    // everything as sharp across it as it is wide.
    let along = select(dy, dx, dot(dx, dx) > dot(dy, dy));
    let long = length(along);
    let wide = abs(dx.x * dy.y - dx.y * dy.x) / max(long, 1e-6);
    let n = clamp(ceil(long / max(wide, 0.12)), 1.0, 8.0);
    let w = max(wide, long / n);
    let near = 1.0 - smoothstep(0.6, 1.2, w);
    if (near > 0.0) {
        // (its own frame may be turned: the look and the light are close enough to the plate's for a stud this low)
        let see = normalize(i.at - u.eye.xyz);
        let look = vec3<f32>(dot(see, u.at[0].xyz), see.y, dot(see, u.at[2].xyz));
        var sum = vec4<f32>(0.0);
        for (var k = 0.0; k < n; k += 1.0) { sum += plates(q + along * ((k + 0.5) / n - 0.5), w, look); }
        out = mix(out, vec4<f32>(sum.rgb / max(sum.a, 0.004 * n), sum.a / n), near);
    }
    if (out.a < 0.01) { discard; }
    return vec4<f32>(mix(out.rgb * dark, u.back.rgb, fade(i.at)), out.a);
}
@fragment fn fs_mosaic(i: MOut) -> @location(0) vec4<f32> { return mosaic(i, 1.0); }
@fragment fn fs_shade(i: MOut) -> @location(0) vec4<f32> { return mosaic(i, 0.62); }
