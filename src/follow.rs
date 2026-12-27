//! Cables follow what is done to the model: they stay plugged into what is moved, and go round what is put in
//! their way. Finding that out needs no window, so it can be done beside it.

use crate::flex::{FlexKind, is_flex, plug_up};
use crate::lay::{Laid, among, laid};
use crate::ldraw::{Conn, Instance, Library, world_conns};
use crate::tools::build_box;
use glam::{Mat4, Vec3};

/// A model before and after an edit.
pub struct Edit {
    pub old: Vec<Instance>,
    pub new: Vec<Instance>,
    /// The same parts, only moved: `old` and `new` go together one by one.
    pub moves: bool,
    /// For each of `new` whether it is new or stands somewhere else, and what is gone from where it was.
    pub fresh: Vec<bool>,
    pub gone: Vec<Instance>,
    /// The flexible ones of `new` that can be laid again.
    pub cables: Vec<usize>,
    /// The ground that they fall to.
    pub ground: f32,
}

impl Edit {
    /// Lays the cables again that the edit moved, or that something was put in the way of.
    pub fn follow(self, lib: &mut Library) -> Laid {
        let Edit { old, new, moves, fresh, gone, cables, ground } = self;
        let cables: Vec<_> = cables.into_iter().filter_map(|k| laid(lib, &new[k]).map(|(s, way)| (k, s, way))).collect();
        // The connections with a cable's end in them, where they were and where they are.
        let ends: Vec<Vec3> = cables.iter().flat_map(|c| [c.1.a, c.1.b]).collect();
        let taken = |c: &Conn| ends.iter().any(|e| e.distance_squared(c.pos) < 0.25);
        let same = |kind: FlexKind, c: &Conn, p: Vec3, d: Vec3| c.pos.distance(p) < 0.5 && if kind.plugged() { c.kind.mark().is_some() && c.axis.dot(d) > 0.99 } else { c.axis.dot(d).abs() > 0.99 };
        let (mut now, mut moved) = (Vec::new(), Vec::new());
        for (o, n) in old.iter().zip(&new).filter(|(o, n)| moves && o.name == n.name) {
            for (w, c) in world_conns(lib, o).into_iter().zip(world_conns(lib, n)) {
                if taken(&c) {
                    now.push(c);
                }
                if o.m != n.m && taken(&w) {
                    moved.push((w, c, plug_up(&n.m, &c)));
                }
            }
        }
        // Where the whole model stands, before and after.
        let (was, is) = (build_box(lib, &old), build_box(lib, &new));
        let rigid = new.iter().any(|i| !is_flex(&i.name));
        let sunk = (was.max.y - is.max.y).abs() > 0.05;
        let news: Vec<Instance> = new.iter().zip(&fresh).filter(|(i, f)| **f && !is_flex(&i.name)).map(|(i, _)| i.clone()).collect();
        let (news, away) = (among(lib, &news), among(lib, &gone));
        let mut again = Vec::new();
        for (k, mut s, way) in cables {
            let follow = |p: &mut Vec3, d: &mut Vec3, u: &mut Vec3| {
                let Some((w, c, up)) = moved.iter().find(|(w, _, _)| same(s.kind, w, *p, *d)) else { return false };
                // Still plugged in, unless its own part turned about the plug.
                if now.iter().any(|c| same(s.kind, c, *p, *d)) && !same(s.kind, c, *p, *d) {
                    return false;
                }
                // A hose may leave its connection against the way that points.
                (*p, *d, *u) = (c.pos, if w.axis.dot(*d) < 0.0 { -c.axis } else { c.axis }, *up);
                true
            };
            let (a, b) = (follow(&mut s.a, &mut s.da, &mut s.ua), follow(&mut s.b, &mut s.db, &mut s.ub));
            if a || b {
                // Plugs stacked on this cable's own (Power Functions) go along; they come later in the model.
                let ports = |lib: &mut Library, i: &Instance| world_conns(lib, i).into_iter().filter(|c| c.kind.wire_end().is_some()).collect::<Vec<_>>();
                let was = ports(lib, &new[k]);
                if !was.is_empty() {
                    let (name, bytes, _) = crate::flex::part_file(&s);
                    lib.custom.insert(name.clone(), bytes);
                    let is = Instance { name, m: Mat4::from_translation(s.a), ..new[k].clone() };
                    for (w, c) in was.into_iter().zip(ports(lib, &is)) {
                        now.retain(|k| !same(s.kind, k, w.pos, w.axis));
                        now.push(c);
                        moved.push((w, c, plug_up(&is.m, &c)));
                    }
                }
                again.push((k, s));
                continue;
            }
            // One that this edit itself put there or moved is as the person wants it.
            if fresh[k] {
                continue;
            }
            // What it lay on, or went round, may be gone, and the ground may be another one.
            let loose = if s.falls {
                rigid && (sunk || away.iter().any(|o| {
                    let b = o.geom.bbox().transformed(&o.m);
                    let room = Vec3::splat(s.kind.half_wide() + 3.0);
                    way.iter().any(|p| p.cmpge(b.min - room).all() && p.cmple(b.max + room).all())
                }))
            } else {
                // Led round something: straight there again if that is gone.
                let bend = crate::flex::centre_line(&s);
                let round = way.len() != bend.len() || way.iter().zip(&bend).any(|(p, q)| p.distance(*q) > 0.1);
                round && !crate::lay::through(&s, &bend, &away).is_empty()
            };
            if loose || !crate::lay::through(&s, &way, &news).is_empty() {
                again.push((k, s));
            }
        }
        Laid::find(lib, new, &again, ground)
    }
}
