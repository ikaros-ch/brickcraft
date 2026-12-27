//! Reads game controllers from Windows itself: Xbox ones through XInput, all others by the reports they send.
//!
//! (Windows' newer ways ask a service of its own for them. Where that is turned off, they find none at all.)

use super::keys::Kind;
use super::pads::{Layout, Pad, Raw, Shared, whole};
use super::rumble::{Shakes, how};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Devices::HumanInterfaceDevice::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Input::XboxController::*;

/// How often it is looked whether another one was connected.
const AGAIN: Duration = Duration::from_secs(1);

/// Something of Windows' that is closed when it is no longer needed.
pub(super) struct Handle(pub(super) HANDLE);
unsafe impl Send for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

pub fn watch(s: Shared) {
    let _ = std::thread::Builder::new().name("controllers".into()).spawn(move || {
        // Those that are being read, and what isn't a controller.
        let reads: Arc<Mutex<HashSet<Vec<u16>>>> = Default::default();
        let mut others: HashSet<Vec<u16>> = HashSet::new();
        let next = AtomicUsize::new(100);
        let mut looked: Option<Instant> = None;
        let mut xbox: HashMap<u32, u32> = HashMap::new();
        while !s.stop.load(Ordering::Relaxed) {
            let look = looked.is_none_or(|l| l.elapsed() > AGAIN);
            if look {
                looked = Some(Instant::now());
                let there = paths();
                others.retain(|p| there.contains(p));
                let mut kept = false;
                for p in there {
                    if others.contains(&p) || reads.lock().unwrap().contains(&p) {
                        continue;
                    }
                    match Device::open(&p) {
                        Found::Controller(d) => {
                            reads.lock().unwrap().insert(p.clone());
                            let (s, reads, id) = (s.clone(), reads.clone(), next.fetch_add(1, Ordering::Relaxed));
                            let _ = std::thread::Builder::new().name("controller".into()).spawn(move || {
                                d.read(id, &s);
                                s.gone(id);
                                reads.lock().unwrap().remove(&p);
                            });
                        }
                        Found::Kept => kept = true,
                        Found::Other => drop(others.insert(p)),
                    }
                }
                s.kept.store(kept, Ordering::Relaxed);
            }
            // (asking for one that isn't there takes Windows a while)
            for k in (0..4u32).filter(|k| look || xbox.contains_key(k)).collect::<Vec<_>>() {
                let mut x: XINPUT_STATE = unsafe { std::mem::zeroed() };
                if unsafe { XInputGetState(k, &mut x) } == ERROR_SUCCESS {
                    if xbox.insert(k, x.dwPacketNumber) != Some(x.dwPacketNumber) {
                        let (g, mut p) = (x.Gamepad, Pad::new(k as usize, "Xbox controller", Kind::Xbox));
                        let mut about: XINPUT_CAPABILITIES = unsafe { std::mem::zeroed() };
                        let wheel = unsafe { XInputGetCapabilities(k, 0, &mut about) } == ERROR_SUCCESS && about.SubType == XINPUT_DEVSUBTYPE_WHEEL;
                        (p.wheel, p.shakes) = (wheel.then_some(900.0), Some(Shakes::Xbox(k)));
                        p.xbox(g.wButtons, [g.bLeftTrigger, g.bRightTrigger], [g.sThumbLX, g.sThumbLY, g.sThumbRX, g.sThumbRY]);
                        s.put(p);
                    }
                } else if xbox.remove(&k).is_some() {
                    s.gone(k as usize);
                }
            }
            std::thread::sleep(Duration::from_millis(if xbox.is_empty() { 100 } else { 6 }));
        }
    });
}

