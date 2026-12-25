/* BrickCraft's web viewer: draws the model. It draws only when something changes, keeps one copy of
   each part however often it is used, and lowers its sharpness while the model turns if the device
   can't keep up. */
(function (root) {
'use strict';

var VS = '#version 300 es\n' +
  'layout(location=0) in vec3 p; layout(location=1) in vec3 n; layout(location=2) in vec4 c;' +
  'layout(location=3) in vec4 r0; layout(location=4) in vec4 r1; layout(location=5) in vec4 r2;' +
  'layout(location=6) in vec4 ic; layout(location=7) in vec4 ec; layout(location=8) in float st;' +
  'uniform mat4 vp; uniform vec3 drop; uniform float cur; uniform float line;' +
  'out vec3 vn; out vec3 vw; out vec4 vc;' +
  'void main(){ vec4 q=vec4(p,1.); vec3 w=vec3(dot(r0,q),dot(r1,q),dot(r2,q)); if(st==cur) w+=drop;' +
  ' vw=w; vn=vec3(dot(r0.xyz,n),dot(r1.xyz,n),dot(r2.xyz,n)); vc=c.a>0.?c:(line>.5?ec:ic); gl_Position=vp*vec4(w,1.); }';
var FS = '#version 300 es\nprecision highp float;' +
  'in vec3 vn; in vec3 vw; in vec4 vc; uniform vec3 eye; uniform vec3 key; uniform float line; uniform float mask; uniform float ink; out vec4 o;' +
  'void main(){ if(mask>.5){ o=vec4(1.); return; } if(line>.5){ o=vec4(vc.rgb,ink); return; }' +
  ' vec3 e=normalize(eye-vw); vec3 n=vn; float l=length(n); n=l>0.?n/l:e; if(dot(n,e)<0.) n=-n;' +
  ' float k=.60+.34*max(dot(n,key),0.)+.10*max(-n.y,0.);' +
  ' float s=pow(max(dot(n,normalize(key+e)),0.),48.)*.14;' +
  ' o=vec4(min(vc.rgb*k+s,1.),vc.a); }';
var QVS = '#version 300 es\nout vec2 uv; void main(){ vec2 p=vec2(gl_VertexID==1?3.:-1.,gl_VertexID==2?3.:-1.); uv=p*.5+.5; gl_Position=vec4(p,0.,1.); }';
/* A line around the new parts, also where something stands in front of them. */
var QFS = '#version 300 es\nprecision highp float; in vec2 uv; uniform sampler2D t; uniform vec2 px; uniform vec3 col; out vec4 o;' +
  'void main(){ float a=texture(t,uv).r, m=0.; for(int i=0;i<12;i++){ float f=float(i)*.5235988; m+=texture(t,uv+vec2(cos(f),sin(f))*px).r; }' +
  ' o=vec4(col,(1.-a)*smoothstep(0.,3.,m)); }';

function cross(a, b) { return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]; }
function dot(a, b) { return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]; }
function unit(a) { var l = Math.sqrt(dot(a, a)) || 1; return [a[0] / l, a[1] / l, a[2] / l]; }

/* From where the camera looks: the same turn and tilt as in BrickCraft (radians; -y is up). */
function direction(yaw, pitch) { return [Math.cos(pitch) * Math.sin(yaw), -Math.sin(pitch), Math.cos(pitch) * Math.cos(yaw)]; }

function axes(yaw, pitch) {
  var d = direction(yaw, pitch), r = unit(cross([0, -1, 0], d));
  return { d: d, r: r, u: cross(d, r) };
}

var TAN = Math.tan(12 * Math.PI / 180); // half of what is seen from top to bottom

/* The matrix for a camera at `target + d * dist`; shift moves the picture's middle (-1..1). */
function matrix(a, target, dist, aspect, radius, shift, flip) {
  var eye = [target[0] + a.d[0] * dist, target[1] + a.d[1] * dist, target[2] + a.d[2] * dist];
  var near = Math.max(dist - radius, dist * 0.02), far = dist + radius, f = 1 / TAN, fx = f / aspect, fy = flip ? -f : f;
  var A = (far + near) / (near - far), B = 2 * far * near / (near - far), sx = shift ? shift[0] : 0, sy = shift ? shift[1] : 0;
  var tx = -dot(a.r, eye), ty = -dot(a.u, eye), tz = -dot(a.d, eye), m = new Float32Array(16);
  for (var i = 0; i < 4; i++) {
    var x = i < 3 ? a.r[i] : tx, y = i < 3 ? a.u[i] : ty, z = i < 3 ? a.d[i] : tz;
    m[i * 4] = fx * x - sx * z;
    m[i * 4 + 1] = fy * y - (flip ? -sy : sy) * z;
    m[i * 4 + 2] = A * z + (i === 3 ? B : 0);
    m[i * 4 + 3] = -z;
  }
  return { m: m, eye: eye };
}

