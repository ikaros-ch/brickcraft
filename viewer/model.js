/* BrickCraft's web viewer: opens model files (.io, .ldr, .mpd) and reads their parts, steps and
   instruction pages. Nothing here touches the network: the file stays on the device. */
(function (root) {
'use strict';

var L = root.LDraw;

/* ---- Zip files, also the locked ones older versions of Stud.io wrote. */

var FIXED = null;

function tree(lengths) {
  var count = new Uint16Array(16), next = new Uint16Array(16), n = lengths.length, i, code = 0;
  for (i = 0; i < n; i++) count[lengths[i]]++;
  count[0] = 0;
  for (i = 1; i < 16; i++) next[i] = next[i - 1] + count[i - 1];
  var symbols = new Uint16Array(n);
  for (i = 0; i < n; i++) if (lengths[i]) symbols[next[lengths[i]]++] = i;
  return { count: count, symbols: symbols, code: code };
}

/* Unpacks "deflate" data. Written out here because older phones and tablets have no such function. */
function inflate(src, size) {
  var out = new Uint8Array(size || src.length * 4 || 64), op = 0, ip = 0, hold = 0, have = 0;
  var LB = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258], LX = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
  var DB = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577], DX = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];
  function bits(n) {
    while (have < n) { if (ip >= src.length) throw new Error('zip'); hold |= src[ip++] << have; have += 8; }
    var v = hold & (1 << n) - 1;
    hold >>>= n; have -= n;
    return v;
  }
  function symbol(t) {
    var code = 0, first = 0, index = 0;
    for (var len = 1; len < 16; len++) {
      if (!have) { if (ip >= src.length) throw new Error('zip'); hold = src[ip++]; have = 8; }
      code |= hold & 1; hold >>>= 1; have--;
      var c = t.count[len];
      if (code - c < first) return t.symbols[index + code - first];
      index += c; first = first + c << 1; code <<= 1;
    }
    throw new Error('zip');
  }
  function room(n) { if (op + n > out.length) { var b = new Uint8Array(Math.max(out.length * 2, op + n)); b.set(out); out = b; } }
  for (var last = 0; !last;) {
    last = bits(1);
    var type = bits(2), i;
    if (type === 0) {
      hold = have = 0;
      var n = src[ip] | src[ip + 1] << 8;
      ip += 4;
      room(n); out.set(src.subarray(ip, ip + n), op);
      op += n; ip += n;
      continue;
    }
    if (type === 3) throw new Error('zip');
    var lit, dist;
    if (type === 1) {
      if (!FIXED) {
        var l = new Uint8Array(288);
        l.fill(8, 0, 144); l.fill(9, 144, 256); l.fill(7, 256, 280); l.fill(8, 280);
        FIXED = [tree(l), tree(new Uint8Array(30).fill(5))];
      }
      lit = FIXED[0]; dist = FIXED[1];
    } else {
      var nl = bits(5) + 257, nd = bits(5) + 1, nc = bits(4) + 4, order = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15], len = new Uint8Array(320);
      for (i = 0; i < nc; i++) len[order[i]] = bits(3);
      var ct = tree(len.subarray(0, 19));
      len = new Uint8Array(320);
      for (i = 0; i < nl + nd;) {
        var s = symbol(ct);
        if (s < 16) { len[i++] = s; continue; }
        var v = s === 16 ? len[i - 1] : 0, r = s === 16 ? 3 + bits(2) : s === 17 ? 3 + bits(3) : 11 + bits(7);
        while (r--) len[i++] = v;
      }
      lit = tree(len.subarray(0, nl)); dist = tree(len.subarray(nl, nl + nd));
    }
    for (;;) {
      var c = symbol(lit);
      if (c === 256) break;
      if (c < 256) { if (op === out.length) room(1); out[op++] = c; continue; }
      c -= 257;
      var length = LB[c] + bits(LX[c]), d = symbol(dist), back = DB[d] + bits(DX[d]);
      room(length);
      for (i = 0; i < length; i++, op++) out[op] = out[op - back];
    }
  }
  return out.subarray(0, op);
}

/* The browser's own unpacker is faster for big files; the one above is there for all others. */
function unpackBytes(src, size) {
  if (typeof DecompressionStream === 'function' && src.length > 20000) {
    try {
      var s = new Blob([src]).stream().pipeThrough(new DecompressionStream('deflate-raw'));
      return new Response(s).arrayBuffer().then(function (b) { return new Uint8Array(b); }, function () { return inflate(src, size); });
    } catch (e) { /* no "deflate-raw" here */ }
  }
  return Promise.resolve(inflate(src, size));
}

