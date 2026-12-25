/* BrickCraft's web viewer: reads LDraw parts, packed or as text, and makes meshes of them.
   Used by worker.js in the browser and by pack.mjs, which packs the parts library. */
(function (root) {
'use strict';

/* A shape as it is stored: its own faces and edges, and the other files it is made of.
   desc: text; names: files used; ref: for each use [name index, colour]; mat: 12 numbers for each use
   (x y z a b c d e f g h i, as in the file); pos: points; quad, tri, line: indices into the points;
   quadCol, triCol, lineCol: colour of each. */

var CR = 13, LF = 10, SPACE = 32, TAB = 9;

function lower(name) { return name.trim().replace(/\\/g, '/').toLowerCase(); }

function latin(bytes, from, to) {
  var s = '';
  for (var i = from; i < to; i += 8192) s += String.fromCharCode.apply(null, bytes.subarray(i, Math.min(to, i + 8192)));
  return s;
}

function text(bytes, from, to) {
  var part = bytes.subarray(from, to);
  try { return new TextDecoder('utf-8', { fatal: true }).decode(part); } catch (e) { return latin(bytes, from, to); }
}

/* Growing number lists, so that big files don't pass through millions of small arrays. */
function List(Type, size) { this.a = new Type(size || 64); this.n = 0; }
List.prototype.push = function (v) {
  if (this.n === this.a.length) { var b = new this.a.constructor(this.a.length * 2); b.set(this.a); this.a = b; }
  this.a[this.n++] = v;
};
List.prototype.done = function () { return this.a.slice(0, this.n); };

function colour(s) {
  if (s[0] === '0' && (s[1] === 'x' || s[1] === 'X')) return parseInt(s.slice(2), 16) || 0;
  if (s[0] === '#') return 0x2000000 | parseInt(s.slice(1), 16);
  return parseInt(s, 10) || 0;
}

var num = new Float64Array(16), at = 0;

/* The next number of a line, read straight from the bytes. */
function number(b, end) {
  while (at < end && (b[at] === SPACE || b[at] === TAB)) at++;
  var from = at, neg = false, v = 0, c = b[at];
  if (c === 45) { neg = true; at++; } else if (c === 43) at++;
  while (at < end && (c = b[at]) >= 48 && c <= 57) { v = v * 10 + c - 48; at++; }
  if (at < end && b[at] === 46) {
    at++;
    var k = 0.1;
    while (at < end && (c = b[at]) >= 48 && c <= 57) { v += (c - 48) * k; k *= 0.1; at++; }
  }
  if (at < end && b[at] !== SPACE && b[at] !== TAB) {
    while (at < end && b[at] !== SPACE && b[at] !== TAB) at++;
    v = parseFloat(latin(b, from, at));
    return v === v ? v : 0;
  }
  return neg ? -v : v;
}

function word(b, end) {
  while (at < end && (b[at] === SPACE || b[at] === TAB)) at++;
  var from = at;
  while (at < end && b[at] !== SPACE && b[at] !== TAB) at++;
  return latin(b, from, at);
}

/* A part file's text. */
function parse(b, from, to) {
  from = from || 0;
  if (to === undefined) to = b.length;
  if (b[from] === 0xEF && b[from + 1] === 0xBB) from += 3;
  var s = { desc: '', names: [], ref: [], mat: [] };
  var pos = new List(Float32Array), quad = new List(Uint32Array), tri = new List(Uint32Array), line = new List(Uint32Array);
  var qc = new List(Int32Array), tc = new List(Int32Array), lc = new List(Int32Array);
  var known = {}, seen = new Map(), named = false;
  function point(x, y, z) {
    // Equal points are kept once: what they are welded with needs the same number.
    var key = Math.round(x * 100) * 73856093 ^ Math.round(y * 100) * 19349663 ^ Math.round(z * 100) * 83492791;
    var k = seen.get(key);
    if (k !== undefined && pos.a[k * 3] === Math.fround(x) && pos.a[k * 3 + 1] === Math.fround(y) && pos.a[k * 3 + 2] === Math.fround(z)) return k;
    k = pos.n / 3;
    pos.push(x); pos.push(y); pos.push(z);
    seen.set(key, k);
    return k;
  }
  for (var i = from; i < to;) {
    var end = i;
    while (end < to && b[end] !== LF) end++;
    at = i;
    i = end + 1;
    if (end > at && b[end - 1] === CR) end--;
    while (at < end && (b[at] === SPACE || b[at] === TAB)) at++;
    var kind = b[at] - 48;
    if (at + 1 < end && b[at + 1] !== SPACE && b[at + 1] !== TAB) continue;
    at++;
    if (kind === 0) {
      if (!named) {
        var t = text(b, at, end).trim();
        if (/^FILE /i.test(t)) continue;
        s.desc = t.replace(/^Hi-Res /, '');
        named = true;
      }
      continue;
    }
    if (kind < 1 || kind > 4) continue;
    named = true;
    var col = colour(word(b, end)), n = kind === 1 ? 12 : kind * 3, k;
    for (k = 0; k < n; k++) num[k] = number(b, end);
    if (kind === 1) {
      var name = lower(text(b, at, end));
      if (!name) continue;
      if (known[name] === undefined) { known[name] = s.names.length; s.names.push(name); }
      s.ref.push(known[name], col);
      for (k = 0; k < 12; k++) s.mat.push(num[k]);
      continue;
    }
    var list = kind === 2 ? line : kind === 3 ? tri : quad;
    for (k = 0; k < kind; k++) list.push(point(num[k * 3], num[k * 3 + 1], num[k * 3 + 2]));
    (kind === 2 ? lc : kind === 3 ? tc : qc).push(col);
  }
  s.pos = pos.done(); s.quad = quad.done(); s.tri = tri.done(); s.line = line.done();
  s.quadCol = qc.done(); s.triCol = tc.done(); s.lineCol = lc.done();
  return s;
}

/* ---- The packed form: numbers of 7 bits at a time, points as steps from the one before. */

function Reader(b) { this.b = b; this.i = 0; }
Reader.prototype.u = function () {
  var v = 0, m = 1, c;
  do { c = this.b[this.i++]; v += (c & 127) * m; m *= 128; } while (c & 128);
  return v;
};
Reader.prototype.s = function () { var v = this.u(); return v & 1 ? -(v + 1) / 2 : v / 2; };
Reader.prototype.text = function () { var n = this.u(); this.i += n; return new TextDecoder().decode(this.b.subarray(this.i - n, this.i)); };

function indices(r, n, high) {
  // Most corners are either new points or lately used ones: stored as the distance from the newest.
  var out = new Uint32Array(n);
  for (var i = 0; i < n; i++) { var v = r.u(); out[i] = high.v - v; if (v === 0) high.v++; }
  return out;
}

function colours(r, n) {
  var out = new Int32Array(n);
  for (var i = 0; i < n;) { var c = r.u(), k = r.u(); out.fill(c, i, i + k); i += k; }
  return out;
}

function unpack(b) {
  var r = b instanceof Reader ? b : new Reader(b);
  var s = { desc: r.text(), names: [], ref: [], mat: [] }, i, k, a;
  var n = r.u();
  for (i = 0; i < n; i++) s.names.push(r.text());
  n = r.u();
  for (i = 0; i < n; i++) s.ref.push(r.u(), r.u());
  var turns = [], nt = r.u();
  for (i = 0; i < nt; i++) { var m = []; for (k = 0; k < 9; k++) m.push(r.s() / 1e5); turns.push(m); }
  var where = [[], [], []];
  for (a = 0; a < 3; a++) for (i = 0, k = 0; i < n; i++) where[a].push(k += r.s());
  for (i = 0; i < n; i++) { var t = turns[r.u()]; s.mat.push(where[0][i] / 1e3, where[1][i] / 1e3, where[2][i] / 1e3); for (k = 0; k < 9; k++) s.mat.push(t[k]); }
  var unit = r.u(), np = r.u();
  s.pos = new Float32Array(np * 3);
  for (a = 0; a < 3; a++) for (i = 0, k = 0; i < np; i++) { k += r.s(); s.pos[i * 3 + a] = k / unit; }
  var high = { v: 0 };
  n = r.u(); s.quad = indices(r, n * 4, high); s.quadCol = colours(r, n);
  n = r.u(); s.tri = indices(r, n * 3, high); s.triCol = colours(r, n);
  n = r.u(); s.line = indices(r, n * 2, high); s.lineCol = colours(r, n);
  return s;
}

root.LDraw = { parse: parse, unpack: unpack, Reader: Reader, List: List, lower: lower, text: text, latin: latin, colour: colour };
})(typeof self !== 'undefined' ? self : globalThis);
