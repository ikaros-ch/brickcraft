/* BrickCraft's web viewer: turns a part and the files it is made of into one mesh with smooth
   round faces and sharp corners. */
(function (root) {
'use strict';

var List = root.LDraw.List;
var CREASE = Math.cos(50 * Math.PI / 180);

/* All faces of `shape` and of what it uses, in the part's own coordinates.
   get(name, user) gives the shape of a file that `user` uses, or null. */
function flatten(shape, get) {
  var out = { pos: new List(Float32Array, 3072), tri: new List(Uint32Array, 3072), triCol: new List(Int32Array, 1024), line: new List(Uint32Array, 1024), lineCol: new List(Int32Array, 512) };
  function add(s, m, main, depth) {
    var p = s.pos, first = out.pos.n / 3, i, k, n;
    for (i = 0; i < p.length; i += 3) {
      var x = p[i], y = p[i + 1], z = p[i + 2];
      out.pos.push(m[0] + m[3] * x + m[4] * y + m[5] * z);
      out.pos.push(m[1] + m[6] * x + m[7] * y + m[8] * z);
      out.pos.push(m[2] + m[9] * x + m[10] * y + m[11] * z);
    }
    var a = s.quad, c = s.quadCol;
    for (i = 0, n = c.length; i < n; i++) {
      k = i * 4;
      out.tri.push(first + a[k]); out.tri.push(first + a[k + 1]); out.tri.push(first + a[k + 2]);
      out.tri.push(first + a[k]); out.tri.push(first + a[k + 2]); out.tri.push(first + a[k + 3]);
      var qc = c[i] === 16 ? main : c[i];
      out.triCol.push(qc); out.triCol.push(qc);
    }
    a = s.tri; c = s.triCol;
    for (i = 0, n = a.length; i < n; i++) out.tri.push(first + a[i]);
    for (i = 0, n = c.length; i < n; i++) out.triCol.push(c[i] === 16 ? main : c[i]);
    a = s.line; c = s.lineCol;
    for (i = 0, n = a.length; i < n; i++) out.line.push(first + a[i]);
    for (i = 0, n = c.length; i < n; i++) out.lineCol.push(c[i] === 16 ? main : c[i]);
    if (depth > 24) return;
    for (i = 0, n = s.ref.length / 2; i < n; i++) {
      var sub = get(s.names[s.ref[i * 2]], s);
      if (!sub) continue;
      var q = s.mat, o = i * 12, t = new Array(12);
      t[0] = m[0] + m[3] * q[o] + m[4] * q[o + 1] + m[5] * q[o + 2];
      t[1] = m[1] + m[6] * q[o] + m[7] * q[o + 1] + m[8] * q[o + 2];
      t[2] = m[2] + m[9] * q[o] + m[10] * q[o + 1] + m[11] * q[o + 2];
      for (var r = 0; r < 3; r++) for (k = 0; k < 3; k++) t[3 + r * 3 + k] = m[3 + r * 3] * q[o + 3 + k] + m[4 + r * 3] * q[o + 6 + k] + m[5 + r * 3] * q[o + 9 + k];
      var col = s.ref[i * 2 + 1];
      add(sub, t, col === 16 ? main : col, depth + 1);
    }
  }
  add(shape, [0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1], 16, 0);
  return { pos: out.pos.done(), tri: out.tri.done(), triCol: out.triCol.done(), line: out.line.done(), lineCol: out.lineCol.done() };
}

function size(n) { var s = 16; while (s < n * 2) s *= 2; return s; }

/* One number for all points that lie in the same small cell. */
function weld(pos, cell) {
  var n = pos.length / 3, cap = size(n), head = new Int32Array(cap).fill(-1), id = new Uint32Array(n), first = [], qx = new Int32Array(n), qy = new Int32Array(n), qz = new Int32Array(n), k = 1 / cell;
  for (var i = 0; i < n; i++) {
    // The cells are shifted a little, so that round numbers don't lie on their borders.
    var x = Math.floor(pos[i * 3] * k + 0.37), y = Math.floor(pos[i * 3 + 1] * k + 0.37), z = Math.floor(pos[i * 3 + 2] * k + 0.37);
    var h = (Math.imul(x, 73856093) ^ Math.imul(y, 19349663) ^ Math.imul(z, 83492791)) >>> 0;
    h = (h ^ h >>> 15) & cap - 1;
    for (;;) {
      var e = head[h];
      if (e < 0) { head[h] = first.length; qx[first.length] = x; qy[first.length] = y; qz[first.length] = z; id[i] = first.length; first.push(i); break; }
      if (qx[e] === x && qy[e] === y && qz[e] === z) { id[i] = e; break; }
      h = h + 1 & cap - 1;
    }
  }
  return { id: id, first: first };
}

/* The mesh the screen draws. rgba(code) gives a colour as [r, g, b, a]; colour 16 (the part's own) and
   24 (its edges) are marked with a = 0. most: how many faces are wanted at most. */
function build(shape, get, rgba, most) {
  var f = flatten(shape, get), cell = 0.03, w, tri, col, n, i, k;
  for (;;) {
    w = weld(f.pos, cell);
    // Faces that fold together vanish.
    n = 0;
    tri = new Uint32Array(f.tri.length); col = new Int32Array(f.triCol.length);
    for (i = 0; i < f.triCol.length; i++) {
      var a = w.id[f.tri[i * 3]], b = w.id[f.tri[i * 3 + 1]], c = w.id[f.tri[i * 3 + 2]];
      if (a === b || b === c || a === c) continue;
      tri[n * 3] = a; tri[n * 3 + 1] = b; tri[n * 3 + 2] = c; col[n++] = f.triCol[i];
    }
    if (!most || n <= most || cell > 2.5) break;
    // Too fine for a phone (a scanned circuit board): coarser, step by step.
    cell = cell < 0.2 ? 0.25 : cell * 1.5;
  }
  var np = w.first.length, P = new Float32Array(np * 3);
  for (i = 0; i < np; i++) for (k = 0; k < 3; k++) P[i * 3 + k] = f.pos[w.first[i] * 3 + k];

  // Edges: which faces meet there, and whether the part's file draws a line on it.
  var cap = size(n * 3 + f.lineCol.length), ea = new Int32Array(cap).fill(-1), eb = new Int32Array(cap), et = new Int32Array(cap).fill(-1), hard = new Uint8Array(cap);
  function edge(a, b) {
    if (a > b) { var t = a; a = b; b = t; }
    var h = (Math.imul(a, 73856093) ^ Math.imul(b, 19349663)) >>> 0;
    h = (h ^ h >>> 15) & cap - 1;
    while (ea[h] >= 0 && (ea[h] !== a || eb[h] !== b)) h = h + 1 & cap - 1;
    ea[h] = a; eb[h] = b;
    return h;
  }
  var lp = new List(Uint32Array, 256), lc = new List(Int32Array, 128);
  for (i = 0; i < f.lineCol.length; i++) {
    var p = w.id[f.line[i * 2]], q = w.id[f.line[i * 2 + 1]];
    if (p === q) continue;
    var e = edge(p, q);
    if (hard[e]) continue;
    hard[e] = 1;
    lp.push(p); lp.push(q); lc.push(f.lineCol[i]);
  }
  var N = new Float32Array(n * 3), parent = new Int32Array(n * 3);
  for (i = 0; i < parent.length; i++) parent[i] = i;
  function find(x) { while (parent[x] !== x) { parent[x] = parent[parent[x]]; x = parent[x]; } return x; }
  for (i = 0; i < n; i++) {
    var A = tri[i * 3] * 3, B = tri[i * 3 + 1] * 3, C = tri[i * 3 + 2] * 3;
    var ux = P[B] - P[A], uy = P[B + 1] - P[A + 1], uz = P[B + 2] - P[A + 2], vx = P[C] - P[A], vy = P[C + 1] - P[A + 1], vz = P[C + 2] - P[A + 2];
    N[i * 3] = uy * vz - uz * vy; N[i * 3 + 1] = uz * vx - ux * vz; N[i * 3 + 2] = ux * vy - uy * vx;
  }
  for (i = 0; i < n; i++) for (k = 0; k < 3; k++) {
    var c0 = i * 3 + k, c1 = i * 3 + (k + 1) % 3, h = edge(tri[c0], tri[c1]);
    if (hard[h]) continue;
    if (et[h] < 0) { et[h] = c0; continue; }
    var o0 = et[h], j = o0 / 3 | 0, o1 = j * 3 + (o0 % 3 + 1) % 3;
    var d = N[i * 3] * N[j * 3] + N[i * 3 + 1] * N[j * 3 + 1] + N[i * 3 + 2] * N[j * 3 + 2];
    var l = Math.hypot(N[i * 3], N[i * 3 + 1], N[i * 3 + 2]) * Math.hypot(N[j * 3], N[j * 3 + 1], N[j * 3 + 2]);
    if (Math.abs(d) < CREASE * l) continue;
    if (tri[o0] !== tri[c0]) { var s = o0; o0 = o1; o1 = s; }
    parent[find(c0)] = find(o0); parent[find(c1)] = find(o1);
  }
  // A smooth group's normal: the sum of its faces', turned the same way (files don't always agree).
  var S = new Float32Array(n * 9);
  for (i = 0; i < n * 3; i++) {
    var r = find(i) * 3, t = (i / 3 | 0) * 3;
    var g = S[r] * N[t] + S[r + 1] * N[t + 1] + S[r + 2] * N[t + 2] < 0 ? -1 : 1;
    S[r] += g * N[t]; S[r + 1] += g * N[t + 1]; S[r + 2] += g * N[t + 2];
  }
  var pos = new List(Float32Array, n * 3 + 3), nrm = new List(Int8Array, n * 4 + 4), cv = new List(Uint8Array, n * 4 + 4), idx = new Uint32Array(n * 3), at = 0;
  var made = new Map(), solid = 0, part, box = [1e9, 1e9, 1e9, -1e9, -1e9, -1e9];
  for (i = 0; i < np * 3; i++) { if (P[i] < box[i % 3]) box[i % 3] = P[i]; if (P[i] > box[3 + i % 3]) box[3 + i % 3] = P[i]; }
  // Fixed see-through colours (a door's glass) come last, to be drawn after everything solid.
  for (part = 0; part < 2; part++) {
    for (i = 0; i < n; i++) {
      var cc = col[i] === 16 || col[i] === 24 ? null : rgba(col[i]);
      if ((cc !== null && cc[3] < 255) !== (part === 1)) continue;
      for (k = 0; k < 3; k++) {
        var root0 = find(i * 3 + k), key = root0 * 4096 + (cc ? 1 + (col[i] % 4095 + 4095) % 4095 : 0), v = made.get(key);
        if (v === undefined) {
          v = pos.n / 3;
          made.set(key, v);
          var pt = tri[i * 3 + k] * 3, len = Math.hypot(S[root0 * 3], S[root0 * 3 + 1], S[root0 * 3 + 2]) || 1;
          pos.push(P[pt]); pos.push(P[pt + 1]); pos.push(P[pt + 2]);
          nrm.push(Math.round(S[root0 * 3] / len * 127)); nrm.push(Math.round(S[root0 * 3 + 1] / len * 127)); nrm.push(Math.round(S[root0 * 3 + 2] / len * 127)); nrm.push(0);
          if (cc) { cv.push(cc[0]); cv.push(cc[1]); cv.push(cc[2]); cv.push(Math.max(1, cc[3])); } else { cv.push(0); cv.push(0); cv.push(0); cv.push(0); }
        }
        idx[at++] = v;
      }
    }
    if (!part) solid = at;
  }
  var nl = lc.n, lpos = new Float32Array(nl * 6), lcol = new Uint8Array(nl * 8);
  for (i = 0; i < nl; i++) {
    var code = lc.a[i], x = code === 24 || code === 16 ? null : rgba(code);
    for (k = 0; k < 2; k++) {
      var from = lp.a[i * 2 + k] * 3;
      lpos[i * 6 + k * 3] = P[from]; lpos[i * 6 + k * 3 + 1] = P[from + 1]; lpos[i * 6 + k * 3 + 2] = P[from + 2];
      if (x) { lcol[i * 8 + k * 4] = x[0]; lcol[i * 8 + k * 4 + 1] = x[1]; lcol[i * 8 + k * 4 + 2] = x[2]; lcol[i * 8 + k * 4 + 3] = 255; }
    }
  }
  if (!np) box = [0, 0, 0, 0, 0, 0];
  return {
    pos: pos.done(), nrm: nrm.done(), col: cv.done(),
    idx: pos.n / 3 < 65536 ? new Uint16Array(idx.subarray(0, at)) : idx.slice(0, at),
    solid: solid, line: lpos, lineCol: lcol, box: box, faces: n
  };
}

/* What stands in for a part nobody has: a plain brick's box. */
function box() {
  var s = { desc: '', names: [], ref: [], mat: [], pos: new Float32Array([-10, 0, -10, 10, 0, -10, 10, 0, 10, -10, 0, 10, -10, 24, -10, 10, 24, -10, 10, 24, 10, -10, 24, 10]),
    quad: new Uint32Array([0, 1, 2, 3, 4, 5, 6, 7, 0, 1, 5, 4, 1, 2, 6, 5, 2, 3, 7, 6, 3, 0, 4, 7]), tri: new Uint32Array(0), line: new Uint32Array([0, 1, 1, 2, 2, 3, 3, 0, 4, 5, 5, 6, 6, 7, 7, 4, 0, 4, 1, 5, 2, 6, 3, 7]) };
  s.quadCol = new Int32Array(6).fill(16); s.triCol = new Int32Array(0); s.lineCol = new Int32Array(12).fill(24);
  return s;
}

root.Mesh = { build: build, box: box };
})(typeof self !== 'undefined' ? self : globalThis);
