//! Studio `.io` containers: a zip with model.ldr / model2.ldr / modelv2.ldr, model.lxfml,
//! model.ins, .info, thumbnail.png and CustomParts/. Older files are ZipCrypto-encrypted
//! with the legacy password; newer ones are plain. Entries we don't regenerate are kept
//! byte-for-byte, in their original order.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;

pub const LEGACY_PASSWORD: &[u8] = b"soho0909";
pub const LDRAW_ENTRIES: [&str; 3] = ["model.ldr", "model2.ldr", "modelv2.ldr"];

#[derive(Clone, Debug, Default)]
pub struct IoFile {
    pub entries: Vec<(String, Vec<u8>)>,
    pub encrypted: bool,
}

impl IoFile {
    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.entries.iter().find(|e| e.0.eq_ignore_ascii_case(name)).map(|e| e.1.as_slice())
    }

    fn set(&mut self, name: &str, data: Vec<u8>) {
        match self.entries.iter_mut().find(|e| e.0.eq_ignore_ascii_case(name)) {
            Some(e) => e.1 = data,
            None => self.entries.push((name.to_string(), data)),
        }
    }

    /// The LDraw entry the model is loaded from: model.ldr when it has parts, otherwise
    /// the entry with the most part lines (estimated).
    pub fn primary_ldraw(&self) -> Option<&str> {
        let count = |b: &[u8]| String::from_utf8_lossy(b).lines().filter(|l| l.trim_start().starts_with("1 ")).count();
        let present: Vec<(&str, usize)> = LDRAW_ENTRIES
            .iter()
            .filter_map(|n| self.get(n).map(|b| (*n, count(b))))
            .collect();
        if let Some(m) = present.iter().find(|p| p.0 == "model.ldr" && p.1 > 0) {
            return Some(m.0);
        }
        present.iter().max_by_key(|p| p.1).map(|p| p.0)
    }

    /// Replaces an entry's bytes, or adds it at the end.
    pub fn set_entry(&mut self, name: &str, bytes: Vec<u8>) {
        match self.entries.iter_mut().find(|e| e.0 == name) {
            Some(e) => e.1 = bytes,
            None => self.entries.push((name.to_string(), bytes)),
        }
    }

    /// True when `ldr` differs from what the primary entry already holds (compared after the
    /// same parse/serialize, so an unedited model never rewrites anything).
    pub fn needs_update(&self, ldr: &[u8]) -> bool {
        match self.primary_ldraw().and_then(|p| self.get(p)) {
            Some(orig) => orig != ldr && crate::ldraw::Document::parse(orig).serialize() != ldr,
            None => true,
        }
    }

    /// Whether Studio reads this file's connection files in its newer layout: it goes by the
    /// file's version, and 2.2.8 saved the older one (2.24 and later the newer).
    pub fn newer_conns(&self) -> bool {
        let info = self.get(".info").and_then(|b| serde_json::from_slice::<serde_json::Value>(b).ok());
        info.and_then(|v| v["version"].as_str()?.split('.').nth(1)?.parse::<u32>().ok()).is_none_or(|minor| minor > 2)
    }

    /// CustomParts/ entries keyed by the LDraw reference name they answer to.
    pub fn custom_parts(&self) -> HashMap<String, Vec<u8>> {
        let mut out = HashMap::new();
        for (name, data) in &self.entries {
            let n = crate::ldraw::norm_name(name);
            let Some(rest) = n.strip_prefix("customparts/") else { continue };
            // Studio keeps each custom part's connection and collider files beside it
            // (connectivity/<part>.conn, collider/<part>.col): kept under those names.
            if rest.starts_with("connectivity/") && rest.ends_with(".conn") || rest.starts_with("collider/") && rest.ends_with(".col") {
                out.insert(rest.to_string(), data.clone());
                continue;
            }
            if !rest.ends_with(".dat") && !rest.ends_with(".ldr") {
                continue;
            }
            out.insert(rest.to_string(), data.clone());
            for pre in ["parts/", "p/"] {
                if let Some(r) = rest.strip_prefix(pre) {
                    out.insert(r.to_string(), data.clone());
                }
            }
        }
        out
    }

    pub fn read(path: &Path) -> Result<IoFile, String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        IoFile::from_bytes(&bytes)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<IoFile, String> {
        let mut za = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("Not a valid .io file: {e}"))?;
        let mut out = IoFile::default();
        for i in 0..za.len() {
            let mut data = Vec::new();
            let name;
            let plain = za.by_index(i).and_then(|mut f| {
                let n = f.name()?.to_string();
                f.read_to_end(&mut data).map_err(zip::result::ZipError::from)?;
                Ok(n)
            });
            match plain {
                Ok(n) => name = n,
                Err(_) => {
                    data.clear();
                    let mut f = za
                        .by_index_decrypt(i, LEGACY_PASSWORD)
                        .map_err(|e| format!("Could not unlock entry {i}: {e}"))?;
                    name = f.name().map_err(|e| e.to_string())?.to_string();
                    f.read_to_end(&mut data).map_err(|e| format!("Could not read {name}: {e}"))?;
                    out.encrypted = true;
                }
            }
            out.entries.push((name, data));
        }
        Ok(out)
    }

    /// Put an edited model back: the same LDraw text goes into every LDraw entry the file
    /// had (or all three for a new file); .info's part count and the thumbnail are refreshed.
    pub fn update_model(&mut self, ldr: &[u8], parts: usize, thumbnail: Option<Vec<u8>>) {
        let had: Vec<&str> = LDRAW_ENTRIES.iter().copied().filter(|n| self.get(n).is_some()).collect();
        let targets: Vec<&str> = if had.is_empty() { LDRAW_ENTRIES.to_vec() } else { had };
        for n in targets {
            self.set(n, ldr.to_vec());
        }
        let info = match self.get(".info").and_then(|b| serde_json::from_slice::<serde_json::Value>(b).ok()) {
            Some(mut v) => {
                if let Some(o) = v.as_object_mut() {
                    if o.contains_key("total_parts") {
                        o.insert("total_parts".into(), parts.into());
                    }
                }
                Some(serde_json::to_vec(&v).unwrap_or_default())
            }
            // Unknown .info content is left exactly as it was.
            None if self.get(".info").is_some() => None,
            None => Some(serde_json::to_vec(&serde_json::json!({"version": "2.26.0_1", "total_parts": parts})).unwrap()),
        };
        if let Some(i) = info {
            self.set(".info", i);
        }
        if let Some(t) = thumbnail {
            self.set("thumbnail.png", t);
        }
    }

    pub fn write(&self, path: &Path) -> Result<(), String> {
        let bytes = write_zip(&self.entries, if self.encrypted { Some(LEGACY_PASSWORD) } else { None });
        let tmp = path.with_extension("io.tmp");
        std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())
    }
}

