//! The sounds of Play. Nothing is recorded: motors, tyres, bricks and bells are worked out here, wave by wave, from what
//! `motion/heard.rs` says about the car. `Mixer` makes the samples and knows no loudspeaker, so that a drive can be
//! listened to as a file too; `Speaker` plays them.

use crate::motion::heard::{Heard, Knock, Rolls};
use std::f32::consts::TAU;

/// Samples a second, for the left and the right ear each.
pub const RATE: u32 = 48_000;
const R: f32 = RATE as f32;
/// When nothing was heard of the car for this long (seconds) it has stopped, or nobody drives it any more.
const GONE: f32 = 0.25;
/// This many motors and clicks can be told apart; more only cost time.
const MOTORS: usize = 6;
const ENGINES: usize = 4;
const CLICKS: usize = 72;

/// How loud it is at first (of 1).
const FIRST: f32 = 0.7;

fn loudness(v: f32) -> f32 {
    v.clamp(0.0, 1.0).powi(2) * 3.0
}

/// What the clock of a track has to ring for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ring {
    /// The clock starts.
    Start,
    /// A lap is done, or is the best one so far.
    Lap,
    Best,
    /// The line was crossed, but checkpoints were left out: the clock starts again.
    Missed,
}

/// Chance, always the same one.
struct Dice(u32);

impl Dice {
    /// From -1 to 1.
    fn wild(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    fn within(&mut self, from: f32, to: f32) -> f32 {
        from + (to - from) * (self.wild() * 0.5 + 0.5)
    }
}

/// Follows a value, a little behind it: a jump would click.
#[derive(Clone, Copy, Default)]
struct Soft {
    now: f32,
    to: f32,
}

impl Soft {
    /// `slow`: how long it takes (seconds).
    fn next(&mut self, slow: f32) -> f32 {
        self.now += (self.to - self.now) / (slow * R);
        self.now
    }
}

/// Lets only the tones around one through.
#[derive(Clone, Copy, Default)]
struct Band {
    low: f32,
    mid: f32,
}

impl Band {
    /// `at`: which tone; `wide`: how many beside it (0.1: hardly any, 1.4: a lot).
    fn next(&mut self, x: f32, at: f32, wide: f32) -> f32 {
        let f = 2.0 * (std::f32::consts::PI * at.min(R / 7.0) / R).sin();
        self.low += f * self.mid;
        let high = x - self.low - wide * self.mid;
        self.mid += f * high;
        self.mid
    }
}

fn turn(phase: &mut f32, tone: f32) -> f32 {
    *phase = (*phase + tone / R).fract();
    *phase
}

fn wave(phase: f32) -> f32 {
    (phase * TAU).sin()
}

#[derive(Clone, Copy, Default)]
struct Whine {
    tone: Soft,
    loud: Soft,
    phase: f32,
    gears: f32,
    /// It never runs quite evenly.
    strays: f32,
}

/// A small petrol engine: a pop for each time it fires, which run together into a buzz.
#[derive(Clone, Copy, Default)]
struct Popper {
    /// Pops a second.
    tone: Soft,
    loud: Soft,
    /// How hard it works, and how much of it is the starter.
    works: Soft,
    starts: Soft,
    phase: f32,
    whine: f32,
    /// No pop is like the last one, and the two cylinders differ.
    odd: bool,
    hard: f32,
    strays: f32,
    air: Soft,
    rests: Soft,
    bands: [Band; 2],
}

/// What the wheels do, all together.
#[derive(Clone, Copy, Default)]
struct Rumble {
    speed: Soft,
    /// How much of the weight rolls over studs and holes, on smooth tiles, through loose stuff.
    pits: Soft,
    hiss: Soft,
    grains: Soft,
    /// Rubber that slides, and how fast; plastic that drags.
    squeal: Soft,
    slides: Soft,
    drags: Soft,
    pit: f32,
    cry: f32,
    strays: f32,
    grain: f32,
    bands: [Band; 4],
}

/// A brick is hit: two tones that die away at once.
struct Click {
    wait: f32,
    tones: [f32; 2],
    phase: [f32; 2],
    /// How loud it is, and what is left of that after each sample.
    loud: f32,
    left: f32,
    /// How much of it is noise.
    rough: f32,
    ears: [f32; 2],
}

/// A note of a bell.
struct Note {
    wait: f32,
    tone: f32,
    age: f32,
    long: f32,
    loud: f32,
}

pub struct Mixer {
    dice: Dice,
    whines: [Whine; MOTORS],
    poppers: [Popper; ENGINES],
    rumble: Rumble,
    clicks: Vec<Click>,
    notes: Vec<Note>,
    /// How long ago (seconds) the car was heard, and how loud it is because of that.
    since: f32,
    near: Soft,
    volume: Soft,
    /// How long nothing has sounded.
    quiet: f32,
}

impl Default for Mixer {
    fn default() -> Mixer {
        Mixer {
            dice: Dice(0x2545_F491),
            whines: Default::default(),
            poppers: Default::default(),
            rumble: Rumble::default(),
            clicks: vec![],
            notes: vec![],
            since: 1e3,
            near: Soft::default(),
            volume: Soft { now: loudness(FIRST), to: loudness(FIRST) },
            quiet: 1e3,
        }
    }
}

impl Mixer {
    /// How loud all of it is (0 to 1), as it is felt.
    pub fn volume(&mut self, v: f32) {
        self.volume.to = loudness(v);
    }

