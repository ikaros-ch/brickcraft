/* BrickCraft's web viewer, the part that works in the background: opens the file, fetches the shapes
   of its parts and makes meshes of them, so that the page itself never stops moving. */
'use strict';
var V = self.location.search;
importScripts('ldraw.js' + V, 'mesh.js' + V, 'model.js' + V);

var L = self.LDraw, prims = null, colours = null, library = new Map(), waiting = [], running = 0;

/* A few files at a time, tried again when the line drops. */
function fetchBytes(url) {
  return new Promise(function (ok, bad) { waiting.push([url, ok, bad, 0]); pump(); });
}
function pump() {
  while (running < 16 && waiting.length) {
    running++;
    (function (job) {
      function over() { running--; pump(); }
      fetch(job[0]).then(function (r) {
        if (r.status === 404) return null;
        if (!r.ok) throw new Error('net');
        return r.arrayBuffer();
      }).then(function (b) { over(); job[1](b && new Uint8Array(b)); }, function () {
        over();
        if (++job[3] > 3) { job[2](new Error('net')); return; }
        setTimeout(function () { waiting.push(job); pump(); }, 400 * job[3]);
      });
    })(waiting.shift());
  }
}

function start() {
  if (!prims) {
    prims = fetchBytes('parts/primitives.bin').then(function (b) {
      if (!b) throw new Error('net');
      var r = new L.Reader(self.Model.inflate(b)), n = r.u(), out = new Map();
      for (var i = 0; i < n; i++) { var name = r.text(), len = r.u(); out.set(name, r.b.subarray(r.i, r.i + len)); r.i += len; }
      return out;
    });
    colours = fetchBytes('colours.json' + V).then(function (b) {
      if (!b) throw new Error('net');
      return new Map(JSON.parse(new TextDecoder().decode(b)).map(function (c) { return [c[0], c]; }));
    });
    prims.catch(function () { prims = null; });
    colours.catch(function () { prims = null; });
  }
  return Promise.all([prims, colours]);
}

/* A file of the parts library: null when it has none of that name. */
function fromLibrary(name) {
  var p = library.get(name);
  if (p) return p;
  p = prims.then(function (map) {
    var b = map.get(name);
    if (b) return L.unpack(b);
    if (!/^[\w\-\/.]+\.(dat|ldr)$/.test(name) || name.indexOf('..') >= 0) return null;
    return fetchBytes('parts/' + name.replace(/\.(dat|ldr)$/, '.bin')).then(function (b) { return b && L.unpack(self.Model.inflate(b)); });
  });
  library.set(name, p);
  p.catch(function () { library.delete(name); });
  return p;
}

/* Stud.io's numbers for parts the LDraw library has under its own. */
var TWINS = {
  '19071c01.dat': ['19071.dat', [0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1]],
  '57909b.dat': ['57909.dat', [16.375, -24, 0, -1, 0, 0, 0, 1, 0, 0, 0, -1]],
  'bl_56145c01.dat': ['56145c01.dat', [0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1]]
};

self.onmessage = function (e) {
  var job = e.data;
  if (job.warm) { start().catch(function () {}); return; }
  open(job).catch(function (err) {
    var code = err && err.message;
    postMessage({ t: 'error', id: job.id, code: /^(zip|nomodel|net)$/.test(code) ? code : 'read', detail: String(err && err.stack || err) });
  });
};

