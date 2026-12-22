//! Flexible parts: cables, ribbed hoses, strings and rubber bands, bent between two points.
//! Each one is made as its own LDraw part (`bc-flex-<hash>.dat`, colour 16 so it takes the
//! colour it is placed in) and travels inside the model's .io like a Brick Creator part.
//! LDraw axes: y points down, so a sagging cable bends towards +y.

use glam::{Mat4, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlexKind {
    /// A round electric cable (about 4 mm thick).
    Cable,
    /// A ribbed Technic hose.
    Hose,
    /// A thin string or thread.
    String,
    /// A rubber band or belt looped round two axles or pulleys.
    Band,
    /// A flat cable with an RJ11 plug on each end, run between two RJ11 sockets.
    Rj11,
    /// A servo's brown, red and yellow wires with a black 3-pin plug, from the servo to a port.
    Servo,
    /// A DC motor's red and black wires with a cream 2-pin plug, from the motor to a port.
    Motor,
    /// Black, red and yellow wires with a black 3-pin plug on each end, between two 3-pin ports.
    ThreePin,
    /// Black, red, yellow and white wires (G, V, SCL, SDA) with a black 4-pin plug on each end,
    /// between two I2C connections: a screen's pins, a board's pins or header.
    FourPin,
    /// LEGO MINDSTORMS' flat cable with a plug on each end, between two EV3 or NXT sockets.
    Ev3,
    /// A WeDo 2.0 or SPIKE motor's or sensor's ribbon and plug (Powered Up), to a port on a hub.
    PoweredUp,
    /// A Power Functions motor's ribbon with its 2 x 2 plug, onto a port or another plug.
    PowerFunctions,
}

impl FlexKind {
    pub const ALL: [FlexKind; 12] = [FlexKind::Cable, FlexKind::Hose, FlexKind::String, FlexKind::Band, FlexKind::Rj11, FlexKind::Servo, FlexKind::Motor, FlexKind::ThreePin, FlexKind::FourPin,
        FlexKind::Ev3, FlexKind::PoweredUp, FlexKind::PowerFunctions];

    pub fn label(self) -> &'static str {
        match self {
            FlexKind::Cable => "Cable",
            FlexKind::Hose => "Hose",
            FlexKind::String => "String",
            FlexKind::Band => "Rubber band",
            FlexKind::Rj11 => "RJ11 cable",
            FlexKind::Servo => "Servo cable",
            FlexKind::Motor => "Motor cable",
            FlexKind::ThreePin => "3-pin cable",
            FlexKind::FourPin => "4-pin cable",
            FlexKind::Ev3 => "EV3 cable",
            FlexKind::PoweredUp => "WeDo 2.0 / SPIKE cable",
            FlexKind::PowerFunctions => "Power Functions cable",
        }
    }

    /// The tube's radius (LDU).
    pub fn radius(self) -> f32 {
        match self {
            FlexKind::Cable => 5.0,
            FlexKind::Hose => 6.0,
            FlexKind::String => 1.2,
            FlexKind::Band => 1.6,
            FlexKind::Rj11 => 3.0,
            FlexKind::Servo | FlexKind::ThreePin | FlexKind::FourPin => 1.6,
            FlexKind::Motor => 2.0,
            FlexKind::Ev3 => 3.0,
            FlexKind::PoweredUp => 2.078,
            FlexKind::PowerFunctions => 1.75,
        }
    }

    /// The connectors a cable with plugs runs between (`ConnKind::mark` names), its loose
    /// end's first; None for a flexible part that goes anywhere.
    pub fn ends(self) -> Option<(&'static str, &'static str)> {
        match self {
            FlexKind::Rj11 => Some(("Rj11", "Rj11")),
            FlexKind::Servo => Some(("ServoWire", "ThreePin")),
            FlexKind::Motor => Some(("MotorWire", "MotorPort")),
            FlexKind::ThreePin => Some(("ThreePin", "ThreePin")),
            FlexKind::FourPin => Some(("I2cPins", "I2cPort")),
            FlexKind::Ev3 => Some(("Ev3", "Ev3")),
            FlexKind::PoweredUp => Some(("PoweredUpWire", "PoweredUpPort")),
            FlexKind::PowerFunctions => Some(("PowerFunctionsWire", "PowerFunctionsPort")),
            _ => None,
        }
    }

    /// A plug at each end, not one at the board or hub and loose wires from a motor.
    fn two_plugs(self) -> bool {
        self.ends().is_some() && !matches!(self, FlexKind::Servo | FlexKind::Motor | FlexKind::PoweredUp | FlexKind::PowerFunctions)
    }

    /// What the Flexible tool asks for first.
    pub fn hint(self) -> &'static str {
        match self {
            FlexKind::Band => "Click the axle or pulley at one end (a dot), then the one at the other end.",
            FlexKind::Rj11 => "Click an RJ11 socket (dot) on a board or a sensor, then the one at the other end.",
            FlexKind::Servo => "Click the dot on the servo, then a servo port (dot) on the board, such as S1.",
            FlexKind::Motor => "Click the dot on the DC motor, then a motor port (dot) on the board, such as M1.",
            FlexKind::ThreePin => "Click a 3-pin port (dot) on a board or a sensor, then the one at the other end.",
            FlexKind::FourPin => "Click a 4-pin I2C port (dot) on a board or a screen, then the one at the other end.",
            FlexKind::Ev3 => "Click a socket (dot) on the EV3 brick, a motor or a sensor, then the one at the other end.",
            FlexKind::PoweredUp => "Click the dot on the motor or sensor, then a port (dot) on the hub.",
            FlexKind::PowerFunctions => "Click the dot on the motor or receiver, then a port (dot) on a battery box, receiver, switch or another plug.",
            _ => "Click a connector (dot) where it starts, then one where it ends.",
        }
    }

    /// Whether it can run between these two connectors, and whether they are the wrong way
    /// round (a servo's or motor's cable starts at its loose end).
    pub fn check_ends(self, a: &crate::ldraw::Conn, b: &crate::ldraw::Conn) -> Result<bool, String> {
        let Some((from, to)) = self.ends() else { return Ok(false) };
        let (x, y) = (a.kind.mark(), b.kind.mark());
        let ok = |p, q| x == Some(p) && y == Some(q);
        // The plugs of a cable that has two are alike.
        let same = self.two_plugs() && (ok(from, from) || ok(to, to));
        if !same && !ok(from, to) && !ok(to, from) {
            return Err(match self {
                FlexKind::Servo => "A servo cable runs from a servo to a 3-pin port, such as S1",
                FlexKind::Motor => "A motor cable runs from a DC motor to a motor port, such as M1",
                FlexKind::ThreePin => "A 3-pin cable runs between two 3-pin ports, such as a sensor's and a board's",
                FlexKind::FourPin => "A 4-pin cable runs between two I2C ports, such as a screen's pins and a board's header",
                FlexKind::Ev3 => "An EV3 cable runs between two EV3 or NXT sockets",
                FlexKind::PoweredUp => "A WeDo 2.0 or SPIKE cable runs from a motor or sensor to a port on a hub",
                FlexKind::PowerFunctions => "A Power Functions cable runs from a motor, receiver or switch to a port or another plug",
                _ => "An RJ11 cable runs between two RJ11 sockets",
            }.into());
        }
        if a.pos.distance(b.pos) < 1.0 {
            return Err("That is the socket the cable starts from; pick another one".into());
        }
        Ok(!same && !ok(from, to))
    }

    /// How its part files start. A palette may hold a straight one (`bc-flex-servo-cable.dat`):
    /// picking it starts the Flexible tool instead of placing it.
    fn prefix(self) -> &'static str {
        match self {
            FlexKind::Rj11 => "bc-flex-rj11-",
            FlexKind::Servo => "bc-flex-servo-",
            FlexKind::Motor => "bc-flex-motor-",
            FlexKind::ThreePin => "bc-flex-3pin-",
            FlexKind::FourPin => "bc-flex-4pin-",
            FlexKind::Ev3 => "bc-flex-ev3-",
            FlexKind::PoweredUp => "bc-flex-powered-up-",
            FlexKind::PowerFunctions => "bc-flex-power-functions-",
            _ => "bc-flex-",
        }
    }

    /// How far its plug reaches into the socket and stands out of it (LDU). LEGO's plugs are the
    /// library's own (`lego_plug`): only where the cable comes out of them.
    fn plug(self) -> (f32, f32) {
        match self {
            FlexKind::Rj11 => (24.0, 8.0),
            FlexKind::Servo | FlexKind::ThreePin => (28.0, 7.0),
            FlexKind::Motor => (26.0, 4.0),
            // Down to the foot of a screen's pins, or on top of a board's header.
            FlexKind::FourPin => (0.0, 35.0),
            FlexKind::Ev3 => (0.0, 5.0),
            FlexKind::PoweredUp => (0.0, 14.0),
            FlexKind::PowerFunctions => (0.0, 26.0),
            _ => (0.0, 0.0),
        }
    }

    pub fn parse(s: &str) -> Option<FlexKind> {
        match s.to_lowercase().as_str() {
            "cable" | "wire" => Some(FlexKind::Cable),
            "hose" | "tube" => Some(FlexKind::Hose),
            "string" | "thread" | "rope" => Some(FlexKind::String),
            "band" | "rubber band" | "rubber_band" | "belt" => Some(FlexKind::Band),
            "rj11" | "rj11 cable" => Some(FlexKind::Rj11),
            "servo" | "servo cable" => Some(FlexKind::Servo),
            "motor" | "motor cable" => Some(FlexKind::Motor),
            "3pin" | "3-pin" | "3-pin cable" => Some(FlexKind::ThreePin),
            "4pin" | "4-pin" | "4-pin cable" | "i2c" => Some(FlexKind::FourPin),
            "ev3" | "ev3 cable" | "nxt" => Some(FlexKind::Ev3),
            "wedo" | "wedo 2.0" | "spike" | "powered up" | "wedo 2.0 / spike cable" => Some(FlexKind::PoweredUp),
            "power functions" | "power functions cable" => Some(FlexKind::PowerFunctions),
            _ => None,
        }
    }
}

