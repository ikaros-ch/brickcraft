/* BrickCraft's web viewer: the page around the 3D view. */
(function () {
'use strict';

var V = (document.currentScript.src.split('?')[1] || ''), EL = document.documentElement.lang === 'el';
var T = EL ? {
  loading: 'Άνοιγμα αρχείου…', parts: function (a, b) { return 'Κομμάτια: ' + a + ' από ' + b; }, building: 'Ετοιμάζεται το μοντέλο…',
  count: function (p, s) { return p + ' κομμάτια, ' + s + (s === 1 ? ' βήμα' : ' βήματα'); }, more: function (n) { return '… και άλλα ' + n; },
  step: function (a, b) { return 'Βήμα ' + a + ' από ' + b; }, sub: function (n, k) { return 'Υπομοντέλο «' + n + '»' + (k > 1 ? ', φτιάξτε ' + k : ''); },
  open3d: function (n) { return 'Βήμα ' + n + ' σε 3D'; }, page: function (a, b) { return 'Σελίδα ' + a + ' από ' + b; }, canvas: 'Τρισδιάστατο μοντέλο: ',
  again: function (n, s) { return 'Συνεχίστε το «' + n + '» από το βήμα ' + s; },
  missing: function (n) { return n.length === 1 ? 'Ένα κομμάτι δεν υπάρχει στη βιβλιοθήκη και φαίνεται σαν κουτί: ' + n[0] : n.length + ' είδη κομματιών δεν υπάρχουν στη βιβλιοθήκη και φαίνονται σαν κουτιά: ' + n.join(', '); },
  house: 'Μεσαιωνικό σπίτι',
  errors: { zip: 'Το αρχείο δεν διαβάζεται. Ίσως είναι χαλασμένο ή δεν είναι μοντέλο. Διαλέξτε ένα αρχείο .io, .ldr ή .mpd.', nomodel: 'Το αρχείο δεν έχει κομμάτια. Διαλέξτε ένα αρχείο .io, .ldr ή .mpd με μοντέλο.', net: 'Τα σχήματα των κομματιών δεν κατέβηκαν. Ελέγξτε τη σύνδεσή σας και ανοίξτε ξανά το αρχείο.', read: 'Το αρχείο δεν διαβάζεται. Διαλέξτε ένα αρχείο .io, .ldr ή .mpd.', gl: 'Αυτός ο browser δεν δείχνει 3D. Ενημερώστε τον ή ανοίξτε τη σελίδα με άλλον.' }
} : {
  loading: 'Opening the file…', parts: function (a, b) { return 'Parts: ' + a + ' of ' + b; }, building: 'Getting the model ready…',
  count: function (p, s) { return p + (p === 1 ? ' part, ' : ' parts, ') + s + (s === 1 ? ' step' : ' steps'); }, more: function (n) { return '… and ' + n + ' more'; },
  step: function (a, b) { return 'Step ' + a + ' of ' + b; }, sub: function (n, k) { return 'Submodel “' + n + '”' + (k > 1 ? ', make ' + k : ''); },
  open3d: function (n) { return 'Step ' + n + ' in 3D'; }, page: function (a, b) { return 'Page ' + a + ' of ' + b; }, canvas: '3D model: ',
  again: function (n, s) { return 'Continue “' + n + '” at step ' + s; },
  missing: function (n) { return n.length === 1 ? 'One part isn’t in the library and is shown as a box: ' + n[0] : n.length + ' kinds of parts aren’t in the library and are shown as boxes: ' + n.join(', '); },
  house: 'Medieval house',
  errors: { zip: 'This file can’t be read. It may be damaged, or it isn’t a model. Choose a .io, .ldr or .mpd file.', nomodel: 'There are no parts in this file. Choose a .io, .ldr or .mpd file with a model.', net: 'The shapes of the parts didn’t load. Check your internet connection, then open the file again.', read: 'This file can’t be read. Choose a .io, .ldr or .mpd file.', gl: 'This browser can’t show 3D. Update it, or open this page in another one.' }
};

function $(id) { return document.getElementById(id); }
function make(tag, cls, text) { var e = document.createElement(tag); if (cls) e.className = cls; if (text !== undefined) e.textContent = text; return e; }

var body = document.body, view = null, worker = null, job = 0, model = null, tab = '', step = 0, file = null, geoOf = {}, sheet = null, watcher = null, resizer = null;
var phone = matchMedia('(pointer: coarse)').matches;

/* ---- Opening a file. */

function background() {
  if (worker) return worker;
  worker = new Worker('viewer/worker.js' + (V ? '?' + V : ''));
  worker.onmessage = function (e) {
    var m = e.data;
    if (m.id !== job) return;
    if (m.t === 'progress') { $('bar').max = m.total || 1; $('bar').value = m.done; $('doing').textContent = m.done < m.total ? T.parts(m.done, m.total) : T.building; }
    if (m.t === 'error') { if (window.console) console.warn(m.detail); fail(m.code); }
    if (m.t === 'model') show(m);
  };
  worker.onerror = function (e) { if (e.preventDefault) e.preventDefault(); worker = null; fail('read'); };
  return worker;
}

function fail(code) {
  job++;
  body.classList.remove('busy');
  $('problem').textContent = T.errors[code] || T.errors.read;
  $('problem').hidden = false;
  if (model) leave();
  $('problem').scrollIntoView({ block: 'nearest' });
}

function open(bytes, name, at) {
  $('problem').hidden = true;
  if (!view) {
    try { view = new View($('canvas')); } catch (e) { view = null; if (window.console) console.warn(e); }
    if (!view || !view.ok) { view = null; fail('gl'); return; }
    view.homeView = [0.6, 0.5];
  }
  file = { name: name, bytes: bytes, step: at && at.step || 0, tab: at && at.tab || 'steps', example: !!(at && at.example) };
  $('bar').removeAttribute('value');
  $('doing').textContent = T.loading;
  body.classList.add('busy');
  var copy = bytes.slice(0);
  background().postMessage({ id: ++job, bytes: copy, name: name, phone: phone }, [copy]);
}

function choose(f) {
  if (!f) return;
  var r = new FileReader();
  r.onload = function () { open(r.result, f.name); };
  r.onerror = function () { fail('read'); };
  r.readAsArrayBuffer(f);
}

function example() {
  body.classList.add('busy');
  $('problem').hidden = true;
  $('bar').removeAttribute('value');
  $('doing').textContent = T.loading;
  fetch('viewer/medieval-house.io' + (V ? '?' + V : '')).then(function (r) { if (!r.ok) throw 0; return r.arrayBuffer(); }).then(function (b) { open(b, T.house + '.io', { example: true, tab: 'steps' }); }, function () { fail('net'); });
}

/* ---- A model has arrived. */

function show(m) {
  model = m;
  pictures.clear(); queue = [];
  view.load(m);
  geoOf = {};
  m.names = {};
  m.geos.forEach(function (g, i) { geoOf[g.name] = i; if (g.desc) m.names[g.name] = g.desc; });
  // How many of each submodel the whole model needs.
  m.need = m.scenes.map(function () { return 0; });
  var inside = m.scenes.map(function () { return []; });
  m.steps.forEach(function (s) { s.subs.forEach(function (q) { inside[s.model].push(q); }); });
  (function count(k, n, deep) { m.need[k] += n; if (deep < 12) inside[k].forEach(function (q) { count(q[0], n * q[1], deep + 1); }); })(0, 1, 0);
  $('name').textContent = m.title;
  document.title = m.title + ' | BrickCraft';
  $('about').textContent = T.count(m.scenes[0].parts, m.steps.length);
  var lost = m.geos.filter(function (g) { return g.missing; }).map(function (g) { return g.name.replace(/\.dat$/, ''); });
  $('lost').hidden = !lost.length;
  $('lost').textContent = lost.length ? T.missing(lost) : '';
  sheet = Pages.layout(m.ins, m.steps);
  m.views = m.steps.map(function () { return null; });
  sheet.pages.forEach(function (p) { p.slots.forEach(function (s) { if (s.kind === 'step' && s.view) m.views[s.step] = s.view; }); });
  list(); papers();
  $('slider').max = m.steps.length; $('slider').disabled = m.steps.length < 2;
  step = Math.min(file.step, m.steps.length - 1);
  body.classList.remove('busy');
  if (!body.classList.contains('viewing')) {
    body.classList.add('viewing');
    if (!history.state || !history.state.viewing) history.pushState({ viewing: true }, '');
  }
  scrollTo(0, 0);
  tab = '';
  go(m.steps.length < 2 && file.tab === 'steps' ? 'model' : file.tab);
  keep();
}

function leave() {
  body.classList.remove('viewing', 'busy');
  body.removeAttribute('data-tab');
  if (view) { view.free(); view.hidden = true; }
  model = null; tab = ''; queue = []; pictures.clear();
  $('papers').textContent = ''; $('list').textContent = ''; $('tiles').textContent = '';
  document.title = $('start-title').textContent + ' | BrickCraft';
  awake(false);
  remembered();
}

/* ---- The three tabs. */

function go(name) {
  if (tab === name) return;
  tab = name; file.tab = name;
  body.dataset.tab = name;
  Array.prototype.forEach.call(document.querySelectorAll('[role=tab]'), function (b) { var on = b.dataset.go === name; b.setAttribute('aria-selected', on); b.tabIndex = on ? 0 : -1; });
  view.hidden = name === 'pages';
  awake(name !== 'model');
  if (name === 'steps') { view.outline = true; setStep(step, { home: true, still: true }); }
  if (name === 'model') { view.outline = false; view.inset = [0, 0, 0, 0]; view.homeView = [0.6, 0.5]; view.show(0, model.scenes[0].steps - 1, { home: true, still: true, view: [0.6, 0.5] }); label(''); }
  if (name === 'pages') toPage();
  $('hint').classList.toggle('gone', name === 'pages');
  keep();
}

function label(s) { $('canvas').setAttribute('aria-label', T.canvas + model.title + (s ? ', ' + s : '')); }

function setStep(k, o) {
  k = Math.max(0, Math.min(model.steps.length - 1, k));
  var s = model.steps[k], other = view.scene !== model.scenes[s.model], scene = model.scenes[s.model];
  step = k; file.step = k;
  o = o || {};
  $('number').textContent = k + 1;
  $('slider').value = k + 1;
  $('slider').setAttribute('aria-valuetext', T.step(k + 1, model.steps.length));
  $('of').textContent = T.step(k + 1, model.steps.length);
  $('which').textContent = s.model ? T.sub(scene.name, model.need[s.model]) : '';
  $('back').disabled = k === 0; $('next').disabled = k === model.steps.length - 1;
  tiles(s);
  room();
  var v = model.views[k];
  view.homeView = v ? [v[0], v[1]] : [0.6, 0.5];
  view.show(s.model, s.step, { view: view.homeView, home: o.home || other, still: o.still || (o.fast && !other) || View.calm() });
  label(T.step(k + 1, model.steps.length) + ': ' + s.parts.map(function (p) { return p[2] + ' ' + partName(p); }).join(', '));
  keep();
}

function partName(p) { return (model.names[p[0]] || p[0].replace(/\.dat$/, '')) + ', ' + model.colours[p[1]].name; }

/* The step's parts, on light blue as on the pages; a submodel that goes in, on cream. */
function tiles(s) {
  var box = $('tiles');
  box.textContent = '';
  $('what').textContent = '';
  s.parts.forEach(function (p) {
    var b = make('button', 'tile'), size = Pages.size(model.names[p[0]] || '');
    b.type = 'button';
    b.appendChild(thumb(p[0], p[1], [214 / 255, 239 / 255, 1]));
    b.appendChild(make('b', '', p[2] + 'x'));
    if (size) b.appendChild(make('span', '', size));
    b.title = partName(p);
    b.setAttribute('aria-label', p[2] + ' ' + partName(p));
    b.onclick = function () { $('what').textContent = partName(p); room(); view.redraw(); };
    box.appendChild(b);
  });
  s.subs.forEach(function (q) {
    var b = make('span', 'tile sub');
    b.appendChild(later('sub' + q[0], function () { return view.picture(model.scenes[q[0]], 200, 160, { yaw: 0.6, pitch: 0.5, bg: [1, 245 / 255, 218 / 255] }); }, 200, 160));
    b.appendChild(make('b', '', q[1] + 'x'));
    b.title = model.scenes[q[0]].name;
    box.appendChild(b);
  });
  box.hidden = !box.children.length;
}

/* The model keeps clear of the number and the parts box that lie over the picture. */
function room() {
  if (tab !== 'steps') return;
  var W = $('stage').clientWidth, H = $('stage').clientHeight, r = $('card').getBoundingClientRect(), s = $('stage').getBoundingClientRect(), w = r.right - s.left, h = r.bottom - s.top;
  // Beside the card or below it, whichever leaves more; a model hardly ever reaches into the corner.
  var top = Math.min(h, H * 0.45) * (w > W * 0.8 ? 1 : 0.6), left = Math.min(w, W * 0.5);
  view.inset = Math.min(W, (H - top) * 1.4) >= Math.min(W - left, H * 1.4) ? [top, 0, 0, 0] : [0, 0, 0, left];
}

/* ---- Small pictures, drawn one at a time when nothing moves, and kept. */

var pictures = new Map(), queue = [], drawing = false;

function later(key, draw, w, h) {
  var c = make('canvas'), have = pictures.get(key);
  c.width = w; c.height = h;
  if (have) c.getContext('2d').drawImage(have, 0, 0); else queue.push({ key: key, to: c, draw: draw, keep: true });
  work();
  return c;
}

function thumb(name, colour, bg) {
  return later(name + ' ' + colour + ' ' + bg[0], function () { return view.part(geoOf[name], model.colours[colour], 144, bg); }, 144, 144);
}

function work() {
  if (drawing || !queue.length) return;
  drawing = true;
  setTimeout(function next() {
    if (!model || !queue.length) { drawing = false; return; }
    if (view.dragging || view.anim || view.spin) { setTimeout(next, 80); return; }
    var until = performance.now() + 7;
    do {
      var j = queue.shift();
      if (j.page) { if (j.page.near && document.contains(j.page)) print(j.page); continue; }
      if (j.dead || !document.contains(j.to)) continue;
      var c = j.keep && pictures.get(j.key) || j.draw();
      if (!c) continue;
      if (j.keep) pictures.set(j.key, c);
      if (j.to.width !== c.width) { j.to.width = c.width; j.to.height = c.height; }
      j.to.getContext('2d').drawImage(c, 0, 0);
      j.to.classList.add('there');
    } while (queue.length && performance.now() < until);
    setTimeout(next, 4);
  }, 0);
}

/* ---- The whole parts list. */

function list() {
  var ul = $('list');
  ul.textContent = '';
  model.bom.forEach(function (p) {
    var li = make('li');
    li.appendChild(thumb(p[0], p[1], [0.886, 0.925, 0.933]));
    var d = make('div');
    d.appendChild(make('b', '', p[2] + 'x'));
    d.appendChild(make('span', '', model.names[p[0]] || p[0].replace(/\.dat$/, '')));
    d.appendChild(make('small', '', model.colours[p[1]].name + ', ' + p[0].replace(/\.dat$/, '')));
    li.appendChild(d);
    ul.appendChild(li);
  });
}

/* ---- The instruction pages: each is drawn when it comes near, and let go when it is far. */

var NS = 'http://www.w3.org/2000/svg';
function svg(tag, o) { var e = document.createElementNS(NS, tag); for (var k in o) e.setAttribute(k, o[k]); return e; }

function papers() {
  var to = $('papers');
  to.textContent = '';
  if (watcher) watcher.disconnect();
  watcher = new IntersectionObserver(function (es) { es.forEach(function (e) { if (e.isIntersecting) { e.target.near = true; queue.unshift({ page: e.target }); } else { e.target.near = false; blank(e.target); }  }); work(); }, { root: to, rootMargin: '900px 0px' });
  sheet.pages.forEach(function (p, i) {
    var d = make('div', 'paper');
    d.style.aspectRatio = sheet.setup.w + ' / ' + sheet.setup.h;
    d.setAttribute('role', 'group'); d.setAttribute('aria-label', T.page(i + 1, sheet.pages.length));
    d.page = i;
    to.appendChild(d);
    watcher.observe(d);
  });
}

function blank(d) { if (!d.jobs) return; d.jobs.forEach(function (j) { j.dead = true; }); d.jobs = null; d.textContent = ''; }

function print(d) {
  if (d.jobs) return;
  var W = sheet.setup.w, H = sheet.setup.h, s = svg('svg', { viewBox: '0 0 ' + W + ' ' + H, 'aria-hidden': 'true' }), wide = (d.clientWidth || 800) * Math.min(devicePixelRatio || 1, 2), px = Math.min(wide, 2000) / W;
  d.jobs = [];
  function put(e, r) { e.style.left = r[0] / W * 100 + '%'; e.style.top = r[1] / H * 100 + '%'; e.style.width = r[2] / W * 100 + '%'; e.style.height = r[3] / H * 100 + '%'; d.appendChild(e); return e; }
  var top = svg('svg', { viewBox: '0 0 ' + W + ' ' + H, 'aria-hidden': 'true', 'class': 'words' }), fill = sheet.pages[d.page].style.fill;
  d.style.background = fill ? 'rgb(' + fill.join(',') + ')' : '#fff';
  Pages.shapes(sheet, d.page, { title: model.title, steps: model.steps, bom: model.bom, parts: model.scenes[0].parts, names: model.names, colours: model.colours, words: T }).forEach(function (o) {
    if (o.t === 'rect' && !(o.r[2] === W && o.r[3] === H)) s.appendChild(svg('rect', { x: o.r[0], y: o.r[1], width: Math.max(0, o.r[2]), height: Math.max(0, o.r[3]), rx: o.round, fill: o.fill, stroke: o.line || 'none', 'stroke-width': o.w }));
    if (o.t === 'text') { var t = svg('text', { x: o.x, y: o.y + o.size * 0.84, 'font-size': o.size, 'font-weight': o.bold ? 700 : 400, fill: o.fill }); t.textContent = o.s; top.appendChild(t); }
    if (o.t === 'line') {
      top.appendChild(svg('polyline', { points: o.pts.map(function (p) { return p.join(','); }).join(' '), fill: 'none', stroke: o.line, 'stroke-width': o.w, 'stroke-linejoin': 'round' }));
      if (o.head) {
        var b = o.pts[o.pts.length - 1], a = o.pts[o.pts.length - 2], l = Math.hypot(b[0] - a[0], b[1] - a[1]) || 1, x = (b[0] - a[0]) / l, y = (b[1] - a[1]) / l, z = Math.max(2.4, o.w * 3);
        top.appendChild(svg('polygon', { points: [[b[0] + x * z * 0.6, b[1] + y * z * 0.6], [b[0] - x * z * 0.5 - y * z * 0.55, b[1] - y * z * 0.5 + x * z * 0.55], [b[0] - x * z * 0.5 + y * z * 0.55, b[1] - y * z * 0.5 - x * z * 0.55]].map(function (p) { return p.join(','); }).join(' '), fill: o.line }));
      }
    }
    if (o.t === 'image') {
      var im = model.images.filter(function (i) { return i[0] === o.path; })[0];
      if (!im) return;
      if (!im[2]) im[2] = URL.createObjectURL(new Blob([im[1]]));
      var e = make('img', 'pic'); e.alt = ''; e.src = im[2]; put(e, o.r);
    }
    if (o.t === 'pic') {
      var w = Math.max(24, Math.round(o.r[2] * px)), h = Math.max(24, Math.round(o.r[3] * px));
      if (o.what === 'part') { put(thumb(o.part, o.colour, o.bg), o.r).className = 'pic part'; return; }
      var c = make('canvas', o.what === 'sub' ? 'pic part' : 'pic big'), paper = fill ? fill.map(function (v) { return v / 255; }) : undefined, j = { to: c, draw: function () {
        if (o.what === 'model') return view.picture(model.scenes[0], w, h, { yaw: 0.6, pitch: 0.5, bg: paper });
        if (o.what === 'sub') return view.picture(model.scenes[o.model], w, h, { yaw: 0.6, pitch: 0.5, bg: o.bg });
        var q = model.steps[o.step], v = o.view || [0.6, 0.5, 1];
        return view.picture(model.scenes[q.model], w, h, { step: q.step, yaw: v[0], pitch: v[1], zoom: v[2], outline: model.scenes[q.model].steps > 1, bg: paper });
      } };
      c.width = c.height = 1;
      put(c, o.r);
      d.jobs.push(j); queue.push(j);
    }
  });
  d.insertBefore(s, d.firstChild);
  d.appendChild(top);
  sheet.pages[d.page].slots.forEach(function (q) {
    if (q.kind !== 'step') return;
    var b = make('button', 'to3d', T.open3d(q.step + 1));
    b.type = 'button';
    b.onclick = function () { step = q.step; go('steps'); };
    b.style.right = (1 - (q.r[0] + q.r[2]) / W) * 100 + 0.8 + '%'; b.style.bottom = (1 - (q.r[1] + q.r[3]) / H) * 100 + 0.8 + '%';
    d.appendChild(b);
  });
  work();
}

/* The page with the step that was last looked at. */
function toPage() {
  var at = sheet.pages.findIndex(function (p) { return p.slots.some(function (s) { return s.kind === 'step' && s.step === step; }); }), d = $('papers').children[step ? Math.max(0, at) : 0];
  if (d) $('papers').scrollTop = d.offsetTop - 12;
}

/* ---- The last file stays on the device, to go on after the phone was put away. */

function store(how, run) {
  try {
    var q = indexedDB.open('brickcraft-viewer', 1);
    q.onupgradeneeded = function () { q.result.createObjectStore('last'); };
    q.onsuccess = function () { try { run(q.result.transaction('last', how).objectStore('last')); } catch (e) { /* not allowed here */ } q.result.close(); };
  } catch (e) { /* private window */ }
}
var kept = null, wait = 0;
function keep() {
  clearTimeout(wait);
  if (!file || file.example) return;
  wait = setTimeout(function () {
    if (!file) return;
    var f = file;
    store('readwrite', function (s) { if (kept !== f) s.put({ name: f.name, bytes: f.bytes }, 'file'); s.put({ step: f.step, tab: f.tab, name: f.name }, 'at'); kept = f; });
  }, 500);
}
function remembered() {
  store('readonly', function (s) {
    var a = s.get('at');
    a.onsuccess = function () {
      if (!a.result) return;
      $('again').textContent = T.again(a.result.name.replace(/\.\w+$/, ''), a.result.step + 1);
      $('again').hidden = false;
      $('again').onclick = function () { store('readonly', function (s) { var f = s.get('file'); f.onsuccess = function () { if (f.result) open(f.result.bytes, f.result.name, a.result); }; }); };
    };
  });
}

/* While someone builds, the screen stays on. */
var lock = null, wanted = false;
function awake(on) {
  wanted = on;
  if (!on) { if (lock) lock.release().catch(function () {}); lock = null; return; }
  if (navigator.wakeLock && document.visibilityState === 'visible' && !lock) navigator.wakeLock.request('screen').then(function (l) { lock = l; l.addEventListener('release', function () { lock = null; }); }, function () {});
}
document.addEventListener('visibilitychange', function () { if (document.visibilityState === 'visible') { if (wanted) awake(true); if (view && model) view.redraw(); } });

/* ---- Buttons, keys, dropped files. */

Array.prototype.forEach.call(document.querySelectorAll('[data-open]'), function (b) { b.onclick = function () { $('file').value = ''; $('file').click(); }; });
$('file').onchange = function () { choose($('file').files[0]); };
$('example').onclick = example;
Array.prototype.forEach.call(document.querySelectorAll('[role=tab]'), function (b, i, all) {
  b.onclick = function () { go(b.dataset.go); };
  b.onkeydown = function (e) { var d = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0; if (!d) return; e.stopPropagation(); var n = all[(i + d + all.length) % all.length]; n.focus(); n.click(); };
});
$('back').onclick = function () { setStep(step - 1); };
$('next').onclick = function () { setStep(step + 1); };
$('slider').oninput = function () { setStep($('slider').value - 1, { fast: true }); };
$('home').onclick = function () { view.home(); };
$('canvas').addEventListener('pointerup', function () { $('hint').classList.add('gone'); });
document.addEventListener('keydown', function (e) {
  if (!model || tab !== 'steps' || e.altKey || e.ctrlKey || e.metaKey || e.target.id === 'slider') return;
  if (e.key === 'ArrowRight' || e.key === 'PageDown') { setStep(step + 1); e.preventDefault(); }
  if (e.key === 'ArrowLeft' || e.key === 'PageUp') { setStep(step - 1); e.preventDefault(); }
});
var deep = 0;
addEventListener('dragenter', function (e) { deep++; body.classList.add('drop'); e.preventDefault(); });
addEventListener('dragleave', function () { if (--deep <= 0) { deep = 0; body.classList.remove('drop'); } });
addEventListener('dragover', function (e) { e.preventDefault(); });
addEventListener('drop', function (e) { e.preventDefault(); deep = 0; body.classList.remove('drop'); choose(e.dataTransfer.files[0]); });
addEventListener('popstate', function () { if (model) leave(); });
resizer = new ResizeObserver(function () { if (model && tab !== 'pages') { room(); if (view.scene) { var a = view.aim(); if (!view.anim) { view.dist = a.dist; view.lift = a.lift; view.centre = a.centre; } view.redraw(); } } });
resizer.observe($('stage'));

remembered();
background().postMessage({ warm: true });
if (location.hash === '#example') example();
window.viewer = { state: function () { return { tab: tab, step: step, steps: model && model.steps.length, view: view, queue: queue.length }; }, open: open, go: go, step: setStep };
})();