/// Where Windows has every device of that sort: mice, keyboards, controllers and more.
fn paths() -> Vec<Vec<u16>> {
    let mut out = Vec::new();
    unsafe {
        let mut class = std::mem::zeroed();
        HidD_GetHidGuid(&mut class);
        let set = SetupDiGetClassDevsW(&class, std::ptr::null(), std::ptr::null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if set == INVALID_HANDLE_VALUE as isize {
            return out;
        }
        for n in 0.. {
            let mut one: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
            one.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &class, n, &mut one) == 0 {
                break;
            }
            let mut need = 0;
            SetupDiGetDeviceInterfaceDetailW(set, &one, std::ptr::null_mut(), 0, &mut need, std::ptr::null_mut());
            // (as whole numbers, so that it lies where the structure has to)
            let mut room = vec![0u64; need as usize / 8 + 1];
            let detail = room.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &one, detail, need, std::ptr::null_mut(), std::ptr::null_mut()) != 0 {
                let long = need as usize / 2 - 2;
                let path = std::slice::from_raw_parts(std::ptr::addr_of!((*detail).DevicePath) as *const u16, long);
                out.push(path.iter().copied().take_while(|c| *c != 0).chain([0]).collect());
            }
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    out
}

/// The maker and the product that a path names: `vid_054c&pid_0ce6`, or `vid&0002054c_pid&0ce6` by Bluetooth.
fn named(path: &str) -> Option<(u16, u16)> {
    let of = |word: &str| {
        let s = &path[path.find(word)? + 4..];
        let n = s.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(s.len());
        u16::from_str_radix(&s[n.saturating_sub(4)..n], 16).ok()
    };
    Some((of("vid_").or_else(|| of("vid&"))?, of("pid_").or_else(|| of("pid&"))?))
}

enum Found {
    Controller(Device),
    Kept,
    Other,
}

struct Device {
    file: Handle,
    about: PHIDP_PREPARSED_DATA,
    long: usize,
    /// Its axes in the order in which they are numbered: page, number, least, most and how many bits.
    axes: Vec<(u16, u16, i32, i32, u16)>,
    /// Its cross: the lowest number, and how many there are for all the way round.
    hat: Option<(i32, i32)>,
    pad: Pad,
    layout: Option<&'static Layout>,
    sony: bool,
}
unsafe impl Send for Device {}

impl Drop for Device {
    fn drop(&mut self) {
        unsafe { HidD_FreePreparsedData(self.about) };
    }
}

pub(super) fn file(path: &[u16], access: u32, how: u32) -> Option<Handle> {
    let h = unsafe { CreateFileW(path.as_ptr(), access, FILE_SHARE_READ | FILE_SHARE_WRITE, std::ptr::null(), OPEN_EXISTING, how, std::ptr::null_mut()) };
    (h != INVALID_HANDLE_VALUE).then_some(Handle(h))
}

impl Device {
    fn open(path: &[u16]) -> Found {
        let text = String::from_utf16_lossy(path).to_lowercase();
        // (XInput has these)
        if text.contains("&ig_") {
            return Found::Other;
        }
        let known = |v, p| Layout::of(v, p).is_some();
        let Some(look) = file(path, 0, 0) else {
            return if named(&text).is_some_and(|(v, p)| known(v, p)) { Found::Kept } else { Found::Other };
        };
        unsafe {
            let mut who: HIDD_ATTRIBUTES = std::mem::zeroed();
            who.Size = size_of::<HIDD_ATTRIBUTES>() as u32;
            let mut about: PHIDP_PREPARSED_DATA = std::mem::zeroed();
            if !HidD_GetAttributes(look.0, &mut who) || !HidD_GetPreparsedData(look.0, &mut about) {
                return Found::Other;
            }
            let mut d = Device { file: look, about, long: 0, axes: vec![], hat: None, pad: Pad::new(0, "", Kind::Unknown), layout: None, sony: false };
            let mut caps: HIDP_CAPS = std::mem::zeroed();
            // Joysticks, controllers and what else has several axes.
            if HidP_GetCaps(about, &mut caps) != HIDP_STATUS_SUCCESS || caps.UsagePage != 1 || !matches!(caps.Usage, 4 | 5 | 8) {
                return Found::Other;
            }
            d.long = caps.InputReportByteLength as usize;
            let mut n = caps.NumberInputValueCaps;
            let mut values: Vec<HIDP_VALUE_CAPS> = vec![std::mem::zeroed(); n as usize];
            if n > 0 {
                HidP_GetValueCaps(HidP_Input, values.as_mut_ptr(), &mut n, about);
            }
            for v in &values[..n as usize] {
                let (low, high) = if v.IsRange { (v.Anonymous.Range.UsageMin, v.Anonymous.Range.UsageMax) } else { (v.Anonymous.NotRange.Usage, v.Anonymous.NotRange.Usage) };
                for u in low..=high {
                    match (v.UsagePage, u) {
                        (1, 0x39) => d.hat = Some((v.LogicalMin, v.LogicalMax - v.LogicalMin + 1)),
                        (1, 0x30..=0x38) | (2, 0xba..=0xc8) => d.axes.push((v.UsagePage, u, v.LogicalMin, v.LogicalMax, v.BitSize)),
                        _ => {}
                    }
                }
            }
            d.axes.sort_by_key(|a| (a.0, a.1));
            d.axes.dedup_by_key(|a| (a.0, a.1));
            let mut name = [0u16; 128];
            let own = HidD_GetProductString(d.file.0, name.as_mut_ptr() as *mut _, 256);
            let own = if own { String::from_utf16_lossy(&name).trim_end_matches('\0').trim().to_string() } else { String::new() };
            let (v, p) = (who.VendorID, who.ProductID);
            d.layout = Layout::of(v, p);
            d.sony = v == 0x054c && matches!(p, 0x0ce6 | 0x0df2 | 0x05c4 | 0x09cc | 0x0ba0);
            let steers = d.axes.iter().any(|a| (a.0, a.1) == (2, 0xc8));
            let wheel = whole(v, p, &own, steers).filter(|_| d.layout.is_none());
            let kind = if wheel.is_some() { Kind::Wheel } else { Pad::kind(v, p, d.layout.map_or(&own, |l| &l.name), d.layout.is_some()) };
            let name = d.layout.map(|l| l.name.clone()).or(Some(own).filter(|o| !o.is_empty())).unwrap_or_else(|| "USB controller".into());
            d.pad = Pad::new(0, &name, kind);
            d.pad.wheel = wheel;
            let air = text.contains("{00001124-");
            d.pad.shakes = how(v, p, kind).map(|how| Shakes::Hid { path: Arc::new(path.to_vec()), how, air, long: caps.OutputReportByteLength as usize });
            let Some(f) = file(path, GENERIC_READ, FILE_FLAG_OVERLAPPED) else { return Found::Kept };
            d.file = f;
            Found::Controller(d)
        }
    }

    /// What a report says, by the description that the controller has of itself.
    fn raw(&self, report: &mut [u8]) -> Option<Raw> {
        let (at, long) = (report.as_mut_ptr(), report.len() as u32);
        let mut out = Raw::default();
        unsafe {
            let mut on = [0u16; 128];
            let mut n = on.len() as u32;
            // (a report of another sort has none of its buttons)
            if HidP_GetUsages(HidP_Input, 9, 0, on.as_mut_ptr(), &mut n, self.about, at, long) != HIDP_STATUS_SUCCESS {
                return None;
            }
            out.buttons = on[..n as usize].iter().filter(|b| **b > 0).map(|b| b - 1).collect();
            let value = |page, usage| {
                let mut x = 0u32;
                (HidP_GetUsageValue(HidP_Input, page, 0, usage, &mut x, self.about, at, long) == HIDP_STATUS_SUCCESS).then_some(x)
            };
            for (page, usage, low, high, bits) in &self.axes {
                out.axes.push(value(*page, *usage).map_or(0.0, |x| level(x, *low, *high, *bits)));
            }
            if let Some((low, all)) = self.hat {
                out.hat = value(1, 0x39).map(|x| x as i32 - low).filter(|x| (0..all).contains(x)).map(|x| (x * 8 / all.max(1)) as u8);
            }
        }
        Some(out)
    }

    /// Reads it until it is gone or nobody listens any more.
    fn read(mut self, id: usize, s: &Shared) {
        self.pad.id = id;
        s.put(self.pad.clone());
        let ready = Handle(unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) });
        let mut report = vec![0u8; self.long.max(1)];
        while !s.stop.load(Ordering::Relaxed) {
            let mut wait: OVERLAPPED = unsafe { std::mem::zeroed() };
            wait.hEvent = ready.0;
            let mut got = 0u32;
            unsafe {
                ResetEvent(ready.0);
                if ReadFile(self.file.0, report.as_mut_ptr(), report.len() as u32, std::ptr::null_mut(), &mut wait) == 0 && GetLastError() != ERROR_IO_PENDING {
                    return;
                }
                while WaitForSingleObject(ready.0, 200) == WAIT_TIMEOUT {
                    if s.stop.load(Ordering::Relaxed) {
                        // (what it still writes to must not be gone before it has stopped)
                        CancelIoEx(self.file.0, &wait);
                        GetOverlappedResult(self.file.0, &wait, &mut got, 1);
                        return;
                    }
                }
                if GetOverlappedResult(self.file.0, &wait, &mut got, 0) == 0 {
                    return;
                }
            }
            let own = &mut report[..got as usize];
            if self.sony && self.pad.sony(own) {
                s.put(self.pad.clone());
            } else if let Some(raw) = self.raw(own) {
                self.pad.read(&raw, self.layout);
                s.put(self.pad.clone());
            }
        }
    }
}