/// What to bend: from `a` (leaving along `da`) to `b` (arriving against `db`), with `slack`
/// (0 = as straight as the ends allow, 1 = hangs well down). A band loops round `a` and `b`
/// (centres of the axles or pulleys, `da` their axis) with radii `ra` and `rb`. A cable with
/// plugs keeps which way is up at each end (`ua`, `ub`): the side an RJ11 plug's latch is on.
#[derive(Clone, Copy, Debug)]
pub struct FlexSpec {
    pub kind: FlexKind,
    pub a: Vec3,
    pub da: Vec3,
    pub b: Vec3,
    pub db: Vec3,
    pub slack: f32,
    pub ra: f32,
    pub rb: f32,
    pub ua: Vec3,
    pub ub: Vec3,
}

/// Which way is up for a plug in the socket `c` on a part placed by `m`: the part's own top, or
/// its -z side when the socket itself opens up or down, turned by the socket's quarter turns.
/// Looking the way `c` points with that side up, pin 1 (G) is on the left.
pub fn plug_up(m: &Mat4, c: &crate::ldraw::Conn) -> Vec3 {
    let up = m.transform_vector3(-Vec3::Y).normalize_or(-Vec3::Y);
    let up = if up.dot(c.axis).abs() > 0.9 { m.transform_vector3(-Vec3::Z).normalize_or(-Vec3::Z) } else { up };
    glam::Quat::from_axis_angle(c.axis.normalize_or(Vec3::X), c.lo * std::f32::consts::FRAC_PI_2) * up
}

/// The turn that lines a plug `a` up with its socket `b`: into its mouth and pin 1 to pin 1 (from
/// each one's `plug_up`; they face each other, so those are opposite), the one way round it fits.
pub fn plug_turn(a: &crate::ldraw::Conn, a_up: Vec3, b: &crate::ldraw::Conn, b_up: Vec3) -> glam::Quat {
    let frame = |d: Vec3, up: Vec3| {
        let (side, up, d) = end_frame(d, up);
        glam::Quat::from_mat3(&glam::Mat3::from_cols(-side, up, d))
    };
    frame(-b.axis, -b_up) * frame(a.axis, a_up).inverse()
}

/// Where to show (and click) a connection: `hi` behind a port's own place, which may be well in
/// front of its pins, or (below 0) at a board's edge, clear of its ring holes.
pub fn dot(c: &crate::ldraw::Conn) -> Vec3 {
    if c.kind.mark().is_some() { c.pos - c.axis * c.hi } else { c.pos }
}

/// The quarter turns `c` needs on a part that stands as made for its `plug_up` to be `up`.
pub fn quarter_turns(c: &crate::ldraw::Conn, up: Vec3) -> f32 {
    let from = plug_up(&Mat4::IDENTITY, &crate::ldraw::Conn { lo: 0.0, ..*c });
    let across = |v: Vec3| v - c.axis * v.dot(c.axis);
    let (from, up) = (across(from), across(up));
    from.cross(up).dot(c.axis).atan2(from.dot(up)) / std::f32::consts::FRAC_PI_2
}

/// A frame at a cable's end: across it, up, and out along it.
fn end_frame(d: Vec3, up: Vec3) -> (Vec3, Vec3, Vec3) {
    let d = d.normalize_or(Vec3::X);
    let side = d.cross(up).normalize_or(d.any_orthonormal_vector());
    (side, side.cross(d), d)
}

/// The centre line (a closed loop for a band: the last point joins the first).
pub fn centre_line(s: &FlexSpec) -> Vec<Vec3> {
    if s.kind == FlexKind::Band {
        return band_loop(s);
    }
    let d = s.b - s.a;
    let len = d.length().max(1.0);
    // The ends leave along their connector's axis, turned to face the other end.
    let face = |dir: Vec3, towards: Vec3| {
        let dir = dir.normalize_or_zero();
        if dir == Vec3::ZERO { towards.normalize_or(Vec3::X) } else if dir.dot(towards) < 0.0 { -dir } else { dir }
    };
    let (ta, tb) = (face(s.da, d), face(s.db, -d));
    let k = len * 0.4;
    let sag = Vec3::Y * s.slack.clamp(0.0, 2.0) * len * 0.5;
    let (p0, p1, p2, p3) = if s.kind.ends().is_some() {
        // A plug only leaves its socket outwards, wherever the other end is. The stiff cable
        // takes up slack in a wider bend, not by hanging through the module's foot. A servo's
        // or motor's wires start at the hole in its case, with no plug there.
        let (ta, tb) = (s.da.normalize_or(d), s.db.normalize_or(-d));
        let out = s.kind.plug().1;
        let (a, b) = (s.a + ta * if s.kind.two_plugs() { out } else { 0.0 }, s.b + tb * out);
        let k = (a.distance(b) * (0.35 + s.slack.clamp(0.0, 2.0) * 0.5)).max(30.0);
        (a, a + ta * k, b + tb * k, b)
    } else {
        (s.a, s.a + ta * k + sag, s.b + tb * k + sag, s.b)
    };
    let n = ((len / 3.0) as usize).clamp(16, 400);
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            p0 * u * u * u + p1 * 3.0 * u * u * t + p2 * 3.0 * u * t * t + p3 * t * t * t
        })
        .collect()
}

/// A belt round two circles in the plane across the axis `da`: the back of the first circle,
/// a straight run, the front of the second, and back.
fn band_loop(s: &FlexSpec) -> Vec<Vec3> {
    let n = s.da.normalize_or(Vec3::Z);
    let d = s.b - s.a;
    let d = d - n * d.dot(n);
    let l = d.length().max(1e-3);
    let u = d / l;
    let v = n.cross(u);
    let (r1, r2) = (s.ra.max(0.5), s.rb.max(0.5));
    let phi = ((r1 - r2) / l).clamp(-0.99, 0.99).asin();
    let alpha = phi.cos().atan2(phi.sin());
    let at = |c: Vec3, r: f32, ang: f32| c + (u * ang.cos() + v * ang.sin()) * r;
    let steps = |r: f32, sweep: f32| ((r * sweep / 2.0) as usize).clamp(8, 160);
    let mut out = Vec::new();
    // First circle: from alpha round the far side to 2π - alpha.
    let (s1, e1) = (alpha, std::f32::consts::TAU - alpha);
    let k1 = steps(r1, e1 - s1);
    out.extend((0..=k1).map(|i| at(s.a, r1, s1 + (e1 - s1) * i as f32 / k1 as f32)));
    // Second circle: from -alpha round the near side to alpha.
    let (s2, e2) = (-alpha, alpha);
    let k2 = steps(r2, e2 - s2);
    out.extend((0..=k2).map(|i| at(s.b, r2, s2 + (e2 - s2) * i as f32 / k2 as f32)));
    out
}