function View(canvas) {
  this.canvas = canvas;
  this.scenes = [];
  this.scene = null;
  this.step = 0;
  this.yaw = 0.6; this.pitch = 0.5; this.zoom = 1; this.pan = [0, 0, 0];
  this.centre = [0, 0, 0]; this.dist = 1000; this.lift = 0; this.radius = 500;
  this.inset = [0, 0, 0, 0]; // top, right, bottom, left: what lies over the picture
  this.stage = [0.886, 0.925, 0.933];
  this.outline = true;
  this.drop = 0; this.dropBy = [0, -1, 0];
  this.level = 0;
  this.anim = null; this.spin = null; this.frame = 0; this.lastDraw = 0; this.slow = 0; this.moving = 0; this.settle = 0;
  this.ratio = 1;
  this.onstep = null;
  var self = this;
  canvas.addEventListener('webglcontextlost', function (e) { e.preventDefault(); self.gl = null; });
  canvas.addEventListener('webglcontextrestored', function () { self.setup(); self.upload(); self.redraw(); });
  this.ok = this.setup();
  this.controls();
}

var P = View.prototype;

P.setup = function () {
  var gl = this.canvas.getContext('webgl2', { antialias: true, alpha: false, powerPreference: 'high-performance', preserveDrawingBuffer: false });
  if (!gl) return false;
  this.gl = gl;
  function program(v, f) {
    var p = gl.createProgram();
    [[gl.VERTEX_SHADER, v], [gl.FRAGMENT_SHADER, f]].forEach(function (s) {
      var o = gl.createShader(s[0]);
      gl.shaderSource(o, s[1]); gl.compileShader(o);
      if (!gl.getShaderParameter(o, gl.COMPILE_STATUS) && !gl.isContextLost()) throw new Error(gl.getShaderInfoLog(o));
      gl.attachShader(p, o);
    });
    gl.linkProgram(p);
    var u = {}, n = gl.getProgramParameter(p, gl.ACTIVE_UNIFORMS) || 0;
    for (var i = 0; i < n; i++) { var a = gl.getActiveUniform(p, i); u[a.name] = gl.getUniformLocation(p, a.name); }
    return { p: p, u: u };
  }
  this.main = program(VS, FS);
  this.ring = program(QVS, QFS);
  this.empty = gl.createVertexArray();
  this.mask = null; this.shot = null;
  gl.enable(gl.DEPTH_TEST);
  gl.depthFunc(gl.LEQUAL);
  gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
  return true;
};

/* Takes a model as worker.js sends it. */
P.load = function (model) {
  this.free();
  this.geos = model.geos;
  this.scenes = model.scenes;
  this.upload();
};

P.free = function () {
  var gl = this.gl;
  if (!gl || !this.geos) return;
  this.geos.forEach(function (g) { if (g.gl) { gl.deleteBuffer(g.gl.v); gl.deleteBuffer(g.gl.i); gl.deleteBuffer(g.gl.l); g.gl = null; } });
  this.scenes.forEach(function (s) { s.groups.forEach(drop); });
  function drop(g) { if (g.gl) { gl.deleteBuffer(g.gl.b); gl.deleteVertexArray(g.gl.tri); gl.deleteVertexArray(g.gl.line); gl.deleteVertexArray(g.gl.newTri); g.gl = null; } }
  this.geos = null; this.scenes = []; this.scene = null;
};

P.upload = function () {
  if (!this.geos) return;
  this.geos.forEach(function (g) { g.gl = null; });
  this.scenes.forEach(function (s) { s.groups.forEach(function (g) { g.gl = null; }); });
};

/* A part's faces and edges go to the graphics chip when they are first drawn. */
P.geo = function (g) {
  if (g.gl) return g.gl;
  var gl = this.gl, n = g.pos.length / 3, b = new ArrayBuffer(n * 20), f = new Float32Array(b), c = new Int8Array(b), u = new Uint8Array(b), i, k;
  for (i = 0; i < n; i++) {
    for (k = 0; k < 3; k++) f[i * 5 + k] = g.pos[i * 3 + k];
    for (k = 0; k < 4; k++) { c[i * 20 + 12 + k] = g.nrm[i * 4 + k]; u[i * 20 + 16 + k] = g.col[i * 4 + k]; }
  }
  var m = g.line.length / 3, lb = new ArrayBuffer(m * 16), lf = new Float32Array(lb), lu = new Uint8Array(lb);
  for (i = 0; i < m; i++) {
    for (k = 0; k < 3; k++) lf[i * 4 + k] = g.line[i * 3 + k];
    for (k = 0; k < 4; k++) lu[i * 16 + 12 + k] = g.lineCol[i * 4 + k];
  }
  gl.bindVertexArray(null);
  var v = gl.createBuffer(), ix = gl.createBuffer(), l = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, v); gl.bufferData(gl.ARRAY_BUFFER, b, gl.STATIC_DRAW);
  gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, ix); gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, g.idx, gl.STATIC_DRAW);
  gl.bindBuffer(gl.ARRAY_BUFFER, l); gl.bufferData(gl.ARRAY_BUFFER, lb, gl.STATIC_DRAW);
  return g.gl = { v: v, i: ix, l: l, n: g.idx.length, solid: g.solid, lines: m, type: g.idx.BYTES_PER_ELEMENT === 2 ? gl.UNSIGNED_SHORT : gl.UNSIGNED_INT };
};