    /// How long nothing has sounded (seconds).
    pub fn quiet(&self) -> f32 {
        if self.since < GONE || !self.clicks.is_empty() || !self.notes.is_empty() { 0.0 } else { self.quiet }
    }

    /// What the car does now, and what happened to it since the last time.
    pub fn hear(&mut self, h: &Heard) {
        self.since = 0.0;
        for (k, w) in self.whines.iter_mut().enumerate() {
            let Some(m) = h.motors.get(k) else {
                w.loud.to = 0.0;
                continue;
            };
            let pace = m.pace.min(8.0) as f32;
            // (no two motors are quite the same)
            let own = 1.0 + 0.012 * ((k * 5 % 7) as f32 - 3.0);
            w.tone.to = own * if m.servo { 230.0 + 430.0 * pace.powf(0.6) } else { 120.0 + 290.0 * pace.powf(0.6) };
            // (a servo that only holds still stands still)
            let turns = (pace - 0.01).max(0.0);
            w.loud.to = 0.13 * turns / (turns + 0.25) * (0.4 + 0.6 * m.load as f32) * if m.servo { 0.8 } else { 1.0 };
        }
        for (k, e) in self.poppers.iter_mut().enumerate() {
            let Some(f) = h.engines.get(k) else {
                e.loud.to = 0.0;
                continue;
            };
            // (a cylinder of four strokes fires in every other turn)
            let rpm = f.rpm as f32;
            e.tone.to = rpm / 60.0 * f.beats as f32;
            e.works.to = if f.fire { 0.35 + 0.65 * f.throttle as f32 } else { 0.0 };
            e.starts.to = if f.cranks { 1.0 } else { 0.0 };
            let level = if f.fire { 0.16 + 0.2 * f.throttle as f32 + 0.06 * (rpm / 12000.0).min(1.5) } else { 0.07 };
            e.loud.to = level * (rpm / 500.0).min(1.0);
        }
        let r = &mut self.rumble;
        let sum = |f: &dyn Fn(&Rolls) -> f64| h.wheels.iter().map(|w| w.share * f(w)).sum::<f64>() as f32;
        let all = sum(&|_| 1.0).max(1e-3);
        r.speed.to = sum(&|w| w.speed) / all;
        let level = |of: [f64; 6]| sum(&|w| of[(w.on as usize).min(5)] * if w.tyre { 1.0 } else { 1.6 } * w.speed / (w.speed + 0.5));
        // (nothing, grass, a road, loose ground, what is wet, ice: see `things::GRIPS`)
        r.pits.to = level([1.0, 0.8, 0.12, 0.25, 0.2, 0.0]);
        r.hiss.to = level([0.3, 0.5, 0.55, 0.4, 0.9, 0.35]);
        r.grains.to = level([0.0, 0.25, 0.0, 1.3, 0.35, 0.0]);
        let slips = |w: &Rolls| ((w.slides - 0.12) / 0.5).clamp(0.0, 1.0);
        let hard = |w: &Rolls| w.tyre && matches!(w.on, 0 | 2);
        r.squeal.to = sum(&|w| if hard(w) { slips(w) } else { 0.0 });
        r.slides.to = sum(&|w| w.slides) / all;
        let scrubs = sum(&|w| if hard(w) { 0.0 } else { slips(w) });
        r.hiss.to += scrubs;
        r.grains.to += scrubs * 0.6;
        r.drags.to = (h.drags as f32 / 0.4).min(1.0).sqrt();
        h.knocks.iter().for_each(|k| self.knock(k));
        for _ in 0..h.snaps.min(10) {
            let (tone, loud) = (self.dice.within(2600.0, 5200.0), self.dice.within(0.2, 0.42));
            let wait = self.dice.within(0.0, 0.09);
            self.click(wait, tone, loud, 0.012, 0.6);
        }
    }

    fn click(&mut self, wait: f32, tone: f32, loud: f32, long: f32, rough: f32) {
        if self.clicks.len() < CLICKS && loud > 0.002 {
            let (second, side) = (self.dice.within(1.55, 1.9), self.dice.within(-0.35, 0.35));
            self.clicks.push(Click { wait, tones: [tone, tone * second], phase: [0.0; 2], loud, left: (-1.0 / (long * R)).exp(), rough, ears: [1.0 - side.max(0.0), 1.0 + side.min(0.0)] });
        }
    }