/// The loop's or line's length (LDU).
pub fn length(points: &[Vec3], closed: bool) -> f32 {
    let open: f32 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    if closed && points.len() > 1 { open + points[0].distance(points[points.len() - 1]) } else { open }
}

/// The tube round the centre line as triangles, with frames carried along the line so it
/// doesn't twist. A hose gets ribs (a ring every 4 LDU); open ends are capped.
pub fn tube(s: &FlexSpec) -> Vec<[Vec3; 3]> {
    let pts = centre_line(s);
    let closed = s.kind == FlexKind::Band;
    let sides = match s.kind {
        FlexKind::String | FlexKind::Band => 6,
        FlexKind::Cable => 10,
        _ => 12,
    };
    let r0 = s.kind.radius();
    let m = pts.len();
    if m < 2 {
        return Vec::new();
    }
    let tangent = |i: usize| -> Vec3 {
        let (p, q) = if closed { (pts[(i + m - 1) % m], pts[(i + 1) % m]) } else { (pts[i.saturating_sub(1)], pts[(i + 1).min(m - 1)]) };
        (q - p).normalize_or(Vec3::X)
    };
    let mut normal = tangent(0).any_orthonormal_vector();
    let mut along = 0.0f32;
    let mut rings: Vec<Vec<Vec3>> = Vec::with_capacity(m);
    for i in 0..m {
        let t = tangent(i);
        normal = (normal - t * normal.dot(t)).normalize_or(t.any_orthonormal_vector());
        let bin = t.cross(normal);
        if i > 0 {
            along += pts[i].distance(pts[i - 1]);
        }
        let r = if s.kind == FlexKind::Hose { r0 * (1.0 + 0.1 * (along / 4.0 * std::f32::consts::TAU).cos()) } else { r0 };
        rings.push((0..sides).map(|k| {
            let a = k as f32 / sides as f32 * std::f32::consts::TAU;
            pts[i] + (normal * a.cos() + bin * a.sin()) * r
        }).collect());
    }
    let mut tris = Vec::new();
    let segs = if closed { m } else { m - 1 };
    for i in 0..segs {
        let (ra, rb) = (&rings[i], &rings[(i + 1) % m]);
        for k in 0..sides {
            let k2 = (k + 1) % sides;
            tris.push([ra[k], rb[k], rb[k2]]);
            tris.push([ra[k], rb[k2], ra[k2]]);
        }
    }
    if !closed {
        for (ring, c) in [(&rings[0], pts[0]), (&rings[m - 1], pts[m - 1])] {
            for k in 0..sides {
                tris.push([c, ring[(k + 1) % sides], ring[k]]);
            }
        }
    }
    tris
}

/// Coloured faces and edge lines of a cable with plugs, and the library's parts in it.
#[derive(Default)]
struct Shape {
    quads: Vec<(u32, [Vec3; 4])>,
    lines: Vec<[Vec3; 2]>,
    parts: Vec<(u32, Mat4, &'static str)>,
}

/// Where a plug is drawn: `x` across it, `y` up, `z` back from its tip towards the cable.
struct Plug {
    tip: Vec3,
    side: Vec3,
    up: Vec3,
    back: Vec3,
}

impl Plug {
    fn at(&self, x: f32, y: f32, z: f32) -> Vec3 {
        self.tip + self.side * x + self.up * y + self.back * z
    }

    /// A slab from `x0` to `x1` whose side view is the outline `o` of (z, y) points, given as a
    /// strip: its lower edge and its upper edge, left to right.
    fn slab(&self, out: &mut Shape, colour: u32, x0: f32, x1: f32, low: &[(f32, f32)], high: &[(f32, f32)]) {
        let n = low.len();
        let p = |x: f32, q: (f32, f32)| self.at(x, q.1, q.0);
        for i in 0..n - 1 {
            for x in [x0, x1] {
                out.quads.push((colour, [p(x, low[i]), p(x, low[i + 1]), p(x, high[i + 1]), p(x, high[i])]));
                out.lines.extend([[p(x, low[i]), p(x, low[i + 1])], [p(x, high[i]), p(x, high[i + 1])]]);
            }
            for e in [low, high] {
                out.quads.push((colour, [p(x0, e[i]), p(x0, e[i + 1]), p(x1, e[i + 1]), p(x1, e[i])]));
            }
        }
        for i in [0, n - 1] {
            out.quads.push((colour, [p(x0, low[i]), p(x1, low[i]), p(x1, high[i]), p(x0, high[i])]));
            for (a, b) in [((x0, low[i]), (x1, low[i])), ((x0, high[i]), (x1, high[i])), ((x0, low[i]), (x0, high[i])), ((x1, low[i]), (x1, high[i]))] {
                out.lines.push([p(a.0, a.1), p(b.0, b.1)]);
            }
        }
    }

    fn block(&self, out: &mut Shape, colour: u32, x: (f32, f32), y: (f32, f32), z: (f32, f32)) {
        self.slab(out, colour, x.0, x.1, &[(z.0, y.0), (z.1, y.0)], &[(z.0, y.1), (z.1, y.1)]);
    }
}

/// The distance between two pins of a header (2.54 mm).
const PITCH: f32 = 6.35;

/// The colours of a cable's loose wires, across it.
fn wires(kind: FlexKind) -> &'static [u32] {
    match kind {
        FlexKind::Servo => &[308, 4, 191],
        FlexKind::Motor => &[0, 4],
        FlexKind::ThreePin => &[0, 4, 14],
        FlexKind::FourPin => &[0, 4, 14, 15],
        _ => &[16],
    }
}

/// The lines each wire follows, and the cable's side direction along them. The side turns
/// evenly from how the first end lies to how the last one does.
fn wire_paths(s: &FlexSpec) -> (Vec<Vec<Vec3>>, Vec<Vec3>) {
    let pts = centre_line(s);
    let m = pts.len();
    // Wires go straight into a plug, however sharply the cable bends behind it.
    let plugs = s.kind.ends().is_some();
    let tangent = |i: usize| (match i {
        0 if plugs => s.da,
        i if plugs && i == m - 1 => -s.db,
        _ => pts[(i + 1).min(m - 1)] - pts[i.saturating_sub(1)],
    }).normalize_or(Vec3::X);
    let mut n = end_frame(s.da, s.ua).0;
    let mut sides = Vec::with_capacity(m);
    for i in 0..m {
        let t = tangent(i);
        n = (n - t * n.dot(t)).normalize_or(t.any_orthonormal_vector());
        sides.push(n);
    }
    let (t, want) = (tangent(m - 1), end_frame(s.db, s.ub).0);
    let mut turn = n.cross(want).dot(t).atan2(n.dot(want));
    // A flat cable is the same turned over; a motor's two loose wires cross once or twice.
    if wires(s.kind).len() == 1 && turn.abs() > std::f32::consts::FRAC_PI_2 {
        turn -= std::f32::consts::PI * turn.signum();
    }
    if s.kind == FlexKind::Motor {
        turn += std::f32::consts::TAU * (length(&pts, false) / 500.0).round();
    }
    for (i, side) in sides.iter_mut().enumerate() {
        *side = glam::Quat::from_axis_angle(tangent(i), turn * i as f32 / (m - 1) as f32) * *side;
    }
    let count = wires(s.kind).len();
    let snug = 2.0 * s.kind.radius();
    let paths = (0..count).map(|k| {
        (0..m).map(|i| {
            // The wires lie side by side and spread out to the pins at a plug.
            let left = pts[m - 1].distance(pts[i]).min(if s.kind.two_plugs() { pts[0].distance(pts[i]) } else { f32::MAX });
            let gap = snug + (PITCH - snug) * (1.0 - left / 30.0).max(0.0);
            pts[i] + sides[i] * (k as f32 - (count - 1) as f32 * 0.5) * gap
        }).collect()
    }).collect();
    (paths, sides)
}

