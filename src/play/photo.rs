//! Render in Play: what is there at this moment, for the photo-real picture (`pathtrace`) and for the quick view that the
//! shot is set up with.

use super::sky::Sky;
use super::{Eye, Play};
use crate::editor::Editor;
use crate::ldraw::Instance;
use crate::pathtrace::{env, plates::Plates, Background, Lighting, Piece, Pieces, Scene, Settings};
use crate::render::{self, Air, Camera, Floor, Mesh};
use glam::{Mat4, Vec3};
use std::sync::Arc;

/// So many faces at most are built of real parts; what is left then has its plain shape.
const MOST: usize = 1_600_000;
/// So many times as it looks does what shines fall on what is round it: a brick is a small lamp.
const LAMPS: f32 = 18.0;
/// Smaller than this (the studs of it, in points of the picture) it has its plain shape too.
const SMALL: f32 = 1.3;

/// These settings for a picture of Play: the sun stands where it does in the view, with the clouds that are there, and is
/// as strong as on a clear day.
pub fn outside(set: Settings) -> Settings {
    let day = match set.lighting {
        Lighting::Daylight => [2.8, 0.6],
        Lighting::Sunset => [2.4, 0.8],
        Lighting::Cloudy => [1.0, 0.62],
        _ => [1.0; 2],
    };
    let clouds = Sky::of(set.lighting).look(false).2.clouds;
    Settings { floor: false, sun: Some(super::sky::sun(set.lighting).into()), clouds, light_strength: set.light_strength * day[0], exposure: set.exposure * day[1], ..set }
}

impl Play {
    /// The camera as it is now, as one that turns about a point.
    fn camera(&mut self, aspect: f32) -> Camera {
        let mut cam = self.look(0.0);
        self.scene(&mut cam, aspect, false);
        if let Some([eye, way, _]) = self.sees() {
            let (eye, way) = ((eye - self.base()).as_vec3(), way.as_vec3().normalize_or(Vec3::NEG_Z));
            cam = Camera { target: eye + way * 60.0, dist: 60.0, yaw: (-way.x).atan2(-way.z), pitch: way.y.asin(), fov: self.sight.to_radians(), ..cam };
        }
        cam
    }

    /// Whether this looks out of the head of the minifig that drives: it doesn't see that itself.
    fn in_head(&self, eye: Vec3) -> bool {
        let (Some(f), Some(c)) = (self.face(), &self.car) else { return false };
        (c.now_at(f.head, f.eyes) - self.base()).as_vec3().distance(eye) < 14.0
    }

    /// Where this camera is, if it looks at the car from outside.
    fn from(&self, cam: &Camera) -> Option<glam::DVec3> {
        Some(cam.eye().as_dvec3() + self.base()).filter(|_| self.sees().is_none())
    }

    /// The floor for the quick view, in about the colours of that light.
    fn floor_for(&self, cam: &Camera, aspect: f32, set: &Settings) -> Floor {
        let (colour, mut back, mut air) = match set.lighting {
            Lighting::Studio => ([0.66, 0.68, 0.70], [0.86, 0.87, 0.88], Air::NONE),
            Lighting::Dark | Lighting::Black => ([0.22, 0.23, 0.24], [0.08, 0.08, 0.09], Air::NONE),
            l => Sky::of(l).look(false),
        };
        if let Background::Colour(c) = set.background {
            (back, air.open) = (c.map(|c| c as f32 / 255.0), false);
        }
        let far = (cam.dist * 14.0 + 4000.0).max(if self.ground.turf.is_some() { 160_000.0 } else { 24_000.0 });
        let cam = Camera { sees: far, ..*cam };
        let wide = self.car.as_ref().map_or(200.0, |c| c.size() as f32 * 2.0).clamp(200.0, 1500.0);
        Floor { view: cam.view_proj(aspect), eye: cam.eye(), colour, back, far, mid: cam.target, wide, air }
    }

    /// Lifts this camera out of a hill, and off the floor.
    pub fn over_ground(&self, cam: &mut Camera) {
        while cam.pitch < 1.54 && {
            let at = cam.eye().as_dvec3() + self.base();
            at.y > -self.ground.high(at) - 12.0
        } {
            cam.pitch = (cam.pitch + 0.02).min(1.55);
        }
    }

