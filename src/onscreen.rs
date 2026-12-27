//! The model as the 3D view shows it, on the graphics card in handfuls of parts: after an edit, or while a part is
//! dragged, only the handfuls that changed are made and sent again.

use crate::ldraw::{ColourTable, Instance, Library, PartGeom};
use crate::render::{drawn_apart, seams_on, Buffers, Gpu, Look, Mesh};
use eframe::wgpu;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// So many faces and edges make a handful (one part with more is one by itself).
const FULL: usize = 12_000;

#[derive(Default)]
pub struct OnScreen {
    lots: Vec<Handful>,
    /// What all of them depend on.
    colours: Option<ColourTable>,
    seams: bool,
    /// The lines on the ground.
    grid: Option<Buffers>,
}

struct Handful {
    parts: Vec<(Instance, Look)>,
    shapes: Vec<Arc<PartGeom>>,
    /// Until it is on the card.
    made: Option<[Mesh; 2]>,
    card: [Buffers; 2],
}

/// Whether two parts look alike in every way.
fn alike(a: &(Instance, Look), b: &(Instance, Look)) -> bool {
    a.1 == b.1 && (a.0.line, a.0.color, a.0.m) == (b.0.line, b.0.color, b.0.m) && a.0.name == b.0.name && a.0.glow == b.0.glow
}

impl OnScreen {
    /// Shows these parts from now on; how many handfuls had to be made for that.
    pub fn show(&mut self, lib: &mut Library, parts: Vec<(Instance, Look)>) -> usize {
        if self.seams != seams_on() || self.colours.as_ref() != Some(&lib.colours) {
            (self.seams, self.colours) = (seams_on(), Some(lib.colours.clone()));
            self.lots.clear();
        }
        let mut before = std::mem::take(&mut self.lots).into_iter();
        let mut weight = FULL;
        for p in parts {
            let shape = lib.part(&p.0.name);
            let own = shape.tris.len() + shape.edges.len();
            // (what is being placed is apart from the rest: it moves with the mouse)
            if weight + own > FULL || p.0.line == usize::MAX {
                self.lots.push(Handful { parts: vec![], shapes: vec![], made: None, card: Default::default() });
                weight = 0;
            }
            weight += own;
            let lot = self.lots.last_mut().unwrap();
            lot.parts.push(p);
            lot.shapes.push(shape);
        }
        let mut new = Vec::new();
        for lot in &mut self.lots {
            let same = |b: &Handful| b.parts.len() == lot.parts.len() && b.parts.iter().zip(&lot.parts).all(|(a, b)| alike(a, b)) && b.shapes.iter().zip(&lot.shapes).all(|(a, b)| Arc::ptr_eq(a, b));
            match before.next().filter(same) {
                Some(b) => *lot = b,
                None => new.push(lot),
            }
        }
        // Many at once are made side by side.
        let (n, next) = (new.len(), AtomicUsize::new(0));
        let new: Vec<Mutex<&mut Handful>> = new.into_iter().map(Mutex::new).collect();
        let (colours, seams) = (&lib.colours, self.seams);
        let work = || {
            while let Some(lot) = new.get(next.fetch_add(1, Ordering::Relaxed)) {
                let mut lot = lot.lock().unwrap();
                lot.made = Some(drawn_apart(&lot.shapes, colours, &lot.parts, true, seams));
            }
        };
        let hands = std::thread::available_parallelism().map_or(1, |n| n.get()).min(n);
        std::thread::scope(|s| {
            (1..hands).for_each(|_| {
                s.spawn(work);
            });
            work();
        });
        n
    }

    /// The lines on the ground (None: none).
    pub fn ground(&mut self, dev: &wgpu::Device, grid: Option<&Mesh>) {
        self.grid = grid.map(|m| Gpu::buffers(dev, m));
    }