/// The outline of a round wire, or of a cable `flat` times as wide as it is thick: across and up.
fn round(r: f32, flat: f32) -> Vec<(f32, f32)> {
    (0..10).map(|k| (k as f32 * std::f32::consts::TAU / 10.0).sin_cos()).map(|(y, x)| (x * r * flat, y * r)).collect()
}

/// The outline of a LEGO ribbon as the library draws it: `n` round wires, each partly in the next,
/// so a quarter of each shows above and below.
fn ribbon(n: usize, r: f32) -> Vec<(f32, f32)> {
    let d = r * std::f32::consts::FRAC_1_SQRT_2;
    // Right to left over the wires' tops and the grooves between them, then back underneath.
    let top = (0..=2 * n).map(|j| ((n as f32 - j as f32) * d, if j % 2 == 1 { r } else { d }));
    let end = (n as f32 - 1.0) * d + r;
    std::iter::once((end, 0.0)).chain(top.clone()).chain([(-end, 0.0)]).chain(top.rev().map(|(x, y)| (x, -y))).collect()
}

/// A wire along `pts` with the outline `o` (across it along `sides`, and up), closed at its ends.
fn wire(out: &mut Shape, colour: u32, pts: &[Vec3], sides: &[Vec3], o: &[(f32, f32)]) {
    let (m, n) = (pts.len(), o.len());
    let ring = |i: usize| -> Vec<Vec3> {
        // At an end, the way the bend starts there, so it meets a plug's or motor's own wire squarely.
        let t = match i {
            0 if m > 2 => pts[1] * 4.0 - pts[0] * 3.0 - pts[2],
            i if m > 2 && i == m - 1 => pts[i] * 3.0 - pts[i - 1] * 4.0 + pts[i - 2],
            _ => pts[(i + 1).min(m - 1)] - pts[i.saturating_sub(1)],
        }.normalize_or(Vec3::X);
        let side = (sides[i] - t * sides[i].dot(t)).normalize_or(t.any_orthonormal_vector());
        let up = t.cross(side);
        o.iter().map(|(x, y)| pts[i] + side * *x + up * *y).collect()
    };
    let rings: Vec<_> = (0..m).map(ring).collect();
    for w in rings.windows(2) {
        for k in 0..n {
            let j = (k + 1) % n;
            out.quads.push((colour, [w[0][k], w[1][k], w[1][j], w[0][j]]));
        }
    }
    for g in [&rings[0], &rings[m - 1]] {
        for k in 1..n / 2 {
            out.quads.push((colour, [g[k - 1], g[k], g[n - 1 - k], g[(n - k) % n]]));
        }
    }
}

/// A clear RJ11 plug: the latch slanting up over the cable, four gold contacts between the
/// ribs at the front of its underside, and the cable's coloured wires running up to them.
fn rj11_plug(out: &mut Shape, p: &Plug, len: f32) {
    let (w, lo, hi) = (9.5, -9.5, 8.0);
    p.slab(out, 47, -w, w, &[(0.0, -3.0), (10.0, -3.0), (10.01, lo), (len, lo)], &[(0.0, hi), (10.0, hi), (10.01, hi), (len, hi)]);
    for x in [-7.35, -2.55, 0.0, 2.55, 7.35] {
        let h = if f32::abs(x) > 5.0 { 2.15 } else { 0.7 };
        p.block(out, 47, (x - h, x + h), (lo, -3.0), (0.0, 10.0));
    }
    // The latch is hinged at the front, has a shoulder that catches, then narrows to the lever.
    p.slab(out, 47, -5.0, 5.0, &[(1.0, hi), (6.0, hi + 0.6), (14.0, hi + 1.8)], &[(1.0, hi + 1.0), (6.0, hi + 2.4), (14.0, hi + 4.6)]);
    p.slab(out, 47, -3.0, 3.0, &[(13.0, hi + 1.6), (len + 2.0, hi + 9.0)], &[(13.0, hi + 4.2), (len + 2.0, hi + 11.0)]);
    for (i, c) in [1, 0, 14, 2].into_iter().enumerate() {
        let x = (i as f32 - 1.5) * 2.55;
        p.block(out, 82, (x - 0.4, x + 0.4), (lo + 1.2, -1.0), (1.5, 9.0));
        let line: Vec<Vec3> = [2.0, len * 0.55].map(|z| p.at(x, 0.0, z)).to_vec();
        wire(out, c, &line, &[p.side; 2], &round(1.2, 1.0));
    }
    // The cable's jacket ends inside the plug.
    let line: Vec<Vec3> = [len * 0.5, len].map(|z| p.at(0.0, 0.0, z)).to_vec();
    wire(out, 16, &line, &[p.side; 2], &round(FlexKind::Rj11.radius(), 2.0));
}

/// A black plug for a row of `n` pins: square holes at the tip and a slightly wider back. It is as
/// thick as the pins are apart, so plugs fit side by side.
fn pin_plug(out: &mut Shape, p: &Plug, len: f32, n: usize) {
    let w = n as f32 * PITCH * 0.5;
    p.block(out, 0, (0.1 - w, w - 0.1), (-3.0, 3.0), (0.0, len * 0.62));
    p.block(out, 0, (-w - 0.5, w + 0.5), (-3.1, 3.1), (len * 0.62, len));
    for k in 0..n {
        let x = (k as f32 + 0.5) * PITCH - w;
        p.block(out, 72, (x - 1.5, x + 1.5), (-1.5, 1.5), (-0.05, 0.0));
    }
}

/// A motor's cream plug: two holes at the tip, two ribs on one side (they straddle the port's
/// lock) and the two windows of its contacts on the other.
fn motor_plug(out: &mut Shape, p: &Plug, len: f32) {
    const CREAM: u32 = 78;
    p.block(out, CREAM, (-6.3, 6.3), (-6.0, 6.0), (0.0, len));
    for sx in [-1.0f32, 1.0] {
        let x = sx * PITCH * 0.5;
        p.block(out, CREAM, (sx * 5.4 - 0.9, sx * 5.4 + 0.9), (6.0, 7.8), (-0.8, len * 0.6));
        p.block(out, 82, (x - 1.4, x + 1.4), (-1.4, 1.4), (-0.05, 0.0));
        p.block(out, 28, (x - 0.9, x + 0.9), (-6.05, -6.0), (3.0, 9.0));
    }
}

/// LEGO's own plug on the end of a cable that leaves its socket at `p` along `d`: the library's
/// files, their colour and where they go. EV3's sits as 933c01's own example shows it in a motor.
fn lego_plug(kind: FlexKind, p: Vec3, d: Vec3, up: Vec3) -> Option<(&'static [&'static str], u32, Mat4)> {
    let (side, up, d) = end_frame(d, up);
    let (files, colour, x, y, z, at): (&[&str], _, _, _, _, _) = match kind {
        FlexKind::Ev3 => (&["933c01.dat"], 47, -side, up, d, p - d * 9.0),
        FlexKind::PoweredUp => (&["23816.dat"], 16, -side, -up, -d, p),
        // 58124c01 without its piece of wire.
        FlexKind::PowerFunctions => (&["58124.dat", "58125a.dat"], 16, d, -up, -side, p + up * 7.0),
        _ => return None,
    };
    Some((files, colour, Mat4::from_cols(x.extend(0.0), y.extend(0.0), z.extend(0.0), at.extend(1.0))))
}