function open(job) {
  var model, table, own = new Map(), low = false;
  start().catch(function () {});
  var bytes = new Uint8Array(job.bytes);
  return self.Model.open(bytes, job.name).then(function (m) {
    model = m;
    return start();
  }).then(function (got) {
    table = got[1];
    return all();
  });

  function rgba(code) {
    if (code >= 0x2000000) return [code >> 16 & 255, code >> 8 & 255, code & 255, 255];
    var c = table.get(code);
    return c ? [c[2] >> 16 & 255, c[2] >> 8 & 255, c[2] & 255, c[4]] : [160, 165, 169, 255];
  }
  function edgeOf(code) { var c = table.get(code), v = c ? c[3] : 0x333333; return [v >> 16 & 255, v >> 8 & 255, v & 255]; }

  /* A file used by the model or by one of its parts. Parts that came with the model look among the
     model's own files first. */
  function shape(name, inOwn) {
    if (inOwn && model.own.has(name)) {
      var p = own.get(name);
      if (!p) {
        p = model.own.get(name)().then(function (b) {
          var s = L.parse(b);
          if (name === '#drawn') { s.names = []; s.ref = []; s.mat = []; }
          s.own = true;
          return s;
        });
        own.set(name, p);
      }
      return p;
    }
    return fromLibrary(name).then(function (s) {
      if (s || inOwn || !model.own.has(name)) return s;
      return shape(name, true);
    });
  }

  /* A part with everything below it: name -> shape, for the mesh builder. */
  function gather(name) {
    var have = new Map();
    function need(s) {
      return Promise.all(s.names.map(function (n) {
        var key = (s.own ? '#' : '') + n;
        if (have.has(key)) return null;
        have.set(key, null);
        return shape(n, !!s.own).then(function (sub) {
          if (!sub) return null;
          have.set(key, sub);
          return need(sub);
        });
      }));
    }
    return shape(name, true).then(function (s) {
      if (s) return s;
      if (TWINS[name]) return fromLibrary(TWINS[name][0]).then(function (t) { return t && { desc: t.desc, names: [TWINS[name][0]], ref: [0, 16], mat: TWINS[name][1], pos: new Float32Array(0), quad: [], tri: [], line: [], quadCol: [], triCol: [], lineCol: [] }; });
      // A print the library doesn't have: the same part without it.
      var m = /^(?:bl_)?(\d+[a-z]?)(?:p[a-z0-9]+|pb\d+\w*)\.dat$/.exec(name) || /^bl_(.+)\.dat$/.exec(name);
      return m ? fromLibrary(m[1] + '.dat').then(function (t) { return t || (/\d[a-z]$/.test(m[1]) ? fromLibrary(m[1].slice(0, -1) + '.dat') : null); }) : null;
    }).then(function (s) {
      if (!s) return { name: name, shape: null };
      return need(s).then(function () { return { name: name, shape: s, have: have }; });
    });
  }

  function mesh(g, simple) {
    var s = g.shape || self.Mesh.box();
    return self.Mesh.build(s, function (n, of) {
      if (simple && !of.own) { var l = simple.get('8/' + n); if (l) return l; }
      return g.have && g.have.get((of.own ? '#' : '') + n) || null;
    }, rgba, s.own ? job.phone ? 30000 : 90000 : 0);
  }

  function all() {
    var lists = model.models.map(function (_, k) { return self.Model.instances(model.models, k); });
    var names = [], index = new Map(), count = [];
    lists.forEach(function (l, k) { l.forEach(function (i) {
      var n = index.get(i.name);
      if (n === undefined) { index.set(i.name, n = names.length); names.push(i.name); count.push(0); }
      i.geo = n;
      if (!k) count[n]++;
    }); });
    var done = 0, last = 0;
    postMessage({ t: 'progress', id: job.id, done: 0, total: names.length });
    var made = new Array(names.length), gathered = new Array(names.length);
    return Promise.all(names.map(function (name, i) {
      return gather(name).then(function (g) {
        gathered[i] = g;
        made[i] = mesh(g, null);
        done++;
        if (Date.now() - last > 60) { last = Date.now(); postMessage({ t: 'progress', id: job.id, done: done, total: names.length }); }
      });
    })).then(function () {
      var total = 0;
      made.forEach(function (m, i) { total += m.faces * count[i]; });
      // A very big model: rounder things get fewer sides, so that it still moves without a hitch.
      if (total <= (job.phone ? 1200000 : 5000000)) return null;
      low = true;
      return prims.then(function (map) {
        var simple = new Map();
        map.forEach(function (b, n) { if (/^8\//.test(n)) simple.set(n, L.unpack(b)); });
        gathered.forEach(function (g, i) { if (g.shape) made[i] = mesh(g, simple); });
      });
    }).then(function () { send(names, made, gathered, lists); });
  }

  function send(names, made, gathered, lists) {
    var moved = [];
    var scenes = lists.map(function (list, k) {
      var by = new Map(), steps = model.models[k].steps, bounds = new Float32Array(steps * 6), added = new Float32Array(steps * 6), i;
      for (i = 0; i < steps * 6; i++) bounds[i] = added[i] = i % 6 < 3 ? 1e9 : -1e9;
      list.forEach(function (it) {
        var c = rgba(it.colour), key = it.geo * 2 + (c[3] < 255 ? 1 : 0), g = by.get(key);
        if (!g) by.set(key, g = { geo: it.geo, glass: c[3] < 255, items: [] });
        g.items.push(it);
        var b = made[it.geo].box, m = it.m;
        for (var q = 0; q < 8; q++) {
          var x = b[q & 1 ? 3 : 0], y = b[q & 2 ? 4 : 1], z = b[q & 4 ? 5 : 2];
          for (var r = 0; r < 3; r++) {
            var v = m[r] + m[3 + r * 3] * x + m[4 + r * 3] * y + m[5 + r * 3] * z, o = it.step * 6 + r;
            if (v < added[o]) added[o] = v;
            if (v > added[o + 3]) added[o + 3] = v;
          }
        }
      });
      for (var s = 0; s < steps; s++) for (i = 0; i < 6; i++) {
        var here = added[s * 6 + i], before = s ? bounds[s * 6 - 6 + i] : here;
        bounds[s * 6 + i] = i < 3 ? Math.min(here, before) : Math.max(here, before);
      }
      var groups = Array.from(by.values()).map(function (g) {
        // By step, so that a step is simply the first so many of each part.
        g.items.sort(function (a, b) { return a.step - b.step; });
        var n = g.items.length, mat = new Float32Array(n * 12), col = new Uint8Array(n * 8), step = new Float32Array(n);
        g.items.forEach(function (it, i) {
          for (var r = 0; r < 3; r++) { mat[i * 12 + r * 4] = it.m[3 + r * 3]; mat[i * 12 + r * 4 + 1] = it.m[4 + r * 3]; mat[i * 12 + r * 4 + 2] = it.m[5 + r * 3]; mat[i * 12 + r * 4 + 3] = it.m[r]; }
          var c = rgba(it.colour), e = edgeOf(it.colour);
          col.set(c, i * 8); col.set(e, i * 8 + 4); col[i * 8 + 7] = 255;
          step[i] = it.step;
        });
        moved.push(mat.buffer, col.buffer, step.buffer);
        return { geo: g.geo, glass: g.glass, count: n, mat: mat, col: col, step: step };
      });
      return { name: model.models[k].name, steps: steps, parts: list.length, groups: groups, bounds: bounds, added: added };
    });
    var bom = new Map();
    lists[0].forEach(function (it) { var key = it.name + ' ' + it.colour, e = bom.get(key); if (e) e[2]++; else bom.set(key, [it.name, it.colour, 1]); });
    var used = {};
    function use(c) { if (used[c] === undefined) { var t = table.get(c); used[c] = { name: t ? t[1] : c >= 0x2000000 ? '#' + (c & 0xFFFFFF).toString(16).toUpperCase().padStart(6, '0') : String(c), rgba: rgba(c), edge: edgeOf(c) }; } }
    lists.forEach(function (l) { l.forEach(function (i) { use(i.colour); }); });
    model.steps.forEach(function (s) { s.parts.forEach(function (p) { use(p[1]); }); });
    var geos = made.map(function (m, i) {
      moved.push(m.pos.buffer, m.nrm.buffer, m.col.buffer, m.idx.buffer, m.line.buffer, m.lineCol.buffer);
      var d = gathered[i].shape ? gathered[i].shape.desc : '';
      m.name = names[i];
      m.missing = !gathered[i].shape;
      m.desc = d.replace(/^[~_|=\s]+/, '').replace(/\s+/g, ' ').trim();
      return m;
    });
    var images = [], find = /imagePath="([^"]+)"/g, hit;
    while ((hit = find.exec(model.ins))) if (images.indexOf(hit[1]) < 0) images.push(hit[1]);
    Promise.all(images.map(function (n) {
      var get = model.files.get(n) || model.files.get('ImageResource/' + n);
      return get ? get().then(function (b) { return [n, b.slice().buffer]; }, function () { return null; }) : null;
    })).then(function (pics) {
      postMessage({ t: 'model', id: job.id, title: model.title, scenes: scenes, geos: geos, steps: model.steps, bom: Array.from(bom.values()).sort(self.Model.order), colours: used, ins: model.ins, images: pics.filter(Boolean), low: low }, Array.from(new Set(moved)));
    });
  }
}