/* Tells the graphics chip where the places of a group's parts are kept, starting with the first-th. */
P.places = function (buffer, first) {
  var gl = this.gl, o = first * 60, k;
  gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
  for (k = 0; k < 3; k++) { gl.enableVertexAttribArray(3 + k); gl.vertexAttribPointer(3 + k, 4, gl.FLOAT, false, 60, o + k * 16); gl.vertexAttribDivisor(3 + k, 1); }
  gl.enableVertexAttribArray(6); gl.vertexAttribPointer(6, 4, gl.UNSIGNED_BYTE, true, 60, o + 48); gl.vertexAttribDivisor(6, 1);
  gl.enableVertexAttribArray(7); gl.vertexAttribPointer(7, 4, gl.UNSIGNED_BYTE, true, 60, o + 52); gl.vertexAttribDivisor(7, 1);
  gl.enableVertexAttribArray(8); gl.vertexAttribPointer(8, 1, gl.FLOAT, false, 60, o + 56); gl.vertexAttribDivisor(8, 1);
};

P.faces = function (geo) {
  var gl = this.gl;
  gl.bindBuffer(gl.ARRAY_BUFFER, geo.v);
  gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 20, 0);
  gl.enableVertexAttribArray(1); gl.vertexAttribPointer(1, 3, gl.BYTE, true, 20, 12);
  gl.enableVertexAttribArray(2); gl.vertexAttribPointer(2, 4, gl.UNSIGNED_BYTE, true, 20, 16);
  gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, geo.i);
};

P.group = function (g) {
  if (g.gl) return g.gl;
  var gl = this.gl, geo = this.geo(this.geos[g.geo]), n = g.count, b = new ArrayBuffer(n * 60), f = new Float32Array(b), u = new Uint8Array(b);
  for (var i = 0; i < n; i++) {
    f.set(g.mat.subarray(i * 12, i * 12 + 12), i * 15);
    u.set(g.col.subarray(i * 8, i * 8 + 8), i * 60 + 48);
    f[i * 15 + 14] = g.step[i];
  }
  var buffer = gl.createBuffer(), tri = gl.createVertexArray(), line = gl.createVertexArray(), nt = gl.createVertexArray();
  gl.bindVertexArray(tri);
  this.faces(geo);
  gl.bindBuffer(gl.ARRAY_BUFFER, buffer); gl.bufferData(gl.ARRAY_BUFFER, b, gl.STATIC_DRAW);
  this.places(buffer, 0);
  gl.bindVertexArray(line);
  gl.bindBuffer(gl.ARRAY_BUFFER, geo.l);
  gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 16, 0);
  gl.enableVertexAttribArray(2); gl.vertexAttribPointer(2, 4, gl.UNSIGNED_BYTE, true, 16, 12);
  this.places(buffer, 0);
  gl.bindVertexArray(nt);
  this.faces(geo);
  gl.bindVertexArray(null);
  return g.gl = { b: buffer, tri: tri, line: line, newTri: nt, geo: geo, from: -1 };
};

/* How many of a group's parts are there up to a step. */
function upTo(g, step) {
  var a = 0, b = g.count;
  while (a < b) { var m = a + b >> 1; if (g.step[m] <= step) a = m + 1; else b = m; }
  return a;
}