// ---------------------------------------------------------------- zip writer
// The zip crate can read ZipCrypto but no longer exposes writing it, so the writer is here:
// deflate via flate2, traditional PKWARE encryption when a password is given.

fn crc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    for (i, e) in t.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB88320 ^ (c >> 1) } else { c >> 1 };
        }
        *e = c;
    }
    t
}

struct ZipCrypto {
    k: [u32; 3],
    t: [u32; 256],
}

impl ZipCrypto {
    fn new(pw: &[u8]) -> ZipCrypto {
        let mut z = ZipCrypto { k: [0x12345678, 0x23456789, 0x34567890], t: crc_table() };
        for &b in pw {
            z.update(b);
        }
        z
    }
    fn crc(&self, c: u32, b: u8) -> u32 {
        self.t[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8)
    }
    fn update(&mut self, b: u8) {
        self.k[0] = self.crc(self.k[0], b);
        self.k[1] = self.k[1].wrapping_add(self.k[0] & 0xFF).wrapping_mul(134775813).wrapping_add(1);
        self.k[2] = self.crc(self.k[2], (self.k[1] >> 24) as u8);
    }
    fn encrypt(&mut self, b: u8) -> u8 {
        let t = (self.k[2] | 2) as u16;
        let out = b ^ ((t.wrapping_mul(t ^ 1)) >> 8) as u8;
        self.update(b);
        out
    }
}

fn dos_time() -> (u16, u16) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    let time = ((rem / 3600) << 11 | ((rem % 3600) / 60) << 5 | (rem % 60) / 2) as u16;
    let date = (((y - 1980).max(0)) << 9 | m << 5 | d) as u16;
    (time, date)
}