/// Everything a cable with plugs is made of.
fn cable(s: &FlexSpec) -> Shape {
    let mut out = Shape::default();
    let (paths, sides) = wire_paths(s);
    let r = s.kind.radius();
    let outline = match s.kind {
        FlexKind::Rj11 => round(r, 2.0),
        // Flat above and below, 16 wide.
        FlexKind::Ev3 => round(r, 1.0).into_iter().map(|(x, y)| (x + 5.0 * x.signum(), y)).collect(),
        FlexKind::PoweredUp => ribbon(6, r),
        FlexKind::PowerFunctions => ribbon(4, r),
        _ => round(r, 1.0),
    };
    for (p, c) in paths.iter().zip(wires(s.kind)) {
        wire(&mut out, *c, p, &sides, &outline);
    }
    let (reach, stand) = s.kind.plug();
    for (first, p, d, u) in [(true, s.a, s.da, s.ua), (false, s.b, s.db, s.ub)] {
        if let Some((files, colour, m)) = lego_plug(s.kind, p, d, u).filter(|_| !first || s.kind.two_plugs()) {
            out.parts.extend(files.iter().map(|f| (colour, m, *f)));
        }
        let (side, up, back) = end_frame(d, u);
        let plug = Plug { tip: p - back * reach, side, up, back };
        match s.kind {
            FlexKind::Rj11 => rj11_plug(&mut out, &plug, reach + stand),
            FlexKind::ThreePin | FlexKind::FourPin => pin_plug(&mut out, &plug, reach + stand, wires(s.kind).len()),
            FlexKind::Servo if !first => pin_plug(&mut out, &plug, reach + stand, 3),
            FlexKind::Motor if !first => motor_plug(&mut out, &plug, reach + stand),
            _ => {}
        }
    }
    out
}