/* Draws scene s up to a step into what is bound now. */
P.paint = function (s, step, cam, w, h, o) {
  var gl = this.gl, u = this.main.u, self = this, i, g, n, k;
  gl.viewport(0, 0, w, h);
  gl.depthMask(true); gl.disable(gl.BLEND);
  gl.clearColor(o.bg[0], o.bg[1], o.bg[2], 1);
  gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
  gl.useProgram(this.main.p);
  gl.uniformMatrix4fv(u.vp, false, cam.m);
  gl.uniform3fv(u.eye, cam.eye);
  gl.uniform3fv(u.key, cam.key);
  gl.uniform1f(u.cur, step);
  var off = o.drop || [0, 0, 0];
  gl.uniform3fv(u.drop, off);
  gl.uniform1f(u.mask, 0);
  var see = [];
  for (i = 0; i < s.groups.length; i++) { g = s.groups[i]; n = upTo(g, step); if (n) see.push([g, this.group(g), n]); }
  function faces(glass) {
    for (k = 0; k < see.length; k++) {
      var q = see[k][1], c = see[k][2], whole = see[k][0].glass, from = glass ? (whole ? 0 : q.geo.solid) : 0, to = glass ? q.geo.n : whole ? 0 : q.geo.solid;
      if (to <= from) continue;
      gl.bindVertexArray(q.tri);
      gl.drawElementsInstanced(gl.TRIANGLES, to - from, q.geo.type, from * (q.geo.type === gl.UNSIGNED_SHORT ? 2 : 4), c);
    }
  }
  gl.uniform1f(u.line, 0);
  gl.enable(gl.POLYGON_OFFSET_FILL); gl.polygonOffset(1, 1);
  faces(false);
  gl.disable(gl.POLYGON_OFFSET_FILL);
  if (!o.plain) {
    gl.uniform1f(u.line, 1);
    // Seen from far, lines would cover the colours: they fade.
    var ink = Math.max(0.12, Math.min(1, cam.scale * 1.1));
    gl.uniform1f(u.ink, ink);
    if (ink < 1) gl.enable(gl.BLEND);
    for (k = 0; k < see.length; k++) if (see[k][1].geo.lines) { gl.bindVertexArray(see[k][1].line); gl.drawArraysInstanced(gl.LINES, 0, see[k][1].geo.lines, see[k][2]); }
    gl.uniform1f(u.line, 0);
    gl.disable(gl.BLEND);
  }
  gl.enable(gl.BLEND); gl.depthMask(false);
  faces(true);
  gl.disable(gl.BLEND); gl.depthMask(true);
  gl.bindVertexArray(null);

  if (!o.outline) return;
  // Only the new parts, white on black; then a line where the white ends.
  var any = false, target = gl.getParameter(gl.FRAMEBUFFER_BINDING), red = false;
  if (!this.mask || this.mask.w !== w || this.mask.h !== h) this.mask = this.layer(this.mask, w, h);
  for (k = 0; k < see.length; k++) {
    g = see[k][0]; n = see[k][2];
    var first = upTo(g, step - 1);
    if (first >= n) continue;
    if (!any) {
      any = true;
      gl.bindFramebuffer(gl.FRAMEBUFFER, this.mask.fb);
      gl.clearColor(0, 0, 0, 1); gl.clear(gl.COLOR_BUFFER_BIT); gl.disable(gl.DEPTH_TEST);
      gl.uniform1f(u.mask, 1);
    }
    for (i = first; i < n; i++) { var r = g.col[i * 8], gr = g.col[i * 8 + 1], bl = g.col[i * 8 + 2]; if (r > 120 && r > gr * 2 && r > bl * 2) red = true; }
    var q = see[k][1];
    gl.bindVertexArray(q.newTri);
    if (q.from !== first) { self.places(q.b, first); q.from = first; }
    gl.drawElementsInstanced(gl.TRIANGLES, q.geo.n, q.geo.type, 0, n - first);
  }
  gl.enable(gl.DEPTH_TEST);
  if (!any) return;
  gl.bindFramebuffer(gl.FRAMEBUFFER, target);
  gl.useProgram(this.ring.p);
  gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_2D, this.mask.tex);
  gl.uniform1i(this.ring.u.t, 0);
  gl.uniform2f(this.ring.u.px, o.wide / w, o.wide / h);
  // Red like in the printed pages; blue when the new parts themselves are red.
  gl.uniform3fv(this.ring.u.col, red ? [0.08, 0.45, 0.85] : [0.88, 0, 0]);
  gl.bindVertexArray(this.empty);
  gl.disable(gl.DEPTH_TEST); gl.enable(gl.BLEND);
  gl.drawArrays(gl.TRIANGLES, 0, 3);
  gl.enable(gl.DEPTH_TEST); gl.disable(gl.BLEND);
  gl.bindVertexArray(null);
};

P.layer = function (old, w, h) {
  var gl = this.gl;
  if (old) { gl.deleteFramebuffer(old.fb); gl.deleteTexture(old.tex); }
  var t = gl.createTexture(), fb = gl.createFramebuffer(), before = gl.getParameter(gl.FRAMEBUFFER_BINDING);
  gl.bindTexture(gl.TEXTURE_2D, t);
  gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA8, w, h);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR); gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE); gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  gl.bindFramebuffer(gl.FRAMEBUFFER, fb);
  gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, t, 0);
  gl.bindFramebuffer(gl.FRAMEBUFFER, before);
  return { fb: fb, tex: t, w: w, h: h };
};

function light(a) { return unit([a.d[0] * 0.75 - a.r[0] * 0.45 + a.u[0] * 0.55, a.d[1] * 0.75 - a.r[1] * 0.45 + a.u[1] * 0.55, a.d[2] * 0.75 - a.r[2] * 0.45 + a.u[2] * 0.55]); }

/* The middle, half sizes and reach of a scene up to a step. */
function frame(s, step) {
  var b = s.bounds, o = Math.min(step, s.steps - 1) * 6;
  if (!(b[o] < b[o + 3])) return { c: [0, 0, 0], h: [20, 20, 20], r: 40 };
  var c = [], h = [];
  for (var k = 0; k < 3; k++) { c.push((b[o + k] + b[o + 3 + k]) / 2); h.push(Math.max(1, (b[o + 3 + k] - b[o + k]) / 2)); }
  return { c: c, h: h, r: Math.sqrt(dot(h, h)) };
}