var CRC = null;
function unlock(src, password) {
  if (!CRC) { CRC = new Uint32Array(256); for (var n = 0; n < 256; n++) { var c = n; for (var k = 0; k < 8; k++) c = c & 1 ? 0xEDB88320 ^ c >>> 1 : c >>> 1; CRC[n] = c >>> 0; } }
  var a = 0x12345678, b = 0x23456789, d = 0x34567890;
  function next(v) { a = CRC[(a ^ v) & 255] ^ a >>> 8; b = Math.imul(b + (a & 255), 134775813) + 1 | 0; d = CRC[(d ^ b >>> 24) & 255] ^ d >>> 8; }
  for (var i = 0; i < password.length; i++) next(password.charCodeAt(i));
  var out = new Uint8Array(src.length);
  for (i = 0; i < src.length; i++) { var t = (d | 2) & 0xFFFF; out[i] = src[i] ^ Math.imul(t, t ^ 1) >>> 8 & 255; next(out[i]); }
  return out.subarray(12);
}

/* The files in a zip: name -> function that gives its bytes. */
function zip(b) {
  var v = new DataView(b.buffer, b.byteOffset, b.byteLength), i = b.length - 22, out = new Map();
  while (i >= 0 && v.getUint32(i, true) !== 0x06054b50) i--;
  if (i < 0) throw new Error('zip');
  var n = v.getUint16(i + 10, true), at = v.getUint32(i + 16, true);
  for (var k = 0; k < n && v.getUint32(at, true) === 0x02014b50; k++) {
    var flags = v.getUint16(at + 8, true), how = v.getUint16(at + 10, true), packed = v.getUint32(at + 20, true), size = v.getUint32(at + 24, true), nn = v.getUint16(at + 28, true);
    var name = L.text(b, at + 46, at + 46 + nn).replace(/\\/g, '/'), from = v.getUint32(at + 42, true);
    if (!/\/$/.test(name)) out.set(name, entry(from, flags, how, packed, size));
    at += 46 + nn + v.getUint16(at + 30, true) + v.getUint16(at + 32, true);
  }
  function entry(from, flags, how, packed, size) {
    var done = null;
    return function () {
      if (done) return done;
      var start = from + 30 + v.getUint16(from + 26, true) + v.getUint16(from + 28, true), data = b.subarray(start, start + packed);
      if (flags & 1) data = unlock(data, 'soho0909');
      return done = how === 0 ? Promise.resolve(data) : how === 8 ? unpackBytes(data, size) : Promise.reject(new Error('zip'));
    };
  }
  return out;
}

/* ---- The model: its sections, parts and steps. */

/* Cuts a file at its "0 FILE" lines. Sections with faces of their own, or named .dat, are parts. */
function sections(b) {
  var out = [], start = 0, i = 0, name = '', faces = false, uses = 0;
  if (b[0] === 0xEF && b[1] === 0xBB) start = i = 3;
  function close(end) { if (end > start) out.push({ name: name, from: start, to: end, faces: faces, uses: uses }); }
  while (i < b.length) {
    var line = i;
    while (i < b.length && b[i] !== 10) i++;
    var a = line;
    while (a < i && (b[a] === 32 || b[a] === 9)) a++;
    var c = b[a], sp = b[a + 1] === 32 || b[a + 1] === 9;
    if (sp && c === 48) {
      var k = a + 2;
      while (b[k] === 32 || b[k] === 9) k++;
      if ((b[k] | 32) === 102 && (b[k + 1] | 32) === 105 && (b[k + 2] | 32) === 108 && (b[k + 3] | 32) === 101 && (b[k + 4] === 32 || b[k + 4] === 9)) {
        close(line);
        name = L.text(b, k + 5, i).trim(); start = line; faces = false; uses = 0;
      }
    } else if (sp && c === 49) uses++;
    else if (sp && c > 49 && c < 53) faces = true;
    i++;
  }
  close(b.length);
  return out;
}

/* Reads one section that places parts. */
function placed(t) {
  var items = [], step = 0;
  t.split(/\r?\n/).forEach(function (l) {
    l = l.trim();
    if (l[0] === '0') { if (/^0\s+(STEP|ROTSTEP)\b/i.test(l)) step++; return; }
    if (l[0] !== '1') return;
    var p = l.split(/\s+/);
    if (p.length < 15 || p[0] !== '1') return;
    var m = p.slice(2, 14).map(Number);
    if (m.some(isNaN)) return;
    items.push({ name: L.lower(p.slice(14).join(' ')), colour: L.colour(p[1]), m: m, step: step });
  });
  // Empty steps in front of parts stay, as in BrickCraft; one after the last part is none.
  return { items: items, steps: items.length ? items[items.length - 1].step + 1 : 1 };
}

/* The steps in the order they are built: a submodel's come before the step that first uses it. */
function flatSteps(models) {
  var done = models.map(function () { return false; }), out = [];
  function walk(k) {
    done[k] = true;
    var m = models[k];
    for (var s = 0; s < m.steps; s++) {
      var parts = new Map(), subs = new Map();
      m.items.forEach(function (it) {
        if (it.step !== s) return;
        if (it.model !== undefined) {
          if (!done[it.model]) walk(it.model);
          subs.set(it.model, (subs.get(it.model) || 0) + 1);
          return;
        }
        var key = it.name + ' ' + it.colour, e = parts.get(key);
        if (e) e[2]++; else parts.set(key, [it.name, it.colour, 1]);
      });
      out.push({ model: k, step: s, parts: Array.from(parts.values()).sort(order), subs: Array.from(subs.entries()) });
    }
  }
  walk(0);
  models.forEach(function (_, k) { if (!done[k]) walk(k); });
  return out;
}