    /// Something hits something: a car full of bricks rattles for a moment, one brick clicks once.
    fn knock(&mut self, k: &Knock) {
        let hard = (k.joules / 0.1) as f32;
        let loud = (0.5 * hard.powf(0.35)).min(0.95);
        if k.soft {
            // A tyre only thuds, but in a hard hit all that is on the car rattles.
            let tone = self.dice.within(85.0, 130.0);
            self.click(0.0, tone, loud * 0.45, 0.03, 0.12);
            if hard > 0.02 {
                self.knock(&Knock { joules: k.joules * 0.8, grams: 6.0, soft: false });
            }
            return;
        }
        // What is small sounds high.
        let tone = (5200.0 * (k.grams as f32).max(0.5).powf(-0.22)).clamp(900.0, 5600.0);
        let n = (1.0 + 11.0 * hard.sqrt()).min(20.0) as usize;
        for i in 0..n {
            let late = if i == 0 { 0.0 } else { -self.dice.within(0.02, 1.0).ln() * (0.012 + 0.03 * hard.min(3.0).sqrt()) };
            let (own, part) = (self.dice.within(0.75, 1.5), if i == 0 { 1.0 } else { self.dice.within(0.25, 0.8) * (-late * 9.0).exp() });
            let long = self.dice.within(0.003, 0.009);
            self.click(late, tone * own, loud * part / (n as f32).powf(0.25), long, 0.5);
        }
        if hard > 0.15 {
            let tone = self.dice.within(170.0, 260.0);
            self.click(0.0, tone, loud * 0.8, 0.022, 0.1);
        }
    }

    pub fn ring(&mut self, r: Ring) {
        let (notes, step, long): (&[f32], f32, f32) = match r {
            Ring::Start => (&[659.26, 987.77], 0.1, 0.16),
            Ring::Lap => (&[783.99, 1046.5, 1318.51], 0.11, 0.4),
            Ring::Best => (&[783.99, 1046.5, 1318.51, 1567.98, 2093.0], 0.09, 0.55),
            Ring::Missed => (&[392.0, 293.66], 0.16, 0.2),
        };
        self.notes.clear();
        for (k, tone) in notes.iter().enumerate() {
            let last = k + 1 == notes.len();
            self.notes.push(Note { wait: k as f32 * step, tone: *tone, age: 0.0, long: if last { long * 1.5 } else { long }, loud: if last { 0.26 } else { 0.21 } });
        }
    }

    /// The car isn't driven any more: what it does is heard no longer.
    pub fn hush(&mut self) {
        self.since = 1e3;
    }

    /// The next samples, left and right in turn.
    pub fn fill(&mut self, out: &mut [f32]) {
        for ears in out.chunks_exact_mut(2) {
            self.since += 1.0 / R;
            self.near.to = if self.since < GONE { 1.0 } else { 0.0 };
            let near = self.near.next(0.03);
            let car = if near > 1e-4 { (self.motors() + self.engines() + self.rolls()) * near } else { 0.0 };
            let mid = car + self.bells();
            let mut lr = [mid; 2];
            self.clatter(&mut lr);
            let volume = self.volume.next(0.03);
            self.quiet = if lr[0].abs().max(lr[1].abs()) > 1e-4 { 0.0 } else { self.quiet + 1.0 / R };
            // (much at once gets no louder than it can be)
            ears.iter_mut().zip(lr).for_each(|(e, x)| *e = (x * volume).tanh());
        }
    }

    fn motors(&mut self) -> f32 {
        let mut all = 0.0;
        for w in &mut self.whines {
            let (tone, loud) = (w.tone.next(0.05), w.loud.next(0.03));
            if loud < 1e-5 {
                continue;
            }
            w.strays += (self.dice.wild() - w.strays) * 0.0006;
            let tone = tone * (1.0 + 0.6 * w.strays);
            let p = turn(&mut w.phase, tone);
            // (its gears growl below its own tone)
            let g = turn(&mut w.gears, tone / 6.4);
            let growl = 1.0 + 0.4 * wave(g) * wave(g * 3.0);
            let hum = 0.45 * wave(p) + 0.32 * wave(p * 2.0 + 0.1) + 0.24 * wave(p * 3.0) + 0.12 * wave(p * 5.0 + 0.3) + 0.08 * wave(p * 8.0);
            all += loud * growl * (hum + 0.07 * self.dice.wild());
        }
        all
    }