/* How near the camera can come so that all points [x, y, z] are in the picture, and how far the
   picture's middle then moves (things near the camera look bigger, so the middle isn't the middle). */
function near(points, tx, ty) {
  var a = 1, b = 1, i, far = 0;
  for (i = 0; i < points.length; i++) far = Math.max(far, points[i][2]);
  function look(d) {
    var o = { x0: 1e9, x1: -1e9, y0: 1e9, y1: -1e9 };
    for (var i = 0; i < points.length; i++) { var p = points[i], k = 1 / (d - p[2]); o.x0 = Math.min(o.x0, p[0] * k); o.x1 = Math.max(o.x1, p[0] * k); o.y0 = Math.min(o.y0, p[1] * k); o.y1 = Math.max(o.y1, p[1] * k); }
    return o;
  }
  a = far * 1.001 + 1; b = a * 2 + 1000;
  function fits(d) { var o = look(d); return o.x1 - o.x0 <= 2 * tx && o.y1 - o.y0 <= 2 * ty; }
  while (!fits(b) && b < 1e8) b *= 2;
  for (i = 0; i < 22; i++) { var m = (a + b) / 2; if (fits(m)) b = m; else a = m; }
  var o = look(b);
  return { dist: b, x: (o.x0 + o.x1) / 2, y: (o.y0 + o.y1) / 2 };
}

/* The live view: room for the round tin the model fits in, so that it never runs out of the picture
   whichever way it is turned. */
P.fit = function (f, pitch, aspect, shareX, shareY) {
  var wide = Math.sqrt(f.h[0] * f.h[0] + f.h[2] * f.h[2]), c = Math.cos(pitch), s = Math.sin(pitch), points = [];
  for (var i = 0; i < 24; i++) {
    var a = i * Math.PI / 12, x = Math.sin(a) * wide, n = Math.cos(a) * wide;
    for (var k = -1; k < 2; k += 2) points.push([x, -k * f.h[1] * c - n * s, n * c - k * f.h[1] * s]);
  }
  var o = near(points, TAN * aspect * shareX * 0.95, TAN * shareY * 0.95);
  return { dist: o.dist, lift: o.y / TAN };
};

/* ---- The live picture. */

P.room = function () {
  var w = this.canvas.clientWidth || 1, h = this.canvas.clientHeight || 1, i = this.inset;
  return { w: w, h: h, x: Math.max(0.3, (w - i[1] - i[3]) / w), y: Math.max(0.3, (h - i[0] - i[2]) / h), shift: [(i[3] - i[1]) / w, (i[2] - i[0]) / h] };
};

P.aim = function () {
  var f = frame(this.scene, this.step), q = this.room();
  var a = this.fit(f, this.pitch, q.w / q.h, q.x, q.y);
  return { centre: f.c, radius: f.r, dist: a.dist, lift: a.lift };
};

/* Shows a scene up to a step. o: { view: [yaw, pitch] to turn to, still: no movement, home: forget turn and zoom } */
P.show = function (k, step, o) {
  o = o || {};
  var other = this.scene !== this.scenes[k], before = other ? -1 : this.step, self = this;
  this.scene = this.scenes[k];
  this.step = step;
  if (other || o.home) { this.zoom = 1; this.pan = [0, 0, 0]; this.turned = false; }
  var a = this.scene.added, i = step * 6, to = this.aim(), from = { centre: this.centre, dist: this.dist, lift: this.lift, yaw: this.yaw, pitch: this.pitch, pan: this.pan }, view = o.view && !this.turned ? o.view : null, turn = 0;
  if (view) {
    turn = ((view[0] - from.yaw) % (2 * Math.PI) + 3 * Math.PI) % (2 * Math.PI) - Math.PI;
    var keep = this.pitch;
    this.pitch = view[1]; to = this.aim(); this.pitch = keep;
  }
  // Closer in, the picture moves to where the new parts go.
  var pan = [0, 0, 0];
  if (this.zoom > 1.25 && a[i] < a[i + 3]) for (var c = 0; c < 3; c++) pan[c] = ((a[i + c] + a[i + 3 + c]) / 2 - to.centre[c]) * Math.min(1, (this.zoom - 1.25) * 2);
  else if (!o.home && !other && this.zoom <= 1.25) pan = [0, 0, 0];
  this.dropBy = this.way(step, before);
  this.spin = null;
  if (o.still || other || !this.lastDraw) {
    this.centre = to.centre; this.dist = to.dist; this.lift = to.lift; this.radius = to.radius; this.pan = pan; this.drop = 0;
    if (view) { this.yaw = view[0]; this.pitch = view[1]; }
    this.anim = null;
    if (!o.still && !o.quiet && before < step && step > 0 && !other) this.drop = 1;
    this.redraw();
    return;
  }
  var start = 0, falls = before < step && !o.quiet;
  this.radius = Math.max(this.radius, to.radius);
  this.anim = function (now) {
    if (!start) start = now;
    var t = Math.min(1, (now - start) / 420), e = 1 - Math.pow(1 - t, 3);
    for (var q = 0; q < 3; q++) { self.centre[q] = from.centre[q] + (to.centre[q] - from.centre[q]) * e; self.pan[q] = from.pan[q] + (pan[q] - from.pan[q]) * e; }
    self.dist = from.dist + (to.dist - from.dist) * e; self.lift = from.lift + (to.lift - from.lift) * e;
    if (view) { self.yaw = from.yaw + turn * e; self.pitch = from.pitch + (view[1] - from.pitch) * e; }
    self.drop = falls ? Math.pow(1 - t, 3) : 0;
    if (t >= 1) { self.radius = to.radius; self.anim = null; }
  };
  this.centre = from.centre.slice(); this.pan = from.pan.slice();
  if (falls) this.drop = 1;
  this.redraw();
};

