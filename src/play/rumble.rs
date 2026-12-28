//! Shakes the controller or the steering wheel in the hands: when the car crashes, or comes down hard.
//!
//! Each kind wants to be told in a way of its own. A thread of its own does that, so that a slow one holds nothing up.

use super::keys::Kind;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How a controller is made to shake.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum How {
    DualSense,
    DualShock,
    /// Logitech's steering wheels that are pushed by a motor.
    Wheel,
}

/// Which one, and how.
#[derive(Clone, PartialEq, Debug)]
pub enum Shakes {
    Xbox(u32),
    /// Where Windows has it, by Bluetooth or not, and how long the messages to it are.
    Hid { path: Arc<Vec<u16>>, how: How, air: bool, long: usize },
}

/// How a controller of this maker shakes, if that is known.
pub fn how(vendor: u16, product: u16, kind: Kind) -> Option<How> {
    match (vendor, product) {
        (0x054c, 0x0ce6 | 0x0df2) => Some(How::DualSense),
        (0x054c, 0x05c4 | 0x09cc | 0x0ba0) => Some(How::DualShock),
        // (Driving Force and its followers up to the G29; the later ones speak another language)
        (0x046d, 0xc294 | 0xc298 | 0xc299 | 0xc29a | 0xc29b | 0xc24f | 0xc260) if kind == Kind::Wheel => Some(How::Wheel),
        _ => None,
    }
}

/// How hard a blow is felt (0 to 1) that changes how fast the car goes by so much (metres a second).
pub fn felt(blow: f64) -> f32 {
    ((blow - 0.2).clamp(0.0, 1.0) as f32).sqrt()
}

/// The sum that a controller checks what it is told by Bluetooth with.
fn sum(first: u8, bytes: &[u8]) -> u32 {
    let step = |c: u32, b: &u8| (0..8).fold(c ^ *b as u32, |c, _| if c & 1 != 0 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 });
    !std::iter::once(&first).chain(bytes).fold(u32::MAX, step)
}

/// What to tell it to shake this hard, `nth` time (a wheel goes to and fro).
pub fn message(how: How, air: bool, hard: f32, nth: usize) -> Vec<u8> {
    let hard = hard.clamp(0.0, 1.0);
    // The heavy weight on the left for the blow, the light one on the right for its rattle.
    let (heavy, light) = ((hard * 255.0) as u8, (hard * hard * 200.0) as u8);
    let mut m = match (how, air) {
        (How::DualSense, false) => {
            let mut m = vec![0u8; 48];
            m[..5].copy_from_slice(&[0x02, 0x03, 0, light, heavy]);
            return m;
        }
        (How::DualShock, false) => {
            let mut m = vec![0u8; 32];
            (m[0], m[1], m[4], m[5]) = (0x05, 0x01, light, heavy);
            return m;
        }
        (How::Wheel, _) => {
            // (half as hard as it could: nobody should hurt a thumb)
            let push = (hard * 0x38 as f32) as i32 * if nth % 2 == 0 { 1 } else { -1 };
            return if push == 0 { vec![0, 0x13, 0, 0, 0, 0, 0, 0] } else { vec![0, 0x11, 0x08, (0x80 + push) as u8, 0x80, 0, 0, 0] };
        }
        (How::DualSense, true) => {
            let mut m = vec![0u8; 78];
            m[..7].copy_from_slice(&[0x31, (nth as u8 & 15) << 4, 0x10, 0x03, 0, light, heavy]);
            m
        }
        (How::DualShock, true) => {
            let mut m = vec![0u8; 78];
            (m[0], m[1], m[3], m[6], m[7]) = (0x11, 0xc0, 0x01, light, heavy);
            m
        }
    };
    let end = m.len() - 4;
    let s = sum(0xa2, &m[..end]);
    m[end..].copy_from_slice(&s.to_le_bytes());
    m
}

/// Tells it, and whether that worked.
trait Tell {
    fn tell(&mut self, to: &Shakes, hard: f32, nth: usize) -> bool;
}

/// How long it shakes for a blow (seconds).
fn long(hard: f32) -> Duration {
    Duration::from_secs_f32(0.12 + 0.3 * hard)
}

/// Shakes what it is told to until nobody listens any more, and leaves nothing shaking.
fn run(told: Receiver<(Shakes, f32)>, mut to: impl Tell) {
    let mut on: Option<(Shakes, f32, Instant)> = None;
    let mut nth = 0;
    loop {
        let next = match &on {
            None => told.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some((s, _, until)) => {
                // (a wheel goes to and fro; the others are told again once or twice, should one message get lost)
                let wheel = matches!(s, Shakes::Hid { how: How::Wheel, .. });
                told.recv_timeout(until.saturating_duration_since(Instant::now()).min(Duration::from_millis(if wheel { 28 } else { 120 })))
            }
        };
        match next {
            Ok((s, hard)) => {
                if on.as_ref().is_some_and(|o| o.0 != s) {
                    to.tell(&on.take().unwrap().0, 0.0, 0);
                }
                // A blow in the middle of a harder one isn't felt.
                if on.as_ref().is_some_and(|o| o.1 > hard) {
                    continue;
                }
                on = Some((s, hard, Instant::now() + long(hard)));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                on.iter().for_each(|o| drop(to.tell(&o.0, 0.0, 0)));
                return;
            }
        }
        let Some((s, hard, until)) = &on else { continue };
        let left = until.saturating_duration_since(Instant::now()).as_secs_f32() / long(*hard).as_secs_f32();
        nth += 1;
        // It fades.
        if !to.tell(s, if left > 0.0 { hard * (0.4 + 0.6 * left) } else { 0.0 }, nth) || left <= 0.0 {
            on = None;
        }
    }
}