    /// Which way round (`Camera::yaw`) the car is seen from behind.
    pub fn behind(&self) -> f32 {
        self.car.as_ref().map_or(0.0, |c| (-c.heading().x).atan2(-c.heading().z) as f32)
    }

    /// The light of the sky that is there.
    pub fn light(&self) -> Lighting {
        self.sky.light()
    }

    /// Changes whenever anything in the picture does.
    pub fn stand(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.made_all().hash(&mut h);
        self.players().iter().for_each(|p| p.skids.stamp().hash(&mut h));
        for (k, m) in self.poses(self.base(), false, None) {
            (k, m.to_cols_array().map(f32::to_bits)).hash(&mut h);
        }
        h.finish()
    }
}

impl Editor {
    /// Play's camera as it is now, for a picture of this shape.
    pub fn play_camera(&mut self, aspect: f32) -> Camera {
        self.play().camera(aspect)
    }

    /// The quick view of Play from `cam`. `gpu` keeps what was sent to the graphics card before, for as long as `made` stays.
    pub fn play_quick(&mut self, cam: &Camera, set: &Settings, size: [u32; 2], last: &mut Option<(render::Headless, u64)>) -> Result<image::RgbaImage, String> {
        let made = self.play().made_all();
        if last.as_ref().is_none_or(|l| l.1 != made) {
            let meshes = self.play_meshes();
            let mut h = match last.take() {
                Some((h, _)) => h,
                None => render::Headless::new()?,
            };
            h.keep_pieces(&meshes);
            *last = Some((h, made));
        }
        let p = self.play();
        let floor = p.floor_for(cam, size[0] as f32 / size[1].max(1) as f32, set);
        let at = p.poses(p.base(), p.in_head(cam.eye()), p.from(cam));
        let h = &mut last.as_mut().unwrap().0;
        h.mark(p.lots(), p.base().as_vec3());
        h.kept(&at, &floor, size)
    }