/// Where an axis stands, from -1 to 1.
fn level(x: u32, low: i32, high: i32, bits: u16) -> f32 {
    let ones = if bits >= 32 { u32::MAX } else { (1 << bits) - 1 };
    // (some say that they go up to -1 and mean that all of their bits count)
    let (low, high) = if high > low { (low as i64, high as i64) } else { (0, ones as i64) };
    let x = if low < 0 && bits > 0 && bits < 32 && x & 1 << (bits - 1) != 0 { (x | !ones) as i32 as i64 } else if low < 0 { x as i32 as i64 } else { x as i64 };
    // The middle is what lies nearest to it: 127 and 128 of 255 are both hardly off.
    (((x - low) as f32 / (high - low) as f32) * 2.0 - 1.0).clamp(-1.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axes_of_every_size_go_from_end_to_end() {
        assert_eq!([level(0, 0, 255, 8), level(255, 0, 255, 8)], [-1.0, 1.0]);
        assert!(level(128, 0, 255, 8).abs() < 0.01 && level(0x8000, 0, 65535, 16).abs() < 0.01);
        // Below nothing, and one whose upper end is told wrongly.
        assert_eq!([level(0x8000, -32768, 32767, 16), level(0x7fff, -32768, 32767, 16), level(0x81, -127, 127, 8)], [-1.0, 1.0, -1.0]);
        assert_eq!([level(0, 0, -1, 16), level(65535, 0, -1, 16)], [-1.0, 1.0]);
    }

    #[test]
    fn a_path_names_its_maker() {
        assert_eq!(named(r"\\?\hid#vid_054c&pid_0ce6&mi_03#9&239d3301&0&0000#{4d1e55b2}"), Some((0x054c, 0x0ce6)));
        assert_eq!(named(r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0ce6#9&1#{4d1e55b2}"), Some((0x054c, 0x0ce6)));
        assert_eq!(named(r"\\?\hid#converteddevice&col01#5&1"), None);
    }
}