/// Shakes controllers from a thread of its own.
pub struct Rumble(Sender<(Shakes, f32)>);

impl Rumble {
    #[cfg(windows)]
    pub fn new() -> Rumble {
        let (to, told) = channel();
        let _ = std::thread::Builder::new().name("rumble".into()).spawn(move || run(told, windows::Out::default()));
        Rumble(to)
    }

    #[cfg(not(windows))]
    pub fn new() -> Rumble {
        Rumble(channel().0)
    }

    pub fn shake(&self, what: &Shakes, hard: f32) {
        let _ = self.0.send((what.clone(), hard));
    }
}

#[cfg(windows)]
mod windows {
    use super::super::hid::{Handle, file};
    use super::*;
    use windows_sys::Win32::Foundation::GENERIC_WRITE;
    use windows_sys::Win32::Storage::FileSystem::WriteFile;
    use windows_sys::Win32::UI::Input::XboxController::{XINPUT_VIBRATION, XInputSetState};

    /// The one that was told last.
    #[derive(Default)]
    pub struct Out(Option<(Arc<Vec<u16>>, Handle)>);

    impl Tell for Out {
        fn tell(&mut self, to: &Shakes, hard: f32, nth: usize) -> bool {
            match to {
                Shakes::Xbox(k) => {
                    let v = XINPUT_VIBRATION { wLeftMotorSpeed: (hard * 65535.0) as u16, wRightMotorSpeed: (hard * hard * 50000.0) as u16 };
                    unsafe { XInputSetState(*k, &v) == 0 }
                }
                Shakes::Hid { path, how, air, long } => {
                    if self.0.as_ref().is_none_or(|o| o.0 != *path) {
                        self.0 = file(path, GENERIC_WRITE, 0).map(|h| (path.clone(), h));
                    }
                    let Some((_, h)) = &self.0 else { return false };
                    let mut m = message(*how, *air, hard, nth);
                    // (Windows wants them all as long as the longest)
                    m.resize(m.len().max(*long), 0);
                    let mut sent = 0;
                    let ok = unsafe { WriteFile(h.0, m.as_ptr(), m.len() as u32, &mut sent, std::ptr::null_mut()) != 0 };
                    if !ok {
                        self.0 = None;
                    }
                    ok
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn each_is_told_in_its_own_way() {
        // (the sum as everybody else works it out)
        assert_eq!(sum(b'1', b"23456789"), 0xcbf4_3926);
        let m = message(How::DualSense, false, 1.0, 0);
        assert_eq!((m.len(), &m[..5]), (48, &[2, 3, 0, 200, 255][..]));
        let m = message(How::DualShock, false, 1.0, 0);
        assert_eq!((m.len(), &m[..6]), (32, &[5, 1, 0, 0, 200, 255][..]));
        for how in [How::DualSense, How::DualShock] {
            let m = message(how, true, 0.5, 3);
            assert_eq!((m.len(), u32::from_le_bytes(m[74..].try_into().unwrap())), (78, sum(0xa2, &m[..74])));
            assert!(m.contains(&127));
        }
        // A wheel is pushed to and fro, never harder than half, and is let go at the end.
        let [a, b, end] = [message(How::Wheel, false, 1.0, 0), message(How::Wheel, false, 1.0, 1), message(How::Wheel, false, 0.0, 2)];
        assert_eq!((a.len(), a[3], b[3], end[1]), (8, 0x80 + 0x38, 0x80 - 0x38, 0x13));
    }

    #[test]
    fn only_a_real_blow_is_felt() {
        assert_eq!([felt(0.0), felt(0.2), felt(9.0)], [0.0, 0.0, 1.0]);
        assert!(felt(0.5) > 0.4 && felt(0.5) < felt(1.0));
    }

    type Said = Arc<Mutex<Vec<(Shakes, f32)>>>;
    struct Notes(Said);
    impl Tell for Notes {
        fn tell(&mut self, to: &Shakes, hard: f32, _: usize) -> bool {
            self.0.lock().unwrap().push((to.clone(), hard));
            true
        }
    }

    #[test]
    fn it_shakes_for_a_moment_and_never_goes_on() {
        let said = Said::default();
        let (to, told) = channel();
        let notes = Notes(said.clone());
        let t = std::thread::spawn(move || run(told, notes));
        to.send((Shakes::Xbox(0), 0.5)).unwrap();
        // (on a busy computer the thread gets its turn late)
        let end = Instant::now() + Duration::from_secs(10);
        while said.lock().unwrap().last().is_none_or(|x| x.1 != 0.0) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(300));
        {
            let s = said.lock().unwrap();
            assert!(s[0].1 > 0.4 && s.last().unwrap().1 == 0.0 && s.len() < 8, "{s:?}");
        }
        // Another one is taken into the hands, then Play is left: neither goes on shaking.
        said.lock().unwrap().clear();
        to.send((Shakes::Xbox(0), 1.0)).unwrap();
        to.send((Shakes::Xbox(1), 0.8)).unwrap();
        std::thread::sleep(Duration::from_millis(60));
        drop(to);
        t.join().unwrap();
        let s = said.lock().unwrap();
        for k in 0..2 {
            assert_eq!(s.iter().rfind(|x| x.0 == Shakes::Xbox(k)).unwrap().1, 0.0, "{s:?}");
        }
    }
}