function order(a, b) { return a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : a[1] - b[1]; }

/* All single parts of model k with the submodels in it opened up. */
function instances(models, k) {
  var out = [];
  (function walk(k, m, colour, step, depth) {
    models[k].items.forEach(function (it) {
      var q = it.m, t = new Array(12), s = depth ? step : it.step, c = it.colour === 16 && colour !== 16 ? colour : it.colour;
      for (var r = 0; r < 3; r++) {
        t[r] = m[r] + m[3 + r * 3] * q[0] + m[4 + r * 3] * q[1] + m[5 + r * 3] * q[2];
        for (var j = 0; j < 3; j++) t[3 + r * 3 + j] = m[3 + r * 3] * q[3 + j] + m[4 + r * 3] * q[6 + j] + m[5 + r * 3] * q[9 + j];
      }
      if (it.model !== undefined) { if (depth < 16) walk(it.model, t, c, s, depth + 1); } else out.push({ name: it.name, colour: c, m: t, step: s });
    });
  })(k, [0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1], 16, 0, 0);
  return out;
}

/* Opens a file. Gives { title, models, steps, own (part name -> bytes), ins (text), image(name) }. */
function open(bytes, filename) {
  var title = filename.replace(/^.*[\\/]/, '').replace(/\.(io|ldr|mpd|l3b|dat)$/i, '');
  if (bytes[0] === 0x50 && bytes[1] === 0x4B) {
    var z = zip(bytes), names = ['model.ldr', 'model2.ldr', 'modelv2.ldr'].filter(function (n) { return z.has(n); });
    if (!names.length) return Promise.reject(new Error('nomodel'));
    return z.get(names[0])().then(function (b) {
      // Some files keep their parts in the second list only.
      if (names.length < 2 || sections(b).some(function (s) { return s.uses; })) return b;
      return z.get(names[1])();
    }).then(function (b) {
      var own = new Map(), wait = [];
      z.forEach(function (get, n) {
        var m = /^customparts\/(.+\.(?:dat|ldr))$/i.exec(n);
        if (!m) return;
        var key = L.lower(m[1]);
        own.set(key, get);
        own.set(key.replace(/^(parts|p)\//, ''), get);
      });
      var ins = z.has('model.ins') ? z.get('model.ins')().then(function (b) { return L.text(b, 0, b.length); }) : Promise.resolve('');
      return ins.then(function (ins) { return read(b, own, title, ins, z); });
    });
  }
  return new Promise(function (ok) { ok(read(bytes, new Map(), title, '', new Map())); });
}

function read(b, own, title, ins, z) {
  var all = sections(b), models = [], index = {};
  // The first section is the model even if its name ends in .dat; other parts are kept as parts.
  all.forEach(function (s, i) {
    var part = i > 0 && (s.faces || /\.dat$/i.test(s.name));
    if (part) { var bytes = b.subarray(s.from, s.to); if (!own.has(L.lower(s.name))) own.set(L.lower(s.name), function () { return Promise.resolve(bytes); }); return; }
    var m = placed(L.text(b, s.from, s.to));
    if (i === 0 && s.faces) {
      // Faces drawn straight into the model: shown as one more part of the first step.
      var bytes0 = b.subarray(s.from, s.to);
      own.set('#drawn', function () { return Promise.resolve(bytes0); });
      m.items.unshift({ name: '#drawn', colour: 16, m: [0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1], step: 0 });
    }
    m.name = s.name.replace(/\.(ldr|mpd|io)$/i, '');
    if (s.name && index[L.lower(s.name)] === undefined) index[L.lower(s.name)] = models.length;
    models.push(m);
  });
  if (!models.length || !models.some(function (m) { return m.items.length; })) throw new Error('nomodel');
  models.forEach(function (m, k) { m.items.forEach(function (it) { var j = index[it.name]; if (j !== undefined && j !== k) it.model = j; }); });
  cut(models);
  return { title: title, models: models, steps: flatSteps(models), own: own, ins: ins, files: z };
}

/* Submodels that contain themselves would never end. */
function cut(models) {
  var state = models.map(function () { return 0; });
  (function walk(k) {
    state[k] = 1;
    models[k].items = models[k].items.filter(function (it) {
      if (it.model === undefined) return true;
      if (state[it.model] === 1) return false;
      if (!state[it.model]) walk(it.model);
      return true;
    });
    state[k] = 2;
  })(0);
  models.forEach(function (m, k) { if (!state[k]) m.items = m.items.filter(function (it) { return it.model === undefined || state[it.model]; }); });
}

root.Model = { open: open, instances: instances, inflate: inflate, order: order };
})(typeof self !== 'undefined' ? self : globalThis);