    /// All that is in Play now, for a photo-real picture so many points high from `cam`: what is near built of its parts,
    /// what is far or beside the picture in its plain shape.
    pub fn play_scene(&mut self, cam: &Camera, size: [u32; 2]) -> Scene {
        self.dress_track();
        let p = self.play();
        let headless = p.in_head(cam.eye());
        let at = p.poses(p.base(), headless, p.from(cam));
        let car = p.pieces();
        let n = car.len();
        // What is only known by its look is taken from there.
        let mut parts: Vec<Vec<Instance>> = car;
        parts.extend(p.ground.parts().map(<[Instance]>::to_vec));
        let looks: Vec<Arc<Mesh>> = p.ground.meshes().cloned().collect();
        let look = |k: usize| k.checked_sub(n).and_then(|k| looks.get(k)).map(|m| &**m);

        let mut made = Pieces::default();
        let mut near: Vec<Option<Piece>> = Vec::new();
        let mut far: Vec<Option<Piece>> = Vec::new();
        // (of the pieces that things can break into most are never seen)
        let mut used = vec![false; parts.len()];
        at.iter().for_each(|x| used[x.0] = true);
        for (k, of) in parts.iter().enumerate() {
            if !used[k] {
                near.push(None);
                far.push(None);
                continue;
            }
            let m = look(k);
            let is = |m: &Mesh| !m.opaque.is_empty() || !m.trans.is_empty();
            near.push(if of.is_empty() { m.filter(|m| is(m)).map(|m| made.mesh(m)) } else { Some(made.parts(&mut self.lib, of)) });
            far.push(m.and_then(|m| m.far.as_ref()).map(|m| made.mesh(m)));
        }
        // The car itself, everything that has only one look, and then the largest first.
        let round: Vec<(Vec3, f32)> = (0..parts.len())
            .map(|k| {
                let of = |v: &Mesh| v.opaque.iter().chain(&v.trans).map(|v| Vec3::from(v.pos)).fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(p), b.max(p)));
                let (a, b) = look(k).filter(|_| far[k].is_some()).map_or((Vec3::ZERO, Vec3::ZERO), of);
                ((a + b) / 2.0, a.distance(b) / 2.0)
            })
            .collect();
        let zoom = 1.0 / (cam.fov * 0.5).tan();
        let view = Camera { sees: 200_000.0, ..*cam }.view_proj(size[0] as f32 / size[1].max(1) as f32);
        let row = [0, 1, 2, 3].map(|k| view.row(k));
        let sides = [row[3] + row[0], row[3] - row[0], row[3] + row[1], row[3] - row[1]];
        let stud = |k: usize, m: &Mat4| {
            let (mid, r) = (m.transform_point3(round[k].0), round[k].1);
            let away = (mid.distance(cam.eye()) - r).max(1.0);
            // (what is beside the picture is seen only as its shadow and in what shines)
            let out = sides.iter().any(|s| s.truncate().dot(mid) + s.w < -r * s.truncate().length());
            12.0 * zoom * size[1] as f32 / 2.0 / away * if out { 0.12 } else { 1.0 }
        };
        let mut two: Vec<(f32, usize, Mat4)> = Vec::new();
        let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
        for (k, m) in &at {
            match (&near[*k], &far[*k]) {
                (Some(_), Some(_)) => two.push((stud(*k, m), *k, *m)),
                (Some(x), None) => {
                    made.put(x, m);
                    if *k < n {
                        let [a, b] = x.bounds(m);
                        (low, high) = (low.min(a), high.max(b));
                    }
                }
                _ => {}
            }
        }
        two.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (stud, k, m) in &two {
            let x = near[*k].as_ref().filter(|x| *stud > SMALL && made.count() + x.triangles() < MOST);
            made.put(x.or(far[*k].as_ref()).unwrap(), m);
        }
        let p = self.play();
        let grey = env::TECHNIC_GREY;
        let ground = env::Ground::plain(true, 0.0, [10.0; 2], grey);
        // The marks of the tyres, in the colours of what they lie on.
        let laid = at.iter().find_map(|(k, m)| {
            let l = look(*k)?;
            Some((l.hills.as_ref().map(|h| h.cells.clone()).or(l.mosaic.clone())?, m.inverse()))
        });
        let base = p.base();
        let cell = |q: glam::DVec3| {
            let (c, into) = laid.as_ref()?;
            let d = into.transform_point3((q - base).as_vec3());
            let (x, y) = (((d.x - c.low[0]) / 20.0).floor(), ((d.z - c.low[1]) / 20.0).floor());
            let one = (x >= 0.0 && y >= 0.0 && x < c.wide as f32).then(|| c.cells.get(y as usize * c.wide as usize + x as usize)).flatten()?;
            (one[3] & render::LIES != 0).then_some([one[0], one[1], one[2]])
        };
        for q in p.players() {
            let marks = q.skids.seen(base, 30_000.0, p.ground.steps().as_ref(), grey, &cell);
            if !marks.opaque.is_empty() {
                let m = made.mesh(&marks);
                made.put(&m, &Mat4::IDENTITY);
            }
        }
        let plates = at.iter().find_map(|(k, m)| {
            let look = look(*k)?;
            match (&look.hills, &look.mosaic) {
                (Some(h), _) => Some(Plates::new(&h.cells, &p.ground.land.as_ref()?.high, m)),
                (_, Some(f)) => Some(Plates::new(f, &[], m)),
                _ => None,
            }
        });
        let mut s = made.done(if low.x < high.x { [low, high] } else { [Vec3::ZERO; 2] }, Some(ground), plates);
        s.light_up(cam.target, cam.dist * 0.5, LAMPS);
        s
    }

    /// A photo-real picture of Play from the camera that follows the car, and what it was made on.
    pub fn play_photo(&mut self, set: Settings) -> (image::RgbaImage, String) {
        let size = [set.width, set.height];
        let cam = self.play_shot(size[0] as f32 / size[1].max(1) as f32);
        let scene = self.play_scene(&cam, size);
        let mut device = String::new();
        let img = crate::pathtrace::render_scene(&scene, &cam, outside(set), &Default::default(), |p| {
            device = p.device.clone();
            true
        });
        (img, device)
    }

    /// The camera of `play_picture`: a little from the side, or at the place it was told to show.
    fn play_shot(&mut self, aspect: f32) -> Camera {
        let p = self.play();
        p.settle();
        let glance = p.glance.take();
        if glance.is_none() && p.eye == Eye::Driver {
            return p.camera(aspect);
        }
        let mut cam = p.look(0.0);
        cam.yaw += 0.6;
        if let Some((at, yaw)) = glance {
            (p.at, cam.yaw) = (at, yaw);
        }
        cam.pitch = p.clear(&cam);
        cam.target = (p.at - p.base()).as_vec3() + Vec3::Y * -8.0;
        cam
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::floor::{Do, Kind};

    fn set(w: u32, h: u32, lighting: Lighting) -> Settings {
        Settings { width: w, height: h, samples: 6, lighting, gpu: false, ..Settings::default() }
    }

    /// The mean colour of a part of a picture (shares of its width and height).
    fn mean(img: &image::RgbaImage, x: [f32; 2], y: [f32; 2]) -> [f32; 3] {
        let (w, h) = (img.width() as f32, img.height() as f32);
        let all: Vec<_> = img.enumerate_pixels().filter(|p| (x[0] * w..x[1] * w).contains(&(p.0 as f32)) && (y[0] * h..y[1] * h).contains(&(p.1 as f32))).map(|p| p.2.0).collect();
        [0, 1, 2].map(|c| all.iter().map(|p| p[c] as f32).sum::<f32>() / all.len() as f32)
    }

    #[test]
    fn what_stands_on_the_floor_is_in_the_picture() {
        let mut ed = crate::play::tests::opened();
        let cam = ed.play_camera(1.6);
        let plain = ed.play_scene(&cam, [320, 200]).triangles();
        assert!(plain > 100, "{plain}");
        let was = ed.play().stand();
        assert_eq!(was, ed.play().stand());
        ed.floor(Do::Add(Kind::Ramp)).unwrap();
        assert_ne!(was, ed.play().stand());
        assert!(ed.play_scene(&cam, [320, 200]).triangles() > plain);
        assert_eq!(ed.play().light(), Lighting::Daylight);
        ed.play().sky = Sky::Night;
        assert_eq!((ed.play().light(), outside(set(9, 9, Lighting::Night)).clouds > 0.0), (Lighting::Night, true));
        // The floor goes on to the horizon, and nothing is under the car but the floor.
        let (img, on) = ed.play_photo(set(120, 80, Lighting::Studio));
        assert!(on.starts_with("CPU"), "{on}");
        let (floor, sky) = (mean(&img, [0.0, 1.0], [0.9, 1.0]), mean(&img, [0.0, 1.0], [0.0, 0.04]));
        assert!(floor.iter().all(|c| (60.0..225.0).contains(c)), "{floor:?} {sky:?}");
    }

    #[test]
    fn a_track_and_hills_are_in_the_picture() {
        let mut ed = crate::play::tests::opened();
        ed.floor(Do::Track(0)).unwrap();
        let p = ed.play();
        p.see("above", Some(3000.0)).unwrap();
        let (road, _) = ed.play_photo(set(120, 80, Lighting::Daylight));
        // Dry grass and grey tiles, not the light floor alone.
        let c = mean(&road, [0.0, 1.0], [0.0, 1.0]);
        assert!(c[0] < 170.0 && c[2] < 160.0, "{c:?}");
        // What is near is built of its parts, what is far has its plain shape.
        let cam = ed.play_camera(1.5);
        let (small, large) = (ed.play_scene(&cam, [60, 40]).triangles(), ed.play_scene(&cam, [3000, 2000]).triangles());
        assert!(large > small && large < MOST + 400_000, "{small} {large}");
        ed.lay_playground(&serde_json::from_str(crate::play::land::OWN[0].3).unwrap()).unwrap();
        let cam = ed.play_camera(1.5);
        let s = ed.play_scene(&cam, [300, 200]);
        // Straight down beside the car lies the hill's top as high as the car's world has it.
        let p = ed.play();
        for (x, z) in [(400.0f32, 60.0f32), (-900.0, 300.0), (150.0, -2100.0), (2600.0, 1700.0)] {
            let at = p.base() + glam::DVec3::new(x as f64, 0.0, z as f64);
            let high = p.ground.high(at) as f32;
            let t = s.pick(Vec3::new(x, -2000.0, z), Vec3::Y).unwrap();
            let got = 2000.0 - t;
            // (or on a stud there, or on something that stands there)
            assert!(got >= high - 4.5, "{x} {z}: {got} and {high}");
        }
    }

    #[test]
    fn the_minifigs_own_head_is_not_before_its_eyes() {
        let mut ed = crate::play::tests::opened();
        let cam = ed.play_camera(1.5);
        assert!(!ed.play().in_head(cam.eye()));
    }
}