pub fn write_zip(entries: &[(String, Vec<u8>)], password: Option<&[u8]>) -> Vec<u8> {
    let (time, date) = dos_time();
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    let mut seed = (time as u64) << 16 ^ date as u64 ^ 0x9E3779B97F4A7C15;
    for (name, data) in entries {
        let is_dir = name.ends_with('/');
        let mut crc = flate2::Crc::new();
        crc.update(data);
        let crc = crc.sum();
        let (method, mut body) = if is_dir || data.is_empty() {
            (0u16, Vec::new())
        } else {
            let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            enc.write_all(data).unwrap();
            let c = enc.finish().unwrap();
            if c.len() < data.len() { (8u16, c) } else { (0u16, data.clone()) }
        };
        let mut flags: u16 = if name.is_ascii() { 0 } else { 0x0800 };
        if let (Some(pw), false) = (password, is_dir) {
            flags |= 1;
            let mut zc = ZipCrypto::new(pw);
            let mut hdr = [0u8; 12];
            for b in hdr.iter_mut().take(11) {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                *b = seed as u8;
            }
            hdr[11] = (crc >> 24) as u8;
            let mut enc: Vec<u8> = hdr.iter().map(|&b| zc.encrypt(b)).collect();
            enc.extend(body.iter().map(|&b| zc.encrypt(b)));
            body = enc;
        }
        let offset = out.len() as u32;
        let nb = name.as_bytes();
        let le16 = |v: &mut Vec<u8>, x: u16| v.extend_from_slice(&x.to_le_bytes());
        let le32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
        le32(&mut out, 0x04034b50);
        le16(&mut out, 20);
        le16(&mut out, flags);
        le16(&mut out, method);
        le16(&mut out, time);
        le16(&mut out, date);
        le32(&mut out, crc);
        le32(&mut out, body.len() as u32);
        le32(&mut out, data.len() as u32);
        le16(&mut out, nb.len() as u16);
        le16(&mut out, 0);
        out.extend_from_slice(nb);
        out.extend_from_slice(&body);

        le32(&mut central, 0x02014b50);
        le16(&mut central, 20);
        le16(&mut central, 20);
        le16(&mut central, flags);
        le16(&mut central, method);
        le16(&mut central, time);
        le16(&mut central, date);
        le32(&mut central, crc);
        le32(&mut central, body.len() as u32);
        le32(&mut central, data.len() as u32);
        le16(&mut central, nb.len() as u16);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le32(&mut central, if is_dir { 0x10 } else { 0x20 });
        le32(&mut central, offset);
        central.extend_from_slice(nb);
    }
    let cd_off = out.len() as u32;
    let cd_len = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x06054b50u32.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_len.to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_and_encrypted_roundtrip() {
        let entries = vec![
            ("model.ldr".to_string(), b"0 test\r\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\r\n".to_vec()),
            (".info".to_string(), br#"{"version":"x","total_parts":1}"#.to_vec()),
            ("CustomParts/".to_string(), vec![]),
            ("thumbnail.png".to_string(), vec![1, 2, 3]),
        ];
        for pw in [None, Some(LEGACY_PASSWORD)] {
            let z = write_zip(&entries, pw);
            let io = IoFile::from_bytes(&z).unwrap();
            assert_eq!(io.entries, entries);
            assert_eq!(io.encrypted, pw.is_some());
        }
    }

    #[test]
    fn unedited_resave_keeps_every_entry() {
        let entries = vec![
            ("model.ldr".to_string(), b"0 M\xE9\r\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n".to_vec()),
            ("model2.ldr".to_string(), b"0 different\r\n0 PE_TEX_INFO x\r\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\r\n".to_vec()),
            (".info".to_string(), b"not json".to_vec()),
        ];
        let io = IoFile::from_bytes(&write_zip(&entries, Some(LEGACY_PASSWORD))).unwrap();
        let doc = crate::ldraw::Document::parse(io.get(io.primary_ldraw().unwrap()).unwrap());
        assert!(!io.needs_update(&doc.serialize()));
        let again = IoFile::from_bytes(&write_zip(&io.entries, Some(LEGACY_PASSWORD))).unwrap();
        assert_eq!(again.entries, entries);
    }
}