    fn engines(&mut self) -> f32 {
        let mut all = 0.0;
        for e in &mut self.poppers {
            let (tone, loud, works, starts) = (e.tone.next(0.05), e.loud.next(0.04), e.works.next(0.05), e.starts.next(0.02));
            if loud < 1e-5 {
                continue;
            }
            e.strays += (self.dice.wild() - e.strays) * 0.0006;
            let was = e.phase;
            let p = turn(&mut e.phase, tone * (1.0 + 0.5 * e.strays));
            if p < was {
                (e.odd, e.hard) = (!e.odd, self.dice.within(0.86, 1.0) * if e.odd { 1.0 } else { 0.84 });
            }
            // A pop: up at once, and gone before the next one; the exhaust rings with it.
            let pop = (-p * 5.5).exp() * (p * 14.0).min(1.0) * e.hard;
            let hiss = e.air.now + (self.dice.wild() - e.air.now) * 0.35;
            e.air.now = hiss;
            let blast = (pop - 0.17) * 1.5 + pop * hiss * 1.1;
            let pipe = e.bands[0].next(blast, 430.0, 0.7) * 0.8 + e.bands[1].next(blast, 1250.0, 0.6) * 0.45 * works;
            let whirs = turn(&mut e.whine, 90.0 + tone * 26.0);
            let starter = (wave(whirs) + 0.4 * wave(whirs * 2.0)) * 0.55 * starts;
            // (valves, belt and gears go on ticking when it only runs out)
            let sum = (blast + pipe) * (0.25 + works) + starter + 0.12 * pop * self.dice.wild();
            // (only what swings can be heard)
            e.rests.to = sum;
            all += 0.5 * loud * (sum - e.rests.next(0.03));
        }
        all
    }

    fn rolls(&mut self) -> f32 {
        let r = &mut self.rumble;
        let speed = r.speed.next(0.03);
        let [pits, hiss, grains, squeal, slides, drags] = [&mut r.pits, &mut r.hiss, &mut r.grains, &mut r.squeal, &mut r.slides, &mut r.drags].map(|s| s.next(0.025));
        if pits + hiss + grains + squeal + drags < 1e-4 {
            return 0.0;
        }
        let noise = self.dice.wild();
        // A stud, or a hole, every 8 mm.
        let p = turn(&mut r.pit, speed / 0.008);
        let bump = (0.5 + 0.5 * wave(p)).powi(4);
        let soft = r.bands[0].next(noise, 350.0 + 900.0 * speed.min(4.0), 1.1);
        let mut out = 0.34 * pits * ((bump - 0.27) * 0.55 + bump * soft * 1.1);
        out += 0.11 * hiss * r.bands[1].next(noise, 900.0 + 1700.0 * (speed + slides).min(3.0), 1.3);
        // Sand and stones: many small knocks, more of them the faster it goes.
        if self.dice.within(0.0, 1.0) < (250.0 * speed + 400.0 * slides).min(2500.0) / R {
            r.grain = self.dice.within(0.2, 1.0);
        }
        r.grain *= 0.9935;
        out += 0.5 * grains * r.bands[2].next(noise * r.grain, 1900.0, 0.9);
        // Rubber on plastic squeals, never quite on one tone.
        r.strays += (self.dice.wild() * 0.35 - r.strays) * 0.0009;
        let tone = (1130.0 + 640.0 * slides / (slides + 0.6)) * (1.0 + 4.0 * r.strays);
        let c = turn(&mut r.cry, tone);
        out += 0.13 * squeal * (wave(c) + 0.55 * wave(c * 2.0 + 0.2) + 0.3 * wave(c * 3.0) + 0.15 * wave(c * 4.0)) * (0.75 + 0.25 * soft);
        out + 0.3 * drags * r.bands[3].next(noise, 2600.0, 0.7) * (0.6 + 0.4 * bump)
    }

    fn clatter(&mut self, lr: &mut [f32; 2]) {
        for c in &mut self.clicks {
            c.wait -= 1.0 / R;
            if c.wait > 0.0 {
                continue;
            }
            let [a, b] = [0, 1].map(|k| wave(turn(&mut c.phase[k], c.tones[k])));
            let x = c.loud * ((a * 0.65 + b * 0.35) * (1.0 - c.rough) + c.rough * self.dice.wild());
            // (the noise of the hit itself is over first)
            c.rough *= 0.996;
            c.loud *= c.left;
            lr.iter_mut().zip(c.ears).for_each(|(e, k)| *e += x * k);
        }
        self.clicks.retain(|c| c.loud > 4e-4);
    }

    fn bells(&mut self) -> f32 {
        let mut all = 0.0;
        for n in &mut self.notes {
            n.wait -= 1.0 / R;
            if n.wait > 0.0 {
                continue;
            }
            n.age += 1.0 / R;
            let dies = (-n.age / n.long).exp() * (n.age / 0.004).min(1.0);
            let at = n.age * n.tone;
            all += n.loud * dies * (wave(at.fract()) + 0.3 * dies * wave((at * 2.0).fract()) + 0.16 * dies * wave((at * 3.01).fract()));
        }
        self.notes.retain(|n| n.age < n.long * 7.0);
        all
    }
}

/// These samples as a WAV file.
pub fn wav(samples: &[f32]) -> Vec<u8> {
    let size = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + size as usize);
    out.extend(b"RIFF");
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1u16, 2].iter().flat_map(|x| x.to_le_bytes()));
    out.extend([RATE, RATE * 4].iter().flat_map(|x| x.to_le_bytes()));
    out.extend([4u16, 16].iter().flat_map(|x| x.to_le_bytes()));
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    out.extend(samples.iter().flat_map(|x| short(*x).to_le_bytes()));
    out
}