/* From which side new parts come in: from above, unless they clearly go on another side. */
P.way = function (step, before) {
  var s = this.scene, a = s.added, b = s.bounds, i = step * 6, up = [0, -1, 0];
  if (step === 0 || before >= step || !(a[i] < a[i + 3]) || !(b[i - 6] < b[i - 3])) return up.map(function (v) { return v * 60; });
  var best = 0, by = up, reach = 0;
  for (var k = 0; k < 3; k++) {
    var half = Math.max(8, (b[i - 3 + k] - b[i - 6 + k]) / 2), d = ((a[i + k] + a[i + 3 + k]) - (b[i - 6 + k] + b[i - 3 + k])) / 2 / half;
    if (k === 1 && d < 0) d *= 1.6; // above
    if (Math.abs(d) > best) { best = Math.abs(d); by = [0, 0, 0]; by[k] = d < 0 ? -1 : 1; }
    reach = Math.max(reach, half);
  }
  if (best < 0.55) by = up;
  var far = Math.max(30, Math.min(160, reach * 0.5));
  return by.map(function (v) { return v * far; });
};

P.camera = function (w, h, flip) {
  var a = axes(this.yaw, this.pitch), t = [], q = this.room();
  for (var k = 0; k < 3; k++) t.push(this.centre[k] + this.pan[k]);
  q.shift[1] -= this.lift * this.zoom;
  var c = matrix(a, t, this.dist / this.zoom, w / h, this.radius * 1.3 + 200 + Math.sqrt(dot(this.pan, this.pan)), q.shift, flip);
  c.key = light(a); c.scale = h / (2 * TAN * this.dist / this.zoom);
  return c;
};

P.redraw = function () {
  var self = this;
  if (this.frame || this.hidden) return;
  this.frame = requestAnimationFrame(function (now) { self.frame = 0; self.draw(now); });
};

var SHARP = [1, 0.75, 0.55, 0.45];

P.draw = function (now) {
  if (!this.gl || !this.scene || this.hidden) return;
  var busy = !!(this.anim || this.spin || this.dragging), gap = now - this.lastDraw;
  if (this.anim) this.anim(now);
  if (this.spin) {
    var dt = Math.min(40, gap || 16), s = this.spin, slower = Math.pow(0.994, dt);
    this.turn(s[0] * dt, s[1] * dt);
    s[0] *= slower; s[1] *= slower;
    if (Math.abs(s[0]) + Math.abs(s[1]) < 0.00004) this.spin = null;
  }
  // Can the device keep up? Only gaps while something moves say so.
  if (busy && this.wasBusy) {
    if (gap > 26) this.slow += gap < 1000 ? Math.min(4, gap / 40) : 0; else if (gap < 19) this.slow = Math.max(0, this.slow - 0.25);
    if (this.slow > 4 && this.level < 3) { this.level += gap > 70 && this.level < 2 ? 2 : 1; this.slow = 0; }
  } else this.slow = 0;
  this.wasBusy = busy;
  this.lastDraw = now;
  var level = busy ? this.level : 0, ratio = Math.min(root.devicePixelRatio || 1, 2) * SHARP[level];
  var w = Math.max(1, Math.round(this.canvas.clientWidth * ratio)), h = Math.max(1, Math.round(this.canvas.clientHeight * ratio));
  if (this.canvas.width !== w || this.canvas.height !== h) { this.canvas.width = w; this.canvas.height = h; }
  var gl = this.gl, d = this.drop;
  gl.bindFramebuffer(gl.FRAMEBUFFER, null);
  this.paint(this.scene, this.step, this.camera(w, h), w, h, { bg: this.stage, plain: level > 2, drop: d ? [this.dropBy[0] * d, this.dropBy[1] * d, this.dropBy[2] * d] : null, outline: this.outline && level < 3 && this.step >= 0 && this.scene.steps > 1, wide: 2.2 * ratio, plain: level === 3 });
  if (this.drop && !this.anim) { this.drop = 0; this.redraw(); }
  var self = this;
  clearTimeout(this.settle);
  if (this.anim || this.spin) this.redraw();
  else if (busy) this.settle = setTimeout(function () { if (!self.dragging) { self.wasBusy = false; self.redraw(); } }, 90);
};