    /// All of it on the card, in the order in which it is drawn.
    pub fn on_card(&mut self, dev: &wgpu::Device) -> Buffers {
        for lot in &mut self.lots {
            if let Some(m) = lot.made.take() {
                lot.card = m.map(|m| Gpu::buffers(dev, &m));
            }
        }
        // (light that shines through clear faces comes after all of these)
        let all = || (0..2).flat_map(|k| self.lots.iter().map(move |l| &l.card[k])).chain(&self.grid);
        [0, 1, 2].map(|k| all().flat_map(|b| b[k].iter().cloned()).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creator::Creator;
    use crate::editor::Editor;
    use crate::render::build_mesh;
    use glam::{Mat4, Vec3};

    fn row(n: usize) -> Vec<(Instance, Look)> {
        let part = |k: usize| Instance { line: k, step: 0, m: Mat4::from_translation(Vec3::new(k as f32 * 50.0, 0.0, 0.0)), color: [4, 1, 47][k % 3], name: "3001.dat".into(), glow: None, glue: None };
        (0..n).map(|k| (part(k), Look::Lit)).collect()
    }

    fn drawn(s: &OnScreen) -> Vec<[Vec<crate::render::Vertex>; 3]> {
        s.lots.iter().map(|l| l.made.as_ref().unwrap()).map(|m| [m[0].opaque.clone(), m[0].lines.clone(), m[0].trans.clone()]).collect()
    }

    #[test]
    fn turning_the_view_makes_nothing_anew() {
        let mut ed = Editor::new(Library::new(None), None, Creator::new(None, None));
        ed.mesh_dirty = false;
        ed.orbit(40.0, -12.0);
        assert!(!ed.mesh_dirty, "the parts are where they were: turning the view must not build the model again");
    }

    #[test]
    fn handfuls_show_the_same_as_all_at_once() {
        let mut lib = Library::new(None);
        let mut s = OnScreen::default();
        let parts = row(400);
        let n = s.show(&mut lib, parts.clone());
        assert!(n > 2, "only {n} handfuls");
        let (all, lots) = (build_mesh(&mut lib, &parts, true), drawn(&s));
        for (k, want) in [&all.opaque, &all.lines, &all.trans].into_iter().enumerate() {
            let is: Vec<_> = lots.iter().flat_map(|l| l[k].iter().copied()).collect();
            assert!(!is.is_empty() && bytemuck::cast_slice::<_, u8>(&is) == bytemuck::cast_slice::<_, u8>(want), "not the same: {k}");
        }
    }

    #[test]
    fn only_the_handful_that_changed_is_made_again() {
        let mut lib = Library::new(None);
        let mut s = OnScreen::default();
        let mut parts = row(400);
        let n = s.show(&mut lib, parts.clone());
        assert_eq!(s.show(&mut lib, parts.clone()), 0, "nothing changed");
        parts[200].0.m = Mat4::from_translation(Vec3::new(0.0, -80.0, 0.0));
        assert_eq!(s.show(&mut lib, parts.clone()), 1, "one part was dragged");
        parts[7].1 = Look::Selected;
        assert_eq!(s.show(&mut lib, parts.clone()), 1, "one part was selected");
        let ghost = |x: f32| (Instance { line: usize::MAX, m: Mat4::from_translation(Vec3::new(x, 0.0, 0.0)), ..parts[0].0.clone() }, Look::Ghost);
        for x in [10.0, 20.0, 30.0] {
            let with: Vec<_> = parts.iter().cloned().chain([ghost(x)]).collect();
            assert_eq!(s.show(&mut lib, with), 1, "only the part that is being placed moved");
        }
        assert_eq!(s.lots.len(), n + 1);
        assert_eq!(s.lots.last().unwrap().parts.len(), 1);
        // Other colours: all of it.
        lib.colours.load_ldconfig(b"0 !COLOUR Red CODE 4 VALUE #00FF00 EDGE #333333\n");
        assert_eq!(s.show(&mut lib, parts), n);
    }
}