fn short(x: f32) -> i16 {
    (x.clamp(-1.0, 1.0) * 32767.0) as i16
}

/// The person's choice, and what plays it.
pub struct Sound {
    pub on: bool,
    /// 0 to 100.
    pub volume: f32,
    /// Pictures and automatic checks of the window make no noise.
    mute: bool,
    speaker: Option<Speaker>,
}

impl Sound {
    pub fn new(settings: &serde_json::Value, mute: bool) -> Sound {
        let mute = mute || cfg!(test) || std::env::var_os("BRICKCRAFT_SILENT").is_some();
        let volume = settings.get("play_volume").and_then(|v| v.as_f64()).unwrap_or(FIRST as f64 * 100.0).clamp(0.0, 100.0) as f32;
        Sound { on: settings.get("play_sound").and_then(|v| v.as_bool()).unwrap_or(true), volume, mute, speaker: None }
    }

    pub fn save(&self) {
        let mut s = crate::load_settings();
        s["play_sound"] = serde_json::json!(self.on);
        s["play_volume"] = serde_json::json!(self.volume.round());
        crate::save_settings(&s);
    }

    /// Plays what was heard of the car.
    pub fn play(&mut self, h: &Heard, ring: Option<Ring>) {
        if self.mute || !self.on {
            self.speaker = None;
            return;
        }
        let volume = self.volume / 100.0;
        self.speaker.get_or_insert_with(Speaker::new).tell(|m| {
            m.volume(volume);
            m.hear(h);
            ring.into_iter().for_each(|r| m.ring(r));
        });
    }

    /// The time stands still.
    pub fn hush(&mut self) {
        if let Some(s) = &self.speaker {
            s.tell(|m| m.hush());
        }
    }

    /// Play is left.
    pub fn stop(&mut self) {
        self.speaker = None;
    }
}

/// Plays on the loudspeaker that Windows uses, from a thread of its own. Without one it is silent and tries again.
struct Speaker {
    shared: std::sync::Arc<Shared>,
    thread: Option<std::thread::Thread>,
}

struct Shared {
    mixer: std::sync::Mutex<Mixer>,
    on: std::sync::atomic::AtomicBool,
}

impl Speaker {
    fn new() -> Speaker {
        let shared = std::sync::Arc::new(Shared { mixer: Default::default(), on: true.into() });
        #[cfg(windows)]
        let thread = {
            let s = shared.clone();
            std::thread::Builder::new().name("sound".into()).spawn(move || out::run(&s)).ok().map(|t| t.thread().clone())
        };
        #[cfg(not(windows))]
        let thread = None;
        Speaker { shared, thread }
    }

    fn tell(&self, f: impl FnOnce(&mut Mixer)) {
        if let Ok(mut m) = self.shared.mixer.lock() {
            f(&mut m);
        }
        // (it sleeps while nothing sounds)
        self.thread.iter().for_each(|t| t.unpark());
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.shared.on.store(false, std::sync::atomic::Ordering::Relaxed);
        self.thread.iter().for_each(|t| t.unpark());
    }
}

#[cfg(windows)]
mod out {
    use super::{RATE, Shared, short};
    use std::sync::atomic::Ordering;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Media::Audio::*;
    use windows_sys::Win32::System::Threading::{CreateEventW, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST, WaitForSingleObject};

    /// So many samples (for each ear) go out at once, and so many of those wait in a row: 60 ms.
    const PIECE: usize = 480;
    const ROW: usize = 6;
    /// The loudspeaker is let go after so many seconds of silence: while it is in use, the computer doesn't go to sleep.
    const IDLE: f32 = 4.0;

    pub fn run(s: &Shared) {
        // SAFETY: only this thread's own priority.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
        while s.on.load(Ordering::Relaxed) {
            if s.mixer.lock().is_ok_and(|m| m.quiet() < IDLE) {
                if !play(s) {
                    // (no loudspeaker, or it was unplugged)
                    std::thread::sleep(Duration::from_secs(1));
                }
            } else {
                std::thread::park_timeout(Duration::from_secs(2));
            }
        }
    }