/* The side that faces you goes where the mouse or the finger goes, as in BrickCraft. */
P.turn = function (dx, dy) {
  this.yaw += dx;
  this.pitch = Math.max(-1.45, Math.min(1.45, this.pitch + dy));
  this.turned = true;
  if (!this.anim) { var a = this.aim(); this.dist = a.dist; this.lift = a.lift; }
};

P.zoomBy = function (k) { this.zoom = Math.max(0.4, Math.min(14, this.zoom * k)); };

P.slide = function (dx, dy) {
  var a = axes(this.yaw, this.pitch), k = 2 * this.dist / this.zoom * TAN / (this.canvas.clientHeight || 1), far = this.radius * 1.2;
  for (var i = 0; i < 3; i++) this.pan[i] = Math.max(-far, Math.min(far, this.pan[i] + (-a.r[i] * dx + a.u[i] * dy) * k));
};

/* One finger or the mouse turns, two fingers zoom and move; the wheel zooms, the right button moves. */
P.controls = function () {
  var self = this, c = this.canvas, on = new Map(), last = 0, speed = [0, 0], gap = 0, mid = null, tapped = 0;
  function spread() { var p = Array.from(on.values()); return p.length < 2 ? null : { d: Math.hypot(p[0].x - p[1].x, p[0].y - p[1].y), x: (p[0].x + p[1].x) / 2, y: (p[0].y + p[1].y) / 2 }; }
  c.addEventListener('pointerdown', function (e) {
    if (!self.scene) return;
    try { c.setPointerCapture(e.pointerId); } catch (x) { /* a test's made-up finger */ }
    on.set(e.pointerId, { x: e.clientX, y: e.clientY, move: e.button === 2 || e.button === 1 || e.shiftKey, x0: e.clientX, y0: e.clientY });
    self.spin = null; self.dragging = true; speed = [0, 0]; mid = spread(); last = e.timeStamp;
  });
  c.addEventListener('pointermove', function (e) {
    var p = on.get(e.pointerId);
    if (!p) return;
    var dx = e.clientX - p.x, dy = e.clientY - p.y;
    p.x = e.clientX; p.y = e.clientY;
    if (on.size === 1) {
      if (p.move) self.slide(dx, dy);
      else {
        self.turn(dx * 0.0085, dy * 0.0085);
        var dt = Math.max(1, e.timeStamp - last);
        speed = [speed[0] * 0.6 + dx * 0.0085 / dt * 0.4, speed[1] * 0.6 + dy * 0.0085 / dt * 0.4];
      }
    } else if (on.size === 2) {
      var s = spread();
      if (mid && mid.d > 0) { self.zoomBy(s.d / mid.d); self.slide(s.x - mid.x, s.y - mid.y); self.turned = true; }
      mid = s; speed = [0, 0];
    }
    last = e.timeStamp;
    self.redraw();
  });
  function up(e) {
    var p = on.get(e.pointerId);
    if (!p) return;
    on.delete(e.pointerId);
    mid = spread();
    if (on.size) return;
    self.dragging = false;
    var still = Math.hypot(e.clientX - p.x0, e.clientY - p.y0) < 8;
    if (still && e.type === 'pointerup') {
      if (e.timeStamp - tapped < 320) { self.home(); tapped = 0; } else tapped = e.timeStamp;
    } else if (e.timeStamp - last < 60 && !p.move && Math.abs(speed[0]) + Math.abs(speed[1]) > 0.0004 && !calm()) self.spin = speed;
    self.redraw();
  }
  c.addEventListener('pointerup', up);
  c.addEventListener('pointercancel', up);
  c.addEventListener('contextmenu', function (e) { e.preventDefault(); });
  c.addEventListener('wheel', function (e) {
    e.preventDefault();
    self.zoomBy(Math.exp(-e.deltaY * (e.deltaMode ? 0.05 : 0.0015)));
    self.redraw();
  }, { passive: false });
  // Older iPads still zoom the whole page with two fingers unless told not to.
  ['gesturestart', 'touchmove'].forEach(function (n) { c.addEventListener(n, function (e) { e.preventDefault(); }, { passive: false }); });
};

function calm() { return root.matchMedia && root.matchMedia('(prefers-reduced-motion: reduce)').matches; }

P.home = function () { this.turned = false; this.show(this.scenes.indexOf(this.scene), this.step, { home: true, view: this.homeView || [0.6, 0.5], quiet: true, still: calm() }); };

/* ---- Pictures for the pages and the parts lists. */