/// The part file for a flexible part placed at `s.a` (its points are relative to it): its
/// name, its bytes and its length in studs.
pub fn part_file(s: &FlexSpec) -> (String, Vec<u8>, f32) {
    let closed = s.kind == FlexKind::Band;
    let len = length(&centre_line(s), closed) / 20.0;
    let mut body = String::new();
    let mut add = |head: &str, p: &[Vec3]| {
        body.push_str(head);
        for q in p {
            let q = *q - s.a;
            body.push_str(&format!(" {:.3} {:.3} {:.3}", q.x, q.y, q.z));
        }
        body.push('\n');
    };
    if s.kind.ends().is_some() {
        let shape = cable(s);
        for (c, q) in &shape.quads {
            add(&format!("4 {c}"), q);
        }
        for l in &shape.lines {
            add("2 24", l);
        }
        for (color, m, name) in shape.parts {
            let m = Mat4::from_translation(-s.a) * m;
            body.push_str(&crate::ldraw::PartLine { color, m, name: name.into(), orig: None, hidden: false, glow: None }.text());
            body.push('\n');
        }
        // How it was bent, so it can be bent again when a module it plugs into moves.
        let v: Vec<String> = [s.da, s.b - s.a, s.db, s.ua, s.ub].iter().map(|p| format!("{} {} {}", p.x, p.y, p.z)).collect();
        body.push_str(&format!("0 !BC_CABLE {} {}\n", s.slack, v.join(" ")));
    } else {
        for t in tube(s) {
            add("3 16", &t);
        }
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in body.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
    let name = format!("{}{h:016x}.dat", s.kind.prefix());
    let desc = format!("Flexible {} {:.1} Studs", s.kind.label(), len);
    let text = format!("0 {desc}\n0 Name: {name}\n0 Author: BrickCraft\n0 !LDRAW_ORG Unofficial_Part\n0 BFC NOCERTIFY\n\n{body}");
    (name, text.into_bytes(), len)
}

/// Whether a part file is a flexible part BrickCraft made.
pub fn is_flex(name: &str) -> bool {
    name.to_lowercase().starts_with("bc-flex-")
}

/// Which cable with plugs a part file is (the palette's straight ones too).
pub fn cable_kind(name: &str) -> Option<FlexKind> {
    let n = name.to_lowercase();
    FlexKind::ALL.into_iter().find(|k| k.ends().is_some() && n.starts_with(k.prefix()))
}

/// How the part file of a cable with plugs was bent, placed by `m`.
pub fn cable_spec(name: &str, text: &str, m: &Mat4) -> Option<FlexSpec> {
    let kind = cable_kind(name)?;
    // `!BC_RJ11` is the first form: no up directions.
    let line = text.lines().find_map(|l| l.trim().strip_prefix("0 !BC_CABLE ").or(l.trim().strip_prefix("0 !BC_RJ11 ")))?;
    let f: Vec<f32> = line.split_whitespace().map(|v| v.parse().ok()).collect::<Option<_>>()?;
    if f.len() != 16 && f.len() != 10 {
        return None;
    }
    let v = |i: usize| f.get(i..i + 3).map_or(-Vec3::Y, Vec3::from_slice);
    let dir = |i: usize| m.transform_vector3(v(i)).normalize_or_zero();
    Some(FlexSpec { kind, a: m.transform_point3(Vec3::ZERO), da: dir(1), b: m.transform_point3(v(4)), db: dir(7), slack: f[0], ra: 0.0, rb: 0.0, ua: dir(10), ub: dir(13) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(kind: FlexKind, slack: f32) -> FlexSpec {
        FlexSpec { kind, a: Vec3::ZERO, da: Vec3::X, b: Vec3::new(200.0, 0.0, 0.0), db: -Vec3::X, slack, ra: 10.0, rb: 20.0, ua: -Vec3::Y, ub: -Vec3::Y }
    }

    #[test]
    fn a_cable_runs_from_end_to_end_and_sags_with_slack() {
        let tight = centre_line(&spec(FlexKind::Cable, 0.0));
        assert!(tight[0].distance(Vec3::ZERO) < 1e-3 && tight.last().unwrap().distance(Vec3::new(200.0, 0.0, 0.0)) < 1e-3);
        let low = |p: &[Vec3]| p.iter().map(|q| q.y).fold(f32::MIN, f32::max);
        assert!(low(&tight) < 1.0, "no slack, no sag");
        let loose = centre_line(&spec(FlexKind::Cable, 0.6));
        assert!(low(&loose) > 30.0, "slack hangs down (y down): {}", low(&loose));
        assert!(length(&loose, false) > length(&tight, false));
    }

    #[test]
    fn an_rj11_cable_leaves_its_sockets_outwards_and_remembers_its_bend() {
        // The far end lies behind the first socket: the cable still comes out of its mouth.
        let s = FlexSpec { da: -Vec3::X, db: Vec3::Z, ..spec(FlexKind::Rj11, 0.25) };
        let p = centre_line(&s);
        assert!((p[1] - p[0]).normalize().dot(-Vec3::X) > 0.9);
        let n = p.len();
        assert!((p[n - 2] - p[n - 1]).normalize().dot(Vec3::Z) > 0.9);
        let (name, bytes, _) = part_file(&s);
        assert!(is_flex(&name) && cable_kind(&name) == Some(FlexKind::Rj11) && cable_kind("bc-flex-0123.dat").is_none());
        let t = cable_spec(&name, &String::from_utf8(bytes).unwrap(), &Mat4::from_translation(Vec3::splat(5.0))).unwrap();
        assert!(t.a.distance(Vec3::splat(5.0)) < 1e-3 && t.b.distance(s.b + Vec3::splat(5.0)) < 1e-3);
        assert!(t.da.distance(s.da) < 1e-3 && t.db.distance(s.db) < 1e-3 && t.slack == s.slack);
    }

    #[test]
    fn a_plugged_cable_follows_its_module_and_undo_brings_it_back() {
        use crate::ldraw::{world_conns, Conn, Library};
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        ed.lib.put_virtual("led.dat", b"0 led\n0 !BC_CONN Rj11 0 -26 60 0 0 1\n4 16 -30 0 -60 30 0 -60 30 0 60 -30 0 60\n".to_vec());
        ed.add_part("led.dat", Mat4::IDENTITY, 15);
        ed.add_part("led.dat", Mat4::from_translation(Vec3::new(300.0, 0.0, 0.0)), 15);
        let socks = |ed: &mut crate::editor::Editor| -> Vec<(usize, Conn)> {
            let inst: Vec<_> = ed.instances.iter().filter(|i| !is_flex(&i.name)).cloned().collect();
            inst.iter().flat_map(|i| world_conns(&mut ed.lib, i).into_iter().map(|c| (i.line, c))).collect()
        };
        let c = socks(&mut ed);
        assert_eq!(c.len(), 2);
        let s = FlexSpec { kind: FlexKind::Rj11, a: c[0].1.pos, da: c[0].1.axis, b: c[1].1.pos, db: c[1].1.axis, slack: 0.25, ra: 0.0, rb: 0.0, ua: -Vec3::Y, ub: -Vec3::Y };
        assert!(FlexKind::Rj11.check_ends(&c[0].1, &c[1].1).is_ok() && FlexKind::Rj11.check_ends(&c[0].1, &c[0].1).is_err());
        let cable = ed.add_flexible(&s, 0);
        let bend = |ed: &crate::editor::Editor| {
            let p = ed.doc.part(cable).unwrap();
            (p.name.clone(), cable_spec(&p.name, &String::from_utf8(ed.lib.read_file(&p.name).unwrap()).unwrap(), &p.m).unwrap())
        };
        let before = bend(&ed).0;
        // Turned and moved: the plug follows the socket's place and direction.
        ed.push_undo();
        ed.doc.part_mut(c[1].0).unwrap().m = Mat4::from_translation(Vec3::new(400.0, -48.0, 80.0)) * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2);
        ed.changed();
        let to = socks(&mut ed)[1].1;
        let (name, now) = bend(&ed);
        assert!(name != before && now.a.distance(s.a) < 1e-2);
        assert!(now.b.distance(to.pos) < 1e-2 && now.db.distance(to.axis) < 1e-3);
        ed.undo();
        assert_eq!(bend(&ed).0, before);
        // A cable the person pulled away stays where it was put.
        ed.push_undo();
        ed.doc.part_mut(cable).unwrap().m.w_axis.x += 50.0;
        ed.changed();
        ed.push_undo();
        ed.doc.part_mut(c[1].0).unwrap().m.w_axis.x += 50.0;
        ed.changed();
        assert_eq!(bend(&ed).0, before);
    }

    #[test]
    fn a_servo_cable_goes_from_the_servo_to_an_s_port_only() {
        use crate::ldraw::{bc_conn_line, Conn};
        let c = |l: &str| -> Conn { bc_conn_line(&format!("!BC_CONN {l}"), &Mat4::IDENTITY).unwrap() };
        let (sw, sp, mw, mp) = (c("ServoWire 0 0 0 0 0 1"), c("ThreePin 0 0 90 0 -1 0"), c("MotorWire 0 0 0 0 0 1"), c("MotorPort 0 0 90 0 -1 0"));
        assert_eq!(FlexKind::Servo.check_ends(&sw, &sp), Ok(false));
        assert_eq!(FlexKind::Servo.check_ends(&sp, &sw), Ok(true), "clicked the other way round");
        assert_eq!(FlexKind::Motor.check_ends(&mw, &mp), Ok(false));
        let sensor = c("ThreePin 0 0 200 0 -1 0");
        assert_eq!(FlexKind::ThreePin.check_ends(&sensor, &sp), Ok(false));
        let (screen, header, pins) = (c("I2cPins 0 0 0 0 1 0"), c("I2cPort 0 0 90 0 -1 0"), c("I2cPins 0 0 200 0 -1 0"));
        assert_eq!(FlexKind::FourPin.check_ends(&screen, &header), Ok(false));
        assert_eq!(FlexKind::FourPin.check_ends(&header, &screen), Ok(true));
        assert_eq!(FlexKind::FourPin.check_ends(&screen, &pins), Ok(false), "pins at both ends");
        for (k, a, b) in [(FlexKind::FourPin, screen, sp), (FlexKind::FourPin, header, header), (FlexKind::ThreePin, screen, header), (FlexKind::ThreePin, sensor, mp), (FlexKind::ThreePin, sp, sp), (FlexKind::Servo, sw, mp), (FlexKind::Motor, mw, sp), (FlexKind::Servo, sp, sp), (FlexKind::Rj11, sw, sp)] {
            assert!(k.check_ends(&a, &b).is_err());
        }
        assert!(!sw.kind.mates(sp.kind) && !mw.kind.mates(mp.kind), "a wire never snaps a motor onto the board");
    }

    /// On every board and sensor each wire ends over its own pin: yellow at the signal pin, red in
    /// the middle, brown or black at G. A motor's plug has its ribs at the port's lock. An I2C
    /// cable has black at G, then red, yellow and white at V, SCL and SDA.
    #[test]
    fn every_wire_meets_its_own_pin() {
        let mut lib = crate::ldraw::Library::new(None);
        let turned = Mat4::from_translation(Vec3::new(70.0, -8.0, 30.0)) * Mat4::from_rotation_y(0.9);
        let slant = |x: f32| Vec3::new(x * 20f32.to_radians().sin(), 0.0, 20f32.to_radians().cos());
        // The way from the middle to the yellow pin of each 3-pin port, to a motor port's red one and
        // to an I2C connection's SDA.
        let boards: [(&str, Vec<Vec3>, Vec<Vec3>, Vec<Vec3>); 9] = [
            ("哪吒扩展板V1", vec![Vec3::Z; 4], vec![Vec3::X; 4], vec![]),
            ("wukong~2", vec![Vec3::Z; 16], vec![Vec3::Z, -Vec3::Z], vec![Vec3::X]),
            ("TPBOT", vec![-Vec3::Y; 4], vec![], vec![]),
            ("Cutebot Pro with Ports", [vec![slant(1.0); 4], vec![slant(-1.0); 4]].concat(), vec![-Vec3::Z], vec![Vec3::Z, -Vec3::X]),
            ("Octopus Line-Following Sensor", vec![Vec3::Z, -Vec3::Z], vec![], vec![]),
            ("Octopus Water Level Sensor", vec![Vec3::Z], vec![], vec![]),
            ("Sonar:bit Ultrasonic Sensor", vec![Vec3::X], vec![], vec![]),
            ("Octopus OLED Display", vec![], vec![], vec![Vec3::X]),
            ("单个舵机模型", vec![], vec![], vec![]),
        ];
        for (i, (desc, signal, red, sda)) in boards.iter().enumerate() {
            let f = format!("b{i}.dat");
            lib.put_virtual(&f, format!("0 {desc}\n3 16 0 0 0 10 0 0 0 0 10\n").into_bytes());
            let part = lib.part(&f);
            let ports = |k: &str| part.conns.iter().filter(|c| c.kind.mark() == Some(k)).copied().collect::<Vec<_>>();
            let i2c = [ports("I2cPins"), ports("I2cPort")].concat();
            for (kind, ports, to) in [(FlexKind::Servo, ports("ThreePin"), signal), (FlexKind::ThreePin, ports("ThreePin"), signal), (FlexKind::Motor, ports("MotorPort"), red), (FlexKind::FourPin, i2c, sda)] {
                assert_eq!(ports.len(), to.len(), "{desc} {kind:?}");
                for (c, to) in ports.iter().zip(to) {
                    for m in [Mat4::IDENTITY, turned] {
                        let (pos, axis) = (m.transform_point3(c.pos), m.transform_vector3(c.axis));
                        let up = plug_up(&m, &crate::ldraw::Conn { axis, ..*c });
                        let last = FlexSpec { b: pos, db: axis, ub: up, ..spec(kind, 0.25) };
                        let first = FlexSpec { a: pos, da: axis, ua: up, ..spec(kind, 0.25) };
                        let mut ends: Vec<Vec<Vec3>> = vec![wire_paths(&last).0.iter().map(|p| *p.last().unwrap()).collect()];
                        if kind.two_plugs() {
                            ends.push(wire_paths(&first).0.iter().map(|p| p[0]).collect());
                        }
                        // The wires are listed from the G (or black) side to the signal (or red) one.
                        let n = wires(kind).len() as f32;
                        for (wire, k) in ends.iter().flat_map(|e| e.iter().zip(0..)) {
                            let pin = m.transform_point3(c.pos + c.axis * kind.plug().1 + *to * PITCH * (k as f32 - (n - 1.0) / 2.0));
                            assert!(wire.distance(pin) < 0.2, "{desc} {kind:?} wire {k}: {wire} not at {pin}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn plugs_and_wires_have_their_own_colours_and_line_up() {
        // Ends turned a quarter against each other: the ribbon twists, the wires still meet the plug.
        let s = FlexSpec { ub: Vec3::Z, ..spec(FlexKind::Servo, 0.25) };
        let shape = cable(&s);
        for c in [308, 4, 191, 0] {
            assert!(shape.quads.iter().any(|q| q.0 == c), "colour {c}");
        }
        let (paths, _) = wire_paths(&s);
        let (side, _, d) = end_frame(s.db, s.ub);
        for (i, p) in paths.iter().enumerate() {
            let want = s.b + d * s.kind.plug().1 + side * (i as f32 - 1.0) * PITCH;
            assert!(p.last().unwrap().distance(want) < 0.2, "wire {i}");
        }
        let sensor = cable(&spec(FlexKind::ThreePin, 0.25));
        assert!([0, 4, 14].iter().all(|c| sensor.quads.iter().any(|q| q.0 == *c)));
        let i2c = cable(&spec(FlexKind::FourPin, 0.25));
        assert!([0, 4, 14, 15].iter().all(|c| i2c.quads.iter().any(|q| q.0 == *c)));
        let motor = cable(&spec(FlexKind::Motor, 0.25));
        assert!([4, 0, 78].iter().all(|c| motor.quads.iter().any(|q| q.0 == *c)));
        let rj = cable(&spec(FlexKind::Rj11, 0.25));
        assert!([16, 47, 1, 2, 14, 0, 82].iter().all(|c| rj.quads.iter().any(|q| q.0 == *c)));
        assert!(rj.quads.iter().chain(&motor.quads).all(|q| q.1.iter().all(|p| p.is_finite())));
    }

    /// The pieces LEGO's electric parts are built from, as far as a cable needs them.
    fn lego_pieces(lib: &mut crate::ldraw::Library) {
        let stud = |x: i32, z: i32| format!("1 16 {x} 0 {z} 1 0 0 0 1 0 0 0 1 stud.dat\n");
        let bodies = [
            ("s/58124s01.dat", stud(-10, -10) + &stud(-10, 10)),
            ("58124.dat", "1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\58124s01.dat\n".into()),
            ("58125a.dat", "1 16 0 16 0 1 0 0 0 1 0 0 0 1 stud4.dat\n4 16 -20 16 -20 20 16 -20 20 16 20 -20 16 20\n".into()),
            ("23816.dat", "1 256 0 0 -14 0 0 -1 -1 0 0 0 20 0 s\\23816s01.dat\n".into()),
        ];
        let plain = ["stud.dat", "stud4.dat", "s/58124s03.dat", "s/23816s01.dat", "u9320.dat", "23807.dat", "s/54732bs01.dat", "54732.dat", "933c01.dat"];
        for (n, body) in bodies.into_iter().chain(plain.map(|n| (n, String::new()))) {
            lib.put_virtual(n, format!("0 {n}\n3 16 0 0 0 1 0 0 0 0 1\n{body}").into_bytes());
        }
    }

    /// Where each plug goes in the piece that is its socket, worked out from the library's shapes
    /// (54732's is 933c01's own example with the NXT motor), however the piece sits in its part and
    /// the part in the model; and where the cable starts, which way, and what lies across it.
    #[test]
    fn lego_plugs_sit_in_their_sockets() {
        use crate::ldraw::{parse_line, Conn, Library, Line, PartLine};
        let mut lib = Library::new(None);
        lego_pieces(&mut lib);
        let v = Vec3::new;
        let rows = [
            ("s\\58124s01.dat", FlexKind::PowerFunctions, "58124.dat", "0 -16 0 1 0 0 0 1 0 0 0 1", v(26.0, -9.0, 0.0), Vec3::X, Vec3::Z),
            ("u9320.dat", FlexKind::PoweredUp, "23816.dat", "0 0 0 1 0 0 0 1 0 0 0 1", v(0.0, 0.0, -14.0), -Vec3::Z, Vec3::X),
            ("23807.dat", FlexKind::PoweredUp, "23816.dat", "0 0 0 1 0 0 0 1 0 0 0 1", v(0.0, 0.0, -14.0), -Vec3::Z, Vec3::X),
            ("54732.dat", FlexKind::Ev3, "933c01.dat", "0 13 -9 -1 0 0 0 1 0 0 0 -1", v(0.0, 13.0, -23.0), -Vec3::Z, Vec3::X),
            ("s\\54732bs01.dat", FlexKind::Ev3, "933c01.dat", "0 -17 9 1 0 0 0 -1 0 0 0 -1", v(0.0, -17.0, -5.0), -Vec3::Z, Vec3::X),
        ];
        let turned = Mat4::from_translation(v(70.0, -8.0, 30.0)) * Mat4::from_rotation_y(0.9) * Mat4::from_rotation_x(0.4);
        let on_end = Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2);
        for (piece, kind, file, seat, start, way, across) in rows {
            let Line::Part(seat) = parse_line(&format!("1 16 {seat} {file}")) else { panic!() };
            for (i, inner) in [Mat4::IDENTITY, on_end, turned].into_iter().enumerate() {
                let hub = format!("hub{i}.dat");
                let line = PartLine { color: 16, m: inner, name: piece.into(), orig: None, hidden: false, glow: None }.text();
                lib.put_virtual(&hub, format!("0 Hub\n{line}\n").into_bytes());
                let conns = lib.part(&hub).conns.clone();
                let c = *conns.iter().find(|c| c.kind.wire_end() == kind.ends().map(|e| e.1)).expect(piece);
                assert_eq!(conns.len(), if kind == FlexKind::PowerFunctions { 3 } else { 1 }, "{piece} keeps its studs");
                for outer in [Mat4::IDENTITY, turned] {
                    let m = outer * inner;
                    let c = Conn { pos: outer.transform_point3(c.pos), axis: outer.transform_vector3(c.axis), ..c };
                    let s = FlexSpec { b: c.pos, db: c.axis, ub: plug_up(&outer, &c), ..spec(kind, 0.25) };
                    let (_, got, _) = cable(&s).parts.into_iter().rev().find(|p| p.2 == file).unwrap();
                    assert!(got.abs_diff_eq(m * seat.m, 0.01), "{piece} {i}: {got}, not {}", m * seat.m);
                    let (line, sides) = (centre_line(&s), wire_paths(&s).1);
                    let n = line.len() - 1;
                    assert!(line[n].distance(m.transform_point3(start)) < 0.01, "{piece} {i}: starts at {}", line[n]);
                    assert!((line[n - 1] - line[n]).normalize().dot(m.transform_vector3(way)) > 0.95, "{piece} {i}");
                    assert!(sides[n].dot(m.transform_vector3(across)).abs() > 0.999, "{piece} {i}: the ribbon lies across the plug");
                }
            }
        }
    }

    /// The ribbon goes on flat from the motor's own short wire, in its colour. The train motor's is
    /// drawn in two pieces where it bends: only the last one is loose.
    #[test]
    fn a_lego_cable_goes_on_from_the_motors_own_wire() {
        use crate::ldraw::Library;
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        lego_pieces(&mut ed.lib);
        ed.lib.put_virtual("train.dat", b"0 Train Motor\n1 256 0 5.5 53 0 0 -1 0.71 4.24 0 0.71 -4.24 0 s\\58124s03.dat\n1 256 0 5.5 60 0 0 -1 1 0 0 0 -8 0 s\\58124s03.dat\n".to_vec());
        let c = ed.lib.part("train.dat").conns.clone();
        assert!(c.len() == 1 && c[0].pos.distance(Vec3::new(0.0, 5.5, 60.0)) < 1e-3 && c[0].axis.distance(Vec3::Z) < 1e-3, "{c:?}");
        ed.lib.put_virtual("motor.dat", b"0 Motor\n4 16 -20 0 60 20 0 60 20 0 0 -20 0 0\n1 511 0 0 64 0 0 1 -1 0 0 0 -8 0 s\\23816s01.dat\n".to_vec());
        ed.lib.put_virtual("hub.dat", b"0 Hub\n1 71 0 0 0 1 0 0 0 1 0 0 0 1 u9320.dat\n".to_vec());
        let m = Mat4::from_translation(Vec3::new(10.0, -30.0, 5.0)) * Mat4::from_rotation_z(0.7);
        let (motor, hub) = (ed.add_part("motor.dat", m, 15), ed.add_part("hub.dat", Mat4::from_translation(Vec3::X * 300.0), 15));
        let end = |ed: &mut crate::editor::Editor, line: usize| {
            let i = ed.instances.iter().find(|i| i.line == line).cloned().unwrap();
            (line, crate::ldraw::world_conns(&mut ed.lib, &i)[0])
        };
        let (a, b) = (end(&mut ed, motor), end(&mut ed, hub));
        let s = ed.flex_spec(FlexKind::PoweredUp, b, a, 0.25).expect("clicked the other way round");
        assert!(s.a.distance(m.transform_point3(Vec3::Z * 64.0)) < 1e-3 && s.da.distance(Vec3::Z) < 1e-3);
        assert!(wire_paths(&s).1[0].dot(m.transform_vector3(Vec3::X)).abs() > 0.999, "as flat as the motor's own wire");
        ed.cur_color = 4;
        assert_eq!(ed.flex_color(&s), 511);
        assert_eq!(ed.flex_color(&FlexSpec { kind: FlexKind::Ev3, ..s }), 0);
        assert_eq!(ed.flex_color(&FlexSpec { kind: FlexKind::Rj11, ..s }), 4);
        let cable = ed.add_flexible(&s, 511);
        let name = ed.doc.part(cable).unwrap().name.clone();
        assert!(ed.lib.part(&name).conns.is_empty(), "no other cable starts at its plug");
        for k in [FlexKind::Ev3, FlexKind::PowerFunctions, FlexKind::Servo] {
            assert!(ed.flex_spec(k, a, b, 0.25).is_err(), "{k:?}");
        }
        assert!(ed.flex_spec(FlexKind::PoweredUp, a, a, 0.25).is_err(), "not from a motor to a motor");
    }

    /// Power Functions plugs stack: a cable's plug has a port on top (and its two studs, and no
    /// other connection). When the battery box moves, both cables follow; undo brings them back.
    #[test]
    fn power_functions_plugs_stack_and_follow_the_battery_box() {
        use crate::editor::Editor;
        use crate::ldraw::{world_conns, Conn, ConnKind, Library};
        let mut ed = Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        lego_pieces(&mut ed.lib);
        ed.lib.put_virtual("box.dat", b"0 Box\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\58124s01.dat\n".to_vec());
        ed.lib.put_virtual("motor.dat", b"0 Motor\n1 0 0 0 0 0 0 1 -1 0 0 0 -8 0 s\\58124s03.dat\n".to_vec());
        let conns = |ed: &mut Editor, line: usize| -> Vec<Conn> {
            let i = ed.instances.iter().find(|i| i.line == line).cloned().unwrap();
            world_conns(&mut ed.lib, &i)
        };
        let port = |ed: &mut Editor, line: usize| conns(ed, line).into_iter().find(|c| c.kind.wire_end() == Some("PowerFunctionsPort")).unwrap();
        let run = |ed: &mut Editor, motor: usize, to: usize| {
            let (a, b) = (conns(ed, motor)[0], port(ed, to));
            let s = ed.flex_spec(FlexKind::PowerFunctions, (motor, a), (to, b), 0.25).unwrap();
            ed.add_flexible(&s, 0)
        };
        let on = ed.add_part("box.dat", Mat4::IDENTITY, 15);
        let motors = [0.0, 100.0].map(|z| ed.add_part("motor.dat", Mat4::from_translation(Vec3::new(200.0, 40.0, z)), 15));
        let first = run(&mut ed, motors[0], on);
        let second = run(&mut ed, motors[1], first);
        for (cable, y) in [(first, -25.0), (second, -41.0)] {
            assert!(port(&mut ed, cable).pos.distance(Vec3::Y * y) < 1e-2, "each plug is 16 tall");
            let c = conns(&mut ed, cable);
            assert!(c.len() == 3 && c.iter().filter(|c| c.kind == ConnKind::Stud).count() == 2, "{c:?}");
        }
        let names = |ed: &Editor| [first, second].map(|l| ed.doc.part(l).unwrap().name.clone());
        let before = names(&ed);
        let m = Mat4::from_translation(Vec3::new(-40.0, -24.0, 60.0)) * Mat4::from_rotation_y(0.8);
        ed.push_undo();
        ed.doc.part_mut(on).unwrap().m = m;
        ed.changed();
        for (cable, y) in [(first, -25.0), (second, -41.0)] {
            assert!(port(&mut ed, cable).pos.distance(m.transform_point3(Vec3::Y * y)) < 1e-2, "{:?}", port(&mut ed, cable));
        }
        ed.undo();
        assert_eq!(names(&ed), before);
    }

    /// Writes the straight cables a palette shows: `BC_CABLES=<folder> cargo test palette_cables -- --ignored`.
    #[test]
    #[ignore]
    fn palette_cables() {
        let to = std::path::PathBuf::from(std::env::var("BC_CABLES").unwrap());
        for (k, n, end, cm) in [(FlexKind::Rj11, "RJ11 Cable", "", 20.0), (FlexKind::Rj11, "RJ11 Cable 40 cm", "-400", 40.0), (FlexKind::Servo, "Servo Cable", "", 20.0), (FlexKind::Motor, "DC Motor Cable", "", 20.0), (FlexKind::ThreePin, "3-Pin Cable", "", 20.0), (FlexKind::FourPin, "4-Pin I2C Cable", "", 20.0)] {
            // Their far plug lies the other way up, so the wires run straight.
            let ub = if matches!(k, FlexKind::ThreePin | FlexKind::FourPin) { Vec3::Y } else { -Vec3::Y };
            let s = FlexSpec { da: Vec3::Z, b: Vec3::Z * cm * 25.0, db: -Vec3::Z, ub, ..spec(k, 0.0) };
            let (name, bytes, _) = part_file(&s);
            let stem = format!("{}cable{end}", k.prefix());
            let text = String::from_utf8(bytes).unwrap().replace(&name, &format!("{stem}.dat"));
            let (_, rest) = text.split_once('\n').unwrap();
            std::fs::write(to.join(format!("{stem}.dat")), format!("0 {n}\n{rest}").replace('\n', "\r\n")).unwrap();
        }
    }

    #[test]
    fn a_band_loops_round_both_pulleys() {
        let s = FlexSpec { da: Vec3::Z, ..spec(FlexKind::Band, 0.0) };
        let p = centre_line(&s);
        // Every point lies on one of the circles or the straight runs between them.
        assert!(p.iter().all(|q| q.z.abs() < 1e-3));
        let near_a = p.iter().filter(|q| (q.distance(s.a) - 10.0).abs() < 0.1).count();
        let near_b = p.iter().filter(|q| (q.distance(s.b) - 20.0).abs() < 0.1).count();
        assert!(near_a > 5 && near_b > 5);
        // Two straight runs (about 200 each) plus the arcs.
        let l = length(&p, true);
        assert!(l > 400.0 && l < 520.0, "{l}");
    }

    #[test]
    fn the_part_file_is_ldraw_and_named_by_its_shape() {
        let (name, bytes, len) = part_file(&spec(FlexKind::Hose, 0.3));
        let text = String::from_utf8(bytes).unwrap();
        assert!(is_flex(&name) && text.starts_with("0 Flexible Hose"));
        assert!(text.lines().filter(|l| l.starts_with("3 16 ")).count() > 100);
        assert!(len > 10.0);
        assert_eq!(part_file(&spec(FlexKind::Hose, 0.3)).0, name, "the same shape gets the same name");
        assert_ne!(part_file(&spec(FlexKind::Hose, 0.5)).0, name);
    }
}