    /// Until it is silent or no longer wanted. False: there is no loudspeaker (any more).
    fn play(s: &Shared) -> bool {
        let form = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: 2, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * 4, nBlockAlign: 4, wBitsPerSample: 16, cbSize: 0 };
        let mut data = vec![[0i16; PIECE * 2]; ROW];
        let mut heads: Vec<WAVEHDR> = (data.iter_mut())
            .map(|d| WAVEHDR { lpData: d.as_mut_ptr().cast(), dwBufferLength: (PIECE * 4) as u32, dwBytesRecorded: 0, dwUser: 0, dwFlags: 0, dwLoops: 0, lpNext: std::ptr::null_mut(), reserved: 0 })
            .collect();
        const HEAD: u32 = size_of::<WAVEHDR>() as u32;
        let (data, heads) = (data.as_mut_ptr(), heads.as_mut_ptr());
        let mut mix = [0.0f32; PIECE * 2];
        // SAFETY: `data` and `heads` live until the end of this function (their vectors are kept above), and Windows has
        // given all of them back by then: `waveOutReset` ends what still waits. A piece is written only while it isn't out.
        unsafe {
            let ready = CreateEventW(std::ptr::null(), 0, 0, std::ptr::null());
            let mut device: HWAVEOUT = std::ptr::null_mut();
            if waveOutOpen(&mut device, WAVE_MAPPER, &form, ready as usize, 0, CALLBACK_EVENT) != 0 {
                CloseHandle(ready);
                return false;
            }
            let mut good = (0..ROW).all(|k| waveOutPrepareHeader(device, heads.add(k), HEAD) == 0);
            let mut waits = 0;
            while good && s.on.load(Ordering::Relaxed) {
                for k in 0..ROW {
                    if (&raw const (*heads.add(k)).dwFlags).read_volatile() & WHDR_INQUEUE != 0 {
                        continue;
                    }
                    if let Ok(mut m) = s.mixer.lock() {
                        m.fill(&mut mix);
                    }
                    (*data.add(k)).iter_mut().zip(&mix).for_each(|(d, x)| *d = short(*x));
                    good &= waveOutWrite(device, heads.add(k), HEAD) == 0;
                    waits = 0;
                }
                if s.mixer.lock().is_ok_and(|m| m.quiet() > IDLE) {
                    break;
                }
                WaitForSingleObject(ready, 100);
                // (nothing comes back any more: it was unplugged)
                waits += 1;
                good &= waits < 20;
            }
            waveOutReset(device);
            for k in 0..ROW {
                waveOutUnprepareHeader(device, heads.add(k), HEAD);
            }
            waveOutClose(device);
            CloseHandle(ready);
            good
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::drive::tests::model;
    use crate::motion::heard::{Fires, Runs};
    use crate::play::floor::{Do, Kind};
    use crate::play::{Wish, tests::playing};

    /// How strong a tone is in this (the left ear).
    fn tone(x: &[f32], hz: f32) -> f32 {
        let (mut a, mut b) = (0.0, 0.0);
        for (k, s) in x.iter().step_by(2).enumerate() {
            let p = k as f32 / R * hz * TAU;
            (a, b) = (a + s * p.cos(), b + s * p.sin());
        }
        a.hypot(b) * 4.0 / x.len() as f32
    }

    fn loud(x: &[f32]) -> f32 {
        (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt()
    }

    /// Which of the tones from 100 Hz up is the strongest.
    fn pitch(x: &[f32]) -> f32 {
        (50..500).map(|k| k as f32 * 4.0).max_by(|a, b| tone(x, *a).total_cmp(&tone(x, *b))).unwrap()
    }

    /// Hears the same for a while.
    fn after(m: &mut Mixer, h: &Heard, seconds: f32) -> Vec<f32> {
        let mut out = vec![0.0; (seconds * 60.0) as usize * 1600];
        for piece in out.chunks_mut(1600) {
            m.hear(h);
            m.fill(piece);
        }
        out
    }

    fn runs(pace: f64) -> Heard {
        Heard { motors: vec![Runs { pace, load: 0.3, servo: false }], ..Heard::default() }
    }

    fn fires(rpm: f64, throttle: f64, cranks: bool) -> Heard {
        Heard { engines: vec![Fires { rpm, beats: 1.0, throttle, cranks, fire: !cranks && rpm > 0.0 }], ..Heard::default() }
    }

    #[test]
    fn a_petrol_engine_pops_once_a_turn_and_louder_when_it_works() {
        let of = |h: Heard| {
            let mut m = Mixer::default();
            after(&mut m, &h, 0.5);
            after(&mut m, &h, 1.0)
        };
        let [idle, pulls, starts] = [fires(4200.0, 0.0, false), fires(12000.0, 1.0, false), fires(900.0, 0.0, true)].map(of);
        // (70 and 200 times a second, not in between)
        assert!(tone(&idle, 70.0) > 4.0 * tone(&idle, 53.0) && tone(&pulls, 200.0) > 4.0 * tone(&pulls, 157.0), "{} {}", tone(&idle, 70.0), tone(&pulls, 200.0));
        assert!(loud(&pulls) > 1.3 * loud(&idle) && loud(&idle) > 0.02 && loud(&starts) > 0.005, "{} {} {}", loud(&idle), loud(&pulls), loud(&starts));
        assert!(pulls.iter().all(|x| x.abs() < 1.0) && loud(&of(fires(0.0, 0.0, false))) < 1e-6);
    }

    fn rolls(speed: f64, slides: f64, on: u8) -> Heard {
        Heard { wheels: vec![Rolls { speed, slides, share: 1.0, on, tyre: true }], ..Heard::default() }
    }

    #[test]
    fn a_motor_sounds_higher_the_faster_it_turns_and_stops_with_it() {
        let of = |pace: f64| {
            let mut m = Mixer::default();
            after(&mut m, &runs(pace), 0.5);
            after(&mut m, &runs(pace), 0.5)
        };
        let [slow, real, fast] = [0.4, 1.0, 4.0].map(of);
        let [a, b, c] = [&slow, &real, &fast].map(|x| pitch(x));
        assert!(a < b && b < c && a > 200.0 && c < 900.0, "{a} {b} {c}");
        assert!(loud(&slow) < loud(&real) && loud(&real) > 0.02, "{} {}", loud(&slow), loud(&real));
        assert!(loud(&of(0.0)) < 1e-6);
        // It is told nothing more: the car stands, or Play was left.
        let mut m = Mixer::default();
        after(&mut m, &runs(1.0), 0.5);
        let mut x = vec![0.0; RATE as usize * 2];
        m.fill(&mut x);
        assert!(loud(&x[..4000]) > 0.01 && loud(&x[RATE as usize..]) < 1e-3 && m.quiet() > 0.3, "{}", m.quiet());
        after(&mut m, &runs(1.0), 0.2);
        m.hush();
        m.fill(&mut x);
        assert!(loud(&x[RATE as usize / 2..]) < 1e-3);
    }

    #[test]
    fn tyres_hum_over_studs_hiss_on_a_road_and_squeal_when_they_slide() {
        let of = |h: Heard| {
            let mut m = Mixer::default();
            after(&mut m, &h, 0.4);
            after(&mut m, &h, 0.6)
        };
        // (a stud every 8 mm)
        let [studs, road, sand] = [0, 2, 3].map(|on| of(rolls(1.6, 0.0, on)));
        assert!(tone(&studs, 200.0) > 4.0 * tone(&road, 200.0) && loud(&road) > 0.005 && loud(&sand) > 0.01, "{} {} {}", tone(&studs, 200.0), loud(&road), loud(&sand));
        assert!(loud(&of(rolls(0.3, 0.0, 0))) < loud(&studs));
        let squeals = |x: &[f32]| (100..190).map(|k| tone(x, k as f32 * 10.0)).fold(0.0, f32::max);
        let [slides, ice] = [2, 5].map(|on| of(rolls(1.6, 0.8, on)));
        assert!(squeals(&slides) > 6.0 * squeals(&road) && squeals(&slides) > 6.0 * squeals(&ice), "{} {} {}", squeals(&slides), squeals(&road), squeals(&ice));
        assert!(loud(&of(rolls(0.0, 0.0, 0))) < 1e-6);
    }

    #[test]
    fn the_harder_the_hit_the_louder_and_no_noise_is_too_much() {
        let of = |k: Vec<Knock>, snaps: usize| {
            let mut m = Mixer::default();
            m.hear(&Heard { knocks: k, snaps, ..Heard::default() });
            let mut x = vec![0.0; RATE as usize];
            m.fill(&mut x);
            assert!(x.iter().all(|s| s.abs() <= 1.0));
            assert!(m.clicks.is_empty(), "it dies away");
            x
        };
        let brick = |joules: f64| Knock { joules, grams: 2.3, soft: false };
        let [soft, hard, crash] = [1e-4, 3e-3, 0.3].map(|j| loud(&of(vec![brick(j)], 0)));
        assert!(soft > 1e-4 && soft * 2.0 < hard && hard * 2.0 < crash, "{soft} {hard} {crash}");
        assert!(loud(&of(vec![], 6)) > 0.02);
        // Everything at once.
        let x = of(vec![brick(5.0); 48], 14);
        assert!(loud(&x) > crash && x.iter().all(|s| s.is_finite()));
        let mut m = Mixer::default();
        let mut all = rolls(3.0, 2.0, 0);
        (all.motors, all.drags) = (vec![Runs { pace: 5.0, load: 1.0, servo: true }; 9], 4.0);
        assert!(after(&mut m, &all, 1.0).iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        m.volume(0.0);
        after(&mut m, &all, 0.5);
        assert!(loud(&after(&mut m, &all, 0.2)) < 1e-4);
    }

    #[test]
    fn the_clock_rings_its_own_way_for_each() {
        let all = [Ring::Start, Ring::Lap, Ring::Best, Ring::Missed].map(|r| {
            let mut m = Mixer::default();
            m.ring(r);
            assert_eq!(m.quiet(), 0.0);
            let mut x = vec![0.0; RATE as usize * 2];
            m.fill(&mut x);
            assert!(loud(&x) > 0.01);
            x
        });
        // The start rises, a lap left out falls, and the best lap ends highest.
        let at = |k: usize, hz: f32| tone(&all[k], hz);
        assert!(at(0, 987.77) > 5.0 * at(1, 987.77) && at(1, 1318.51) > 5.0 * at(0, 1318.51));
        assert!(at(2, 2093.0) > 1.5 * at(1, 2093.0) && at(3, 293.66) > 5.0 * at(0, 293.66));
    }

    /// Drives this car on at the wall or not; what was heard of all that.
    fn drive(power: f64, wall: bool) -> (Vec<Heard>, f64) {
        let mut ed = playing(model(40));
        if wall {
            ed.floor(Do::Add(Kind::Wall)).unwrap();
            let p = ed.play();
            let o = p.ground.picked.unwrap();
            p.move_to(o, p.spot(700.0, 0.0, 0.0).0);
        }
        ed.play().power = power;
        let mut all = Vec::new();
        for _ in 0..200 {
            ed.drive_on(1.0 / 60.0, &Wish { ahead: 1.0, ..Wish::default() });
            all.extend(ed.play().heard.take());
        }
        let speed = ed.play().car.as_ref().unwrap().speed();
        (all, speed)
    }

    #[test]
    fn what_is_heard_is_what_the_car_does() {
        let (h, speed) = drive(1.0, false);
        let last = h.last().unwrap();
        assert!(last.motors.len() == 1 && last.motors[0].pace > 0.3 && last.motors[0].load < 0.7, "{last:?}");
        assert!(last.wheels.len() == 4 && last.wheels.iter().all(|w| (w.speed - speed).abs() < 0.1 * speed && w.on == 0 && w.tyre), "{speed} {last:?}");
        assert!((last.wheels.iter().map(|w| w.share).sum::<f64>() - 1.0).abs() < 0.15);
        assert!(h.iter().skip(30).all(|h| h.knocks.is_empty()), "nothing knocks on a level floor");
        // The hit is far harder with stronger motors, and heard at once.
        let worst = |h: &[Heard]| h.iter().flat_map(|h| &h.knocks).map(|k| k.joules).fold(0.0, f64::max);
        let [weak, strong] = [1.0, 4.0].map(|p| worst(&drive(p, true).0));
        assert!(weak > 1e-4 && strong > 4.0 * weak, "{weak} {strong}");
        // The controller shakes at the wall, and when the car comes down from high up, but not while it only drives.
        let felt = |h: &[Heard]| h.iter().map(|h| crate::play::rumble::felt(h.blow)).fold(0.0, f32::max);
        assert_eq!(felt(&h), 0.0);
        let hit = drive(4.0, true).0;
        assert!(felt(&hit) > 0.4, "{} {:?}", felt(&hit), hit.iter().map(|h| h.blow).fold(0.0, f64::max));
        let mut ed = playing(model(40));
        let c = ed.play().car.as_mut().unwrap();
        let up: Vec<_> = c.stand().into_iter().map(|p| (p.0 - glam::DVec3::Y * 500.0, p.1)).collect();
        c.stand_as(&up);
        let mut down = Vec::new();
        for _ in 0..90 {
            ed.drive_on(1.0 / 60.0, &Wish { ahead: 0.1, ..Wish::default() });
            down.extend(ed.play().heard.take());
        }
        let most = down.iter().map(|h| crate::play::rumble::felt(h.blow)).fold(0.0, f32::max);
        assert!(most > 0.7, "{most}");
    }

    /// The real loudspeaker takes the samples as fast as they are due, is let go when all is quiet and used again after.
    /// (Nothing is heard: the volume is 0.)
    #[test]
    #[ignore = "needs a loudspeaker"]
    fn a_loudspeaker_plays_it() {
        let s = Speaker::new();
        let gone = |s: &Speaker| s.shared.mixer.lock().unwrap().since;
        s.shared.mixer.lock().unwrap().volume = Soft::default();
        for _ in 0..2 {
            s.tell(|m| {
                m.volume(0.0);
                m.hear(&runs(1.0));
            });
            std::thread::sleep(std::time::Duration::from_secs(2));
            let t = gone(&s);
            assert!((1.8..2.3).contains(&t), "{t}");
            // (after some seconds of silence it stops)
            std::thread::sleep(std::time::Duration::from_secs(4));
            let t = gone(&s);
            std::thread::sleep(std::time::Duration::from_millis(500));
            assert_eq!(gone(&s), t);
        }
        let shared = std::sync::Arc::downgrade(&s.shared);
        drop(s);
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(shared.upgrade().is_none(), "its thread is over");
    }

    #[test]
    fn a_sound_file_says_what_is_in_it() {
        let w = wav(&[0.0, 1.0, -1.0, 0.5]);
        assert_eq!((w.len(), &w[..4], &w[8..16]), (52, &b"RIFF"[..], &b"WAVEfmt "[..]));
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), RATE);
        assert_eq!(i16::from_le_bytes(w[46..48].try_into().unwrap()), 32767);
    }
}
