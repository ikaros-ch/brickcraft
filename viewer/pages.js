/* BrickCraft's web viewer: the instruction pages as Stud.io and BrickCraft lay them out (model.ins),
   or BrickCraft's own layout when the file has none. All sizes are in millimetres. */
(function (root) {
'use strict';

var PX = 96 / 25.4, PAD = 8 / PX, CELL = 17, BORDER = 2 / PX;
var GRID = { OneByOne: [1, 1], OneByTwo: [1, 2], TwoByOne: [2, 1], OneByThree: [1, 3], ThreeByOne: [3, 1], TwoByTwo: [2, 2], TwoByTwo_Col: [2, 2], TwoByThree: [2, 3], ThreeByTwo: [3, 2], Empty: [0, 0] };
var PAPER = { Letter: [216, 279], Legal: [216, 356], Tabloid: [279, 432], A2: [420, 594], A3: [297, 420], A4: [210, 297] };

function floats(s) { return (s || '').split(/\s+/).filter(Boolean).map(Number).filter(function (v) { return v === v; }); }
function child(e, tag) { for (var i = 0; e && i < e.children.length; i++) if (e.children[i].tagName === tag) return e.children[i]; return null; }
function all(e, tag) { return Array.prototype.filter.call(e ? e.children : [], function (c) { return c.tagName === tag; }); }
function json(s) { try { return JSON.parse(s); } catch (e) { return null; } }
function rgb(c) { return 'rgb(' + c.map(Math.round).join(',') + ')'; }
function colour(s) { var v = floats((s || '').replace(/:/g, ' ')).slice(0, 3); return v.length < 3 ? '#000' : rgb(v.every(function (x) { return x <= 1; }) ? v.map(function (x) { return x * 255; }) : v); }
function text(s) { try { return decodeURIComponent(s); } catch (e) { return s; } }

/* How wide a line of text is, about. */
function width(t, size) { var w = 0; for (var i = 0; i < t.length; i++) { var c = t[i]; w += /\d/.test(c) ? 0.56 : c === ' ' ? 0.28 : c !== c.toLowerCase() ? 0.68 : 0.52; } return w * size; }

function wrap(t, wide, h) {
  var out = [];
  t.split(/\r?\n/).forEach(function (line) {
    var cur = '';
    line.split(' ').forEach(function (w) {
      var next = cur ? cur + ' ' + w : w;
      if (wide >= 5 && cur && width(next, h) > wide) { out.push(cur); cur = w; } else cur = next;
    });
    out.push(cur);
  });
  return out;
}

/* The size a builder reads off a part's name: "1×16" for "Technic Brick 1 x 16 with Holes". */
function size(desc) {
  var m = /(?:^|\s)([\d.]+) x ([\d.]+)(?: x ([\d.]+))?(?=\s|$)/.exec(desc);
  if (m) return [m[1], m[2], m[3]].filter(Boolean).join('×');
  m = /(?:^|\s)(?:Axle|Beam|Liftarm) ([\d.]+)(?=\s|$)/.exec(desc);
  return m ? m[1] : '';
}

function lines(desc, wide) {
  var d = desc.replace(/^Electric (Power Functions (2\.0 )?|Mindstorms EV3 )?/, ''), out = [''];
  d.split(' ').forEach(function (w) {
    var last = out[out.length - 1];
    if (!last || last.length + 1 + w.length <= wide || out.length >= 2) out[out.length - 1] = last ? last + ' ' + w : w; else out.push(w);
  });
  return out.map(function (l) { return l.length > wide ? l.slice(0, wide - 1) + '…' : l; });
}

/* How the pages are set up, and what each of them holds. */
function layout(ins, steps) {
  var doc = null;
  if (ins) {
    doc = new DOMParser().parseFromString(ins.replace(/^\uFEFF/, ''), 'text/xml');
    if (doc.getElementsByTagName('parsererror').length) doc = null;
  }
  var top = doc && doc.documentElement, ps = child(child(top, 'GlobalSetting'), 'PageSetup'), m0 = 40 / PX, setup = { w: 297, h: 210, m: [m0, m0, m0, m0] };
  if (ps) {
    var read = function (t) { var e = child(ps, t); return e ? e.textContent.trim() : ''; };
    var unit = { Millimeters: 1, Millimetres: 1, Centimeters: 10, Inches: 25.4, Points: 25.4 / 72 }[read('LengthUnit')] || 1 / PX;
    var paper = PAPER[read('PaperType')], own = floats(read('CustomSize')), m = floats(read('Margins'));
    if (!paper) paper = own.length === 2 && own[0] > 0 && own[1] > 0 ? [own[0] * unit, own[1] * unit] : PAPER.A4;
    var a = Math.min(paper[0], paper[1]), b = Math.max(paper[0], paper[1]), up = read('IsPortrait') === 'True';
    setup.w = up ? a : b; setup.h = up ? b : a;
    if (m.length === 4) setup.m = [m[0] * unit, m[2] * unit, m[1] * unit, m[3] * unit];
  }
  var area = [setup.m[0], setup.m[1], setup.w - setup.m[0] - setup.m[2], setup.h - setup.m[1] - setup.m[3]];
  var plain = { fill: null, border: null, border_px: 8, radius_px: 0, sep_cols: false, sep_rows: false, sep_px: 4, sep_color: [0, 0, 0], spacing_mm: [0, 0] };
  function style(e, base) { var v = e && json(e.getAttribute('BcStyle') || ''); return v ? Object.assign({}, base, v) : base; }
  var global = style(child(top, 'GlobalSetting'), plain), shown = steps.map(function () { return false; }), pages = [];
  all(child(top, 'Pages'), 'Page').forEach(function (pe) {
    var se = all(pe, 'Slot'), st = style(pe, global), gx = st.spacing_mm[0] / 2, gy = st.spacing_mm[1] / 2;
    var rects = slots(pe.getAttribute('template') || 'OneByOne', pe.getAttribute('resizeBars') || '', se.length, area);
    var page = { slots: [], items: (json(pe.getAttribute('BcItems') || '') || []).filter(function (i) { return i && i.rect && i.rect.length === 4; }), style: st };
    se.forEach(function (s, i) {
      var r = rects[i] || area;
      if (se.length > 1) r = [r[0] + gx, r[1] + gy, Math.max(5, r[2] - 2 * gx), Math.max(5, r[3] - 2 * gy)];
      var step = child(s, 'Step'), slot = { r: r, kind: 'free', box: {}, view: null, hide: [] };
      if (s.getAttribute('BcCover') === 'True') slot.kind = 'cover';
      else if (step) {
        var k = parseInt(step.getAttribute('SerializedIndex'), 10);
        if (k >= 0 && k < steps.length) { shown[k] = true; slot.kind = 'step'; slot.step = k; }
        [['picture', 'BcPicture'], ['parts', 'BcParts'], ['callout', 'BcCallout'], ['number', 'BcNumber']].forEach(function (n) { var v = floats(step.getAttribute(n[1])); if (v.length === 4) slot.box[n[0]] = v; });
        slot.view = camera(step);
        slot.hide = ['StepNumber', 'PartsList', 'SubModelPreview'].map(function (n) { return step.getAttribute('IsVisible' + n) === 'False'; });
      } else if (child(s, 'BOM')) slot.kind = 'bom';
      var cx = r[0] + r[2] / 2, cy = r[1] + r[3] / 2;
      Array.prototype.forEach.call(s.children, function (e) {
        var v = floats(e.getAttribute('Rect') || e.getAttribute('rect'));
        if (e.tagName === 'Text' && v.length === 4) page.items.push({ kind: 'text', text: text(e.getAttribute('TextValue') || ''), size: parseFloat(e.getAttribute('FontSize')) || 14, colour: colour(e.getAttribute('FontColor') || '0 0 0'), bold: /Bold/.test(e.getAttribute('FontStyle') || ''), rect: [cx + v[0] - v[2] / 2, cy - v[1] - v[3] / 2, v[2], v[3]] });
        if (e.tagName === 'Arrow') {
          var p = floats(e.getAttribute('PointList')), pts = [];
          for (var q = 0; q + 1 < p.length; q += 2) pts.push([cx + p[q] / PX, cy - p[q + 1] / PX]);
          if (pts.length > 1) page.items.push({ kind: 'arrow', pts: pts, wide: parseFloat(e.getAttribute('Thickness')) || 2, colour: colour(e.getAttribute('Color') || '0 0 0') });
        }
        if (e.tagName === 'Image' && v.length === 4) page.items.push({ kind: 'image', path: e.getAttribute('imagePath') || '', rect: [cx + v[0] / PX - v[2] / PX / 2, cy - v[1] / PX - v[3] / PX / 2, v[2] / PX, v[3] / PX] });
      });
      page.slots.push(slot);
    });
    pages.push(page);
  });
  function one(kind, k) { pages.push({ slots: [{ r: area, kind: kind, step: k, box: {}, view: null, hide: [] }], items: [], style: global }); }
  if (!pages.length) { one('cover'); one('bom'); }
  shown.forEach(function (s, k) { if (!s) one('step', k); });
  return { setup: setup, area: area, pages: pages, own: !!top };
}

/* A step's own camera as [turn, tilt, zoom] in radians, as BrickCraft counts them. */
function camera(step) {
  var v = floats(step.getAttribute('BcView')), D = Math.PI / 180;
  if (v.length === 3) return [v[0] * D, Math.max(-89, Math.min(89, v[1])) * D, Math.max(0.1, Math.min(10, v[2]))];
  var sp = child(step, 'StepPreview');
  if (!sp) return null;
  var get = function (n) { return floats(sp.getAttribute(n) || sp.getAttribute('DefaultCameraControlInfo_' + n)); }, cam = get('cameraAngle'), turn = get('modelAngle');
  if (cam.length !== 2) return null;
  return [Math.PI / 2 + cam[1] + (turn.length === 3 ? turn[1] : 0), Math.max(-1.55, Math.min(1.55, -cam[0])), 1];
}

function slots(template, bars, n, c) {
  var g = GRID[template] || [1, 1], rows = g[0], cols = g[1], out = [], i;
  if (!rows || n > rows * cols) { n = Math.max(1, n); for (i = 0; i < n; i++) out.push([c[0], c[1] + c[3] * i / n, c[2], c[3] / n]); return out; }
  var t = bars.split(/\s+/).filter(Boolean), xs = [], ys = [];
  for (i = 0; i + 3 < t.length; i += 4) { var off = parseFloat(t[i + 3]); if (off === off) (t[i] === 'True' ? xs : ys).push(t[i] === 'True' ? off : 1 - off); }
  function split(k, got) { got.sort(function (a, b) { return a - b; }); if (got.length !== k - 1) { got = []; for (var j = 1; j < k; j++) got.push(j / k); } return [0].concat(got, [1]); }
  xs = split(cols, xs); ys = split(rows, ys);
  function cell(r, q) { return [c[0] + c[2] * xs[q], c[1] + c[3] * ys[r], c[2] * (xs[q + 1] - xs[q]), c[3] * (ys[r + 1] - ys[r])]; }
  for (i = 0; i < rows * cols; i++) out.push(/_Col$/.test(template) ? cell(i % rows, i / rows | 0) : cell(i / cols | 0, i % cols));
  return out;
}

/* What one page draws, in order. m: { title, steps, bom, parts, names: file -> description, colours, words } */
function shapes(l, index, m) {
  var page = l.pages[index], st = page.style, out = [], W = l.setup.w, H = l.setup.h;
  function rect(r, fill, line, w, round) { out.push({ t: 'rect', r: r, fill: fill || 'none', line: line, w: w || 0, round: round || 0 }); }
  function say(x, y, size, s, o) { o = o || {}; out.push({ t: 'text', x: x, y: y, size: size, s: s, bold: o.bold, fill: o.fill || '#000' }); }
  function pic(r, what) { what.t = 'pic'; what.r = r; out.push(what); }
  function name(n) { return m.names[n] || n.replace(/\.dat$/, ''); }
  if (st.fill) rect([0, 0, W, H], rgb(st.fill));
  if (st.border) { var bw = st.border_px / PX, c = l.area; rect([c[0] - bw / 2, c[1] - bw / 2, c[2] + bw, c[3] + bw], 'none', rgb(st.border), bw, st.radius_px / PX); }
  if ((st.sep_cols || st.sep_rows) && page.slots.length > 1) page.slots.forEach(function (A, i) {
    page.slots.slice(i + 1).forEach(function (B) {
      var a = A.r, b = B.r, o = function (p, q, s, t) { return Math.min(q, t) - Math.max(p, s); }, w = st.sep_px / PX, col = rgb(st.sep_color);
      if (st.sep_cols && o(a[1], a[1] + a[3], b[1], b[1] + b[3]) > 1 && Math.abs(b[0] - a[0] - a[2]) < 40 && b[0] > a[0]) { var x = (a[0] + a[2] + b[0]) / 2; out.push({ t: 'line', pts: [[x, Math.max(a[1], b[1])], [x, Math.min(a[1] + a[3], b[1] + b[3])]], w: w, line: col }); }
      if (st.sep_rows && o(a[0], a[0] + a[2], b[0], b[0] + b[2]) > 1 && Math.abs(b[1] - a[1] - a[3]) < 40 && b[1] > a[1]) { var y = (a[1] + a[3] + b[1]) / 2; out.push({ t: 'line', pts: [[Math.max(a[0], b[0]), y], [Math.min(a[0] + a[2], b[0] + b[2]), y]], w: w, line: col }); }
    });
  });
  page.slots.forEach(function (s) {
    var r = s.r;
    if (s.kind === 'step') {
      var step = m.steps[s.step], nh = 60 / PX * 0.72, num = s.box.number || [r[0] + PAD, r[1] + PAD, Math.max(width('00', nh), nh), nh], n = step.parts.length, parts = null, call = null;
      if (n) {
        var per = Math.max(1, Math.floor(r[2] * 0.62 / CELL));
        parts = s.box.parts || [s.hide[0] ? num[0] : num[0] + num[2] + PAD, r[1] + PAD, Math.min(n, per) * CELL + 2 * PAD, Math.ceil(n / per) * (CELL + 4) + 2 * PAD];
      }
      if (step.subs.length) call = s.box.callout || [r[0] + r[2] - PAD - 46, r[1] + PAD, 46, 36];
      var band = Math.max(num[1] + num[3], parts ? parts[1] + parts[3] : 0, call ? call[1] + call[3] : 0) - r[1];
      pic(s.box.picture || (band < r[3] * 0.5 ? [r[0] + PAD, r[1] + band + PAD, r[2] - 2 * PAD, r[3] - band - 2 * PAD] : [r[0] + PAD, r[1] + PAD, r[2] - 2 * PAD, r[3] - 2 * PAD]), { what: 'step', step: s.step, view: s.view });
      if (!s.hide[0]) say(num[0], num[1], num[3], String(s.step + 1), { bold: true });
      if (parts && !s.hide[1]) {
        rect(parts, '#d6efff', '#000', BORDER);
        var row = Math.max(1, Math.floor((parts[2] - 2 * PAD) / CELL));
        step.parts.forEach(function (p, i) {
          var x = parts[0] + PAD + i % row * CELL, y = parts[1] + PAD + (i / row | 0) * (CELL + 4), z = size(name(p[0]));
          pic([x + 1, y, CELL - 2, CELL - 2], { what: 'part', part: p[0], colour: p[1], bg: [214 / 255, 239 / 255, 1] });
          say(x + 1, y + CELL - 1.5, 3.6, p[2] + 'x', { bold: true });
          if (z) say(x + 1, y + CELL + 1.6, 2.8, z, { fill: '#464646' });
        });
      }
      if (call && !s.hide[2]) {
        rect(call, '#fff5da', '#000', BORDER);
        pic([call[0] + 2, call[1] + 2, call[2] - 4, call[3] - 4], { what: 'sub', model: step.subs[0][0], bg: [1, 245 / 255, 218 / 255] });
        if (step.subs.length > 1 || step.subs[0][1] > 1) { var lab = step.subs.map(function (q) { return q[1] + 'x'; }).join(' '); say(call[0] + call[2] - width(lab, 6) - 2, call[1] + call[3] - 8, 6, lab, { bold: true }); }
      }
    } else if (s.kind === 'cover') {
      say(r[0], r[1], 11, m.title, { bold: true });
      say(r[0], r[1] + 14, 4.5, m.words.count(m.parts, m.steps.length));
      pic([r[0], r[1] + 24, r[2], r[3] - 24], { what: 'model' });
    } else if (s.kind === 'bom') {
      var cw = 24, ch = 30, pr = Math.max(1, Math.floor(r[2] / cw)), room = pr * Math.max(1, Math.floor(r[3] / ch)), many = m.bom.length > room;
      m.bom.slice(0, many ? room - 1 : room).forEach(function (p, i) {
        var x = r[0] + i % pr * cw, y = r[1] + (i / pr | 0) * ch, ls = lines(name(p[0]), 22);
        pic([x + 2, y, cw - 4, cw - 6], { what: 'part', part: p[0], colour: p[1], bg: [1, 1, 1] });
        say(x + 2, y + cw - 6, 3.6, p[2] + 'x', { bold: true });
        say(x + 9, y + cw - 5.6, 2.2, p[0].replace(/\.dat$/, '').slice(0, 12), { fill: '#3c3c3c' });
        ls.forEach(function (t, k) { say(x + 2, y + cw - 2.2 + k * 2.8, 2.2, t, { fill: '#282828' }); });
        say(x + 2, y + cw - 2.2 + ls.length * 2.8, 2.2, m.colours[p[1]].name.slice(0, 22), { fill: '#5a5a5a' });
      });
      if (many) say(r[0], r[1] + r[3] - 5, 3.6, m.words.more(m.bom.length - room + 1));
    }
  });
  page.items.forEach(function (it) {
    var r = it.rect, k;
    if (it.kind === 'text') wrap(it.text, r[2], it.size / PX).forEach(function (t, k) { say(r[0], r[1] + k * it.size / PX * 1.25, it.size / PX, t, { bold: it.bold, fill: it.colour }); });
    if (it.kind === 'arrow') out.push({ t: 'line', pts: it.pts, w: it.wide / PX, line: it.colour, head: true });
    if (it.kind === 'image') out.push({ t: 'image', r: r, path: it.path });
    if (it.kind === 'flip') {
      var c = [r[0] + r[2] / 2, r[1] + r[3] / 2], q = Math.min(r[2], r[3]) * 0.38, pts = [];
      for (k = 0; k <= 20; k++) { var a = (200 + 13 * k) * Math.PI / 180; pts.push([c[0] + q * Math.cos(a), c[1] + q * Math.sin(a)]); }
      out.push({ t: 'line', pts: pts, w: Math.max(0.6, q * 0.18), line: '#000', head: true });
    }
    if (it.kind === 'color_guide') {
      rect(r, '#fff', '#000', 0.4);
      var col = Math.max(1, Math.floor((r[3] - 3) / 6));
      (it.colours || []).forEach(function (e, k) { var x = r[0] + 2 + (k / col | 0) * 36, y = r[1] + 2 + k % col * 6; rect([x, y, 4.5, 4.5], rgb(e[0]), '#5a5a5a', 0.2); say(x + 6, y + 0.6, 3.2, String(e[1]).slice(0, 18)); });
    }
    if (it.kind === 'size_guide') {
      rect(r, '#fff', '#000', 0.4);
      var x0 = r[0] + 3, y0 = r[1] + r[3] / 2, th = it.thick || 1, tint = rgb(it.color || [40, 40, 40]);
      rect([x0, y0 - th / 2, it.len, th], tint, '#1e1e1e', 0.15, it.shape === 'beam' ? th / 2 : it.shape === 'block' ? 0.3 : th * 0.2);
      if (it.shape === 'beam') for (k = 0; k < it.holes; k++) rect([x0 + th / 2 + k * 8 - 2.4, y0 - 2.4, 4.8, 4.8], '#f5f5f5', '#1e1e1e', 0.15, 2.4);
      var cc = x0 + it.len + 6;
      rect([cc - 3.2, y0 - 3.2, 6.4, 6.4], '#fff', '#000', 0.3, 3.2);
      say(cc - width(it.label || '', 3.4) / 2, y0 - 1.7, 3.4, it.label || '');
      say(cc + 4.5, y0 - 1.9, 3.8, '1:1');
    }
  });
  var foot = index + 1 + ' / ' + l.pages.length;
  say(W - l.setup.m[2] - width(foot, 3.2), H - l.setup.m[3] / 2 - 1.6, 3.2, foot, { fill: '#5a5a5a' });
  return out;
}

root.Pages = { layout: layout, shapes: shapes, size: size };
})(self);
