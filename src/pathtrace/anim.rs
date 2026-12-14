//! Animations (Studio's render animations): a turntable (the camera goes once round the model)
//! or the build, one frame per step, each frame photo-real (graphics card when there is one) or
//! a quick view picture, written as a looping GIF and as numbered PNG frames beside it.

use super::*;
use crate::ldraw::Instance;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimKind {
    /// Once round the model.
    Turntable,
    /// The model built up step by step.
    Steps,
}

/// One frame to draw: what is in it and where the camera is.
pub struct Frame {
    pub insts: Vec<Instance>,
    pub cam: Camera,
}

/// Writes the frames as `path` (a looping GIF, `fps` frames a second) and as PNGs in
/// "<name> frames" beside it; returns that folder.
pub fn write_animation(frames: &[image::RgbaImage], fps: u32, path: &Path) -> Result<PathBuf, String> {
    use image::codecs::gif::{GifEncoder, Repeat};
    let dir = path.with_file_name(format!("{} frames", path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "animation".into())));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for (k, f) in frames.iter().enumerate() {
        f.save(dir.join(format!("frame-{:03}.png", k + 1))).map_err(|e| e.to_string())?;
    }
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = GifEncoder::new_with_speed(std::io::BufWriter::new(file), 10);
    enc.set_repeat(Repeat::Infinite).map_err(|e| e.to_string())?;
    let delay = image::Delay::from_numer_denom_ms(1000, fps.clamp(1, 60));
    enc.encode_frames(frames.iter().map(|f| image::Frame::from_parts(f.clone(), 0, 0, delay))).map_err(|e| e.to_string())?;
    Ok(dir)
}

impl crate::editor::Editor {
    /// The frames of an animation of what the view shows: `count` turntable frames, or one
    /// frame per step.
    pub fn animation_frames(&mut self, kind: AnimKind, count: u32) -> Vec<Frame> {
        let all = self.visible_instances_all_steps();
        match kind {
            AnimKind::Turntable => (0..count.clamp(2, 720))
                .map(|k| {
                    let mut cam = self.cam;
                    cam.yaw += std::f32::consts::TAU * k as f32 / count as f32;
                    Frame { insts: all.clone(), cam }
                })
                .collect(),
            AnimKind::Steps => {
                let last = all.iter().map(|i| i.step).max().unwrap_or(0);
                (0..=last).map(|s| Frame { insts: all.iter().filter(|i| i.step <= s).cloned().collect(), cam: self.cam }).collect()
            }
        }
    }

    /// Every part that isn't hidden, whatever step the view is at.
    fn visible_instances_all_steps(&self) -> Vec<Instance> {
        self.instances.iter().filter(|i| self.doc.part(i.line).is_none_or(|p| !p.hidden)).cloned().collect()
    }

    /// Renders an animation and writes it (MCP and the window's quick mode run here).
    /// `photo`: path-traced frames with `set`; otherwise quick view pictures.
    pub fn render_animation(&mut self, kind: AnimKind, count: u32, fps: u32, photo: bool, set: Settings, path: &Path, mut report: impl FnMut(usize, usize) -> bool) -> Result<(usize, PathBuf), String> {
        let frames = self.animation_frames(kind, count);
        let glows = self.glows();
        let all = self.visible_instances_all_steps();
        let floor = scene_lit(&mut self.lib, &all, &glows).hi.y;
        let mut out = Vec::new();
        let n = frames.len();
        for (k, f) in frames.into_iter().enumerate() {
            let img = if photo {
                let sc = scene_lit(&mut self.lib, &f.insts, &glows);
                render_scene(&sc, &f.cam, Settings { floor_at: Some(floor), ..set }, &AtomicBool::new(false), |_| true)
            } else {
                let keep = (self.cam, self.step, self.all_steps);
                self.cam = f.cam;
                if kind == AnimKind::Steps {
                    self.all_steps = false;
                    self.step = k;
                }
                let bg = match set.background {
                    Background::Transparent => [255, 255, 255, 0],
                    Background::Colour(c) => [c[0], c[1], c[2], 255],
                    Background::Environment => [237, 240, 245, 255],
                };
                let img = self.picture(set.width, set.height, bg).0;
                (self.cam, self.step, self.all_steps) = keep;
                img
            };
            out.push(img);
            if !report(k + 1, n) {
                break;
            }
        }
        let dir = write_animation(&out, fps, path)?;
        Ok((out.len(), dir))
    }
}

/// A photo-real animation on its own thread: the scenes are made first (they need the parts
/// library), then each frame is rendered and the GIF written. Progress counts frames.
pub fn start(frames: Vec<(Arc<Scene>, Camera)>, set: Settings, fps: u32, path: PathBuf, ctx: eframe::egui::Context) -> Job {
    let total = frames.len() as u32;
    let progress = Arc::new(Mutex::new(Progress { total, device: "animation".into(), ..Default::default() }));
    let cancel = Arc::new(AtomicBool::new(false));
    let (p, c) = (progress.clone(), cancel.clone());
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        let mut done = Vec::new();
        for (k, (sc, cam)) in frames.iter().enumerate() {
            if c.load(Ordering::Relaxed) {
                break;
            }
            let mut dev = String::new();
            let img = render_scene(sc, cam, set, &c, |pr| {
                dev = pr.device.clone();
                // The frame coming up shows while it improves.
                if let (Some(i), Ok(mut g)) = (&pr.image, p.try_lock()) {
                    g.image = Some(i.clone());
                    g.seconds = started.elapsed().as_secs_f32();
                    ctx.request_repaint();
                }
                !c.load(Ordering::Relaxed)
            });
            {
                let mut g = p.lock().unwrap();
                g.passes = k as u32 + 1;
                g.seconds = started.elapsed().as_secs_f32();
                g.image = Some(img.clone());
                g.device = format!("frame {} of {total}, {dev}", k + 1);
            }
            done.push(img);
            ctx.request_repaint();
        }
        let note = match write_animation(&done, fps, &path) {
            Ok(dir) => format!("saved {} frames as {} and in {}", done.len(), path.display(), dir.display()),
            Err(e) => format!("could not save the animation: {e}"),
        };
        let mut g = p.lock().unwrap();
        g.done = true;
        g.device = note;
        ctx.request_repaint();
    });
    Job { progress, cancel, settings: set }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gif_and_frames_are_written() {
        let dir = std::env::temp_dir().join(format!("bc-anim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let frames: Vec<image::RgbaImage> = (0..3).map(|k| image::RgbaImage::from_pixel(8, 6, image::Rgba([k * 80, 10, 10, 255]))).collect();
        let gif = dir.join("spin.gif");
        let fdir = write_animation(&frames, 10, &gif).unwrap();
        let bytes = std::fs::read(&gif).unwrap();
        assert!(bytes.starts_with(b"GIF89a"));
        assert!(fdir.join("frame-003.png").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