/* Draws a scene into a canvas of its own. o: { yaw, pitch, zoom, outline, bg, step } */
P.picture = function (s, w, h, o) {
  var gl = this.gl;
  if (!gl || gl.isContextLost()) return null;
  w = Math.max(8, Math.round(w)); h = Math.max(8, Math.round(h));
  var a = axes(o.yaw, o.pitch), step = o.step === undefined ? s.steps - 1 : o.step, f = frame(s, step), aspect = w / h, zoom = o.zoom || 1;
  // As close as all eight corners allow from this side.
  var points = [], t = f.c.slice(), q, k;
  for (q = 0; q < 8; q++) { var p = [q & 1 ? f.h[0] : -f.h[0], q & 2 ? f.h[1] : -f.h[1], q & 4 ? f.h[2] : -f.h[2]]; points.push([dot(a.r, p), dot(a.u, p), dot(a.d, p)]); }
  var o1 = near(points, TAN * aspect * 0.94, TAN * 0.94), dist = o1.dist / zoom;
  if (zoom > 1 && s.added[step * 6] < s.added[step * 6 + 3]) for (k = 0; k < 3; k++) t[k] += ((s.added[step * 6 + k] + s.added[step * 6 + 3 + k]) / 2 - t[k]) * Math.min(1, zoom - 1);
  var direct = !!this.hidden, out = document.createElement('canvas'), cam = matrix(a, t, dist, aspect, f.r * 1.5 + 200, [-o1.x / (TAN * aspect) * zoom, -o1.y / TAN * zoom], !direct), look = { bg: o.bg || [1, 1, 1], outline: o.outline, wide: Math.max(1.4, Math.min(w, h) / 260), plain: false };
  out.width = w; out.height = h;
  cam.key = light(a); cam.scale = h / (2 * TAN * dist);
  if (direct) {
    // Nobody sees the live canvas now: draw there and copy, which never has to wait for the graphics chip.
    var L = this.canvas;
    if (L.width < w || L.height < h) { L.width = Math.max(L.width, w); L.height = Math.max(L.height, h); }
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    this.paint(s, step, cam, w, h, look);
    out.getContext('2d').drawImage(L, 0, L.height - h, w, h, 0, 0, w, h);
    return out;
  }
  var S = this.shot;
  if (!S || S.w !== w || S.h !== h) {
    if (S) { gl.deleteRenderbuffer(S.c); gl.deleteRenderbuffer(S.d); gl.deleteFramebuffer(S.ms); }
    var c = gl.createRenderbuffer(), d = gl.createRenderbuffer(), ms = gl.createFramebuffer(), n = Math.min(4, gl.getParameter(gl.MAX_SAMPLES));
    gl.bindRenderbuffer(gl.RENDERBUFFER, c); gl.renderbufferStorageMultisample(gl.RENDERBUFFER, n, gl.RGBA8, w, h);
    gl.bindRenderbuffer(gl.RENDERBUFFER, d); gl.renderbufferStorageMultisample(gl.RENDERBUFFER, n, gl.DEPTH_COMPONENT24, w, h);
    gl.bindFramebuffer(gl.FRAMEBUFFER, ms);
    gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.RENDERBUFFER, c);
    gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.RENDERBUFFER, d);
    S = this.shot = { w: w, h: h, c: c, d: d, ms: ms, out: this.layer(S && S.out, w, h) };
  }
  gl.bindFramebuffer(gl.FRAMEBUFFER, S.ms);
  this.paint(s, step, cam, w, h, look);
  gl.bindFramebuffer(gl.READ_FRAMEBUFFER, S.ms); gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, S.out.fb);
  gl.blitFramebuffer(0, 0, w, h, 0, 0, w, h, gl.COLOR_BUFFER_BIT, gl.NEAREST);
  gl.bindFramebuffer(gl.FRAMEBUFFER, S.out.fb);
  var data = new ImageData(w, h);
  gl.readPixels(0, 0, w, h, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(data.data.buffer));
  gl.bindFramebuffer(gl.FRAMEBUFFER, null);
  out.getContext('2d').putImageData(data, 0, 0);
  return out;
};

/* One part in one colour, seen like in a parts list. */
P.part = function (geo, colour, size, bg) {
  var g = this.geos[geo], b = g.box, col = new Uint8Array(8);
  col.set(colour.rgba); col.set(colour.edge, 4); col[7] = 255;
  var s = { steps: 1, bounds: new Float32Array(b), added: new Float32Array(b), groups: [{ geo: geo, glass: colour.rgba[3] < 255, count: 1, mat: new Float32Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]), col: col, step: new Float32Array(1) }] };
  var out = this.picture(s, size, size, { yaw: 0.6, pitch: 0.5, bg: bg }), q = s.groups[0].gl, gl = this.gl;
  if (q && gl) { gl.deleteBuffer(q.b); gl.deleteVertexArray(q.tri); gl.deleteVertexArray(q.line); gl.deleteVertexArray(q.newTri); }
  return out;
};

root.View = View;
View.calm = calm;
})(self);
