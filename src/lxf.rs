//! LEGO Digital Designer files: .lxfml (XML) and .lxf (a zip holding IMAGE100.LXFML), read and
//! written with LDD's own part and colour table (`ldraw.xml`, which Studio ships in its `data`
//! folder; read where it is installed). The conversion was fitted on the owner's .io files that
//! hold both Studio's model.ldr and its model.lxfml: 739 of 772 parts land where Studio put them.
//!
//! LDD units are 0.4 mm (25 LDU), with y up and z toward the viewer: LDraw = (x, -y, -z) * 25.
//! Each LDD part has its own origin; `ldraw.xml` gives per part an axis-angle turn and an offset.

use crate::ldraw::*;
use crate::xml::{Doc, El};
use glam::{Mat3, Mat4, Vec3};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// One part's entry: LDraw file, axis-angle turn (radians, axis) and offset (LDD units).
#[derive(Clone, Debug)]
struct Turn {
    ldraw: String,
    angle: f32,
    axis: Vec3,
    t: Vec3,
}

#[derive(Default)]
pub struct Mapping {
    /// LDD material → LDraw colour, and back.
    to_ldraw_colour: HashMap<u32, u32>,
    to_lego_colour: HashMap<u32, u32>,
    /// LDD design id → turn; LDraw file → (design id, turn).
    by_design: HashMap<u32, Turn>,
    by_ldraw: HashMap<String, (u32, Turn)>,
    pub source: Option<PathBuf>,
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let k = format!(" {name}=\"");
    let i = tag.find(&k)? + k.len();
    Some(&tag[i..i + tag[i..].find('"')?])
}

impl Mapping {
    /// LDD's table from text (`ldraw.xml`).
    pub fn parse(text: &str, source: Option<PathBuf>) -> Mapping {
        let mut m = Mapping { source, ..Default::default() };
        for tag in text.split('<').filter(|t| t.starts_with("Material ") || t.starts_with("Transformation ")) {
            if tag.starts_with("Material ") {
                if let (Some(l), Some(g)) = (attr(tag, "ldraw").and_then(|v| v.parse().ok()), attr(tag, "lego").and_then(|v| v.parse().ok())) {
                    m.to_ldraw_colour.entry(g).or_insert(l);
                    m.to_lego_colour.entry(l).or_insert(g);
                }
                continue;
            }
            let f = |k: &str| attr(tag, k).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
            let (Some(ldraw), Some(lego)) = (attr(tag, "ldraw"), attr(tag, "lego").and_then(|v| v.parse::<u32>().ok())) else { continue };
            let turn = Turn { ldraw: ldraw.to_lowercase(), angle: f("angle"), axis: Vec3::new(f("ax"), f("ay"), f("az")), t: Vec3::new(f("tx"), f("ty"), f("tz")) };
            m.by_ldraw.entry(turn.ldraw.clone()).or_insert((lego, turn.clone()));
            m.by_design.entry(lego).or_insert(turn);
        }
        m
    }

    /// Studio's copy beside its parts library, or LDD's own.
    pub fn find(lib_root: Option<&Path>) -> Mapping {
        let mut places: Vec<PathBuf> = Vec::new();
        if let Some(r) = lib_root {
            if let Some(p) = r.parent() {
                places.push(p.join("data").join("ldraw.xml"));
            }
        }
        if let Some(s) = crate::ldraw::studio_dir() {
            places.push(s.join("data").join("ldraw.xml"));
        }
        for base in ["C:/Program Files (x86)/LEGO Company/LEGO Digital Designer", "C:/Program Files/LEGO Company/LEGO Digital Designer"] {
            places.push(Path::new(base).join("ldraw.xml"));
        }
        if let Ok(a) = std::env::var("APPDATA") {
            places.push(Path::new(&a).join("LEGO Company").join("LEGO Digital Designer").join("ldraw.xml"));
        }
        for p in places {
            if let Ok(t) = std::fs::read_to_string(&p) {
                return Mapping::parse(&t, Some(p));
            }
        }
        Mapping::default()
    }

    /// Whose places the table leads to: Stud.io has one for its own parts, LDD's is for LDraw's.
    pub fn places(&self) -> Places {
        let of_ldd = |p: &PathBuf| p.components().any(|c| c.as_os_str() == "LEGO Company");
        if self.source.as_ref().is_none_or(of_ldd) { Places::LDraw } else { Places::Studio }
    }

    fn turn(&self, design: u32) -> Turn {
        self.by_design.get(&design).cloned().unwrap_or(Turn { ldraw: format!("{design}.dat"), angle: 0.0, axis: Vec3::X, t: Vec3::ZERO })
    }
}

/// Flips y and z (LDD's axes to LDraw's).
const C: Mat3 = Mat3::from_cols(Vec3::X, Vec3::NEG_Y, Vec3::NEG_Z);

fn turn_matrix(t: &Turn) -> Mat3 {
    let a = Vec3::new(t.axis.x, -t.axis.y, -t.axis.z).normalize_or(Vec3::X);
    Mat3::from_axis_angle(a, t.angle).transpose()
}

/// LDD bone (12 numbers: rotation by columns, then position) → LDraw matrix.
fn to_ldraw(bone: &[f32], t: &Turn) -> Mat4 {
    let r = Mat3::from_cols(Vec3::new(bone[0], bone[1], bone[2]), Vec3::new(bone[3], bone[4], bone[5]), Vec3::new(bone[6], bone[7], bone[8]));
    let p = Vec3::new(bone[9], bone[10], bone[11]) * 25.0;
    let q = C * r * C * turn_matrix(t);
    let pos = C * p + q * (Vec3::new(-t.t.x, t.t.y, t.t.z) * 25.0);
    Mat4::from_cols(q.x_axis.extend(0.0), q.y_axis.extend(0.0), q.z_axis.extend(0.0), pos.extend(1.0))
}

/// LDraw matrix → LDD bone (the inverse of `to_ldraw`).
fn to_bone(m: &Mat4, t: &Turn) -> [f32; 12] {
    let q = Mat3::from_mat4(*m);
    let r = C * q * turn_matrix(t).transpose() * C;
    let pos = m.w_axis.truncate();
    let p = C * (pos - q * (Vec3::new(-t.t.x, t.t.y, t.t.z) * 25.0)) / 25.0;
    let c = r.to_cols_array();
    [c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7], c[8], p.x, p.y, p.z]
}

/// The LXFML text inside an .lxf (zip) or .lxfml file.
pub fn read_lxfml(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.starts_with(b"PK") {
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
        let name = z.file_names().filter_map(|n| n.ok()).map(|n| n.to_string()).find(|n| n.to_lowercase().ends_with(".lxfml")).ok_or("the .lxf holds no LXFML")?;
        let mut s = String::new();
        std::io::Read::read_to_string(&mut z.by_name(&name).map_err(|e| e.to_string())?, &mut s).map_err(|e| e.to_string())?;
        return Ok(s);
    }
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

/// LXFML → an LDraw model (one step). Returns the model and how many parts had no table entry.
pub fn import(text: &str, title: &str, map: &Mapping) -> Result<(Document, usize), String> {
    let x = Doc::parse(text.trim_start_matches('\u{feff}'))?;
    let mut out = String::new();
    out.push_str(&format!("0 {title}\r\n0 Name: {title}.ldr\r\n0 Author: \r\n"));
    let mut unmapped = 0;
    let mut parts = Vec::new();
    collect_parts(&x.root, &mut parts);
    for p in parts {
        let Some(design) = p.get("designID").and_then(|d| d.split(';').next()).and_then(|d| d.parse::<u32>().ok()) else { continue };
        let Some(bone) = p.child("Bone").and_then(|b| b.get("transformation")) else { continue };
        let b: Vec<f32> = bone.split(',').filter_map(|v| v.trim().parse().ok()).collect();
        if b.len() != 12 {
            continue;
        }
        if !map.by_design.contains_key(&design) {
            unmapped += 1;
        }
        let t = map.turn(design);
        let mat = p.get("materials").and_then(|m| m.split([',', ':']).next()).and_then(|m| m.parse::<u32>().ok()).unwrap_or(194);
        let colour = map.to_ldraw_colour.get(&mat).copied().unwrap_or(7);
        let line = PartLine { color: colour, m: to_ldraw(&b, &t), name: t.ldraw.clone(), orig: None, hidden: false, glow: None, glue: None, play: None };
        out.push_str(&line.text());
        out.push_str("\r\n");
    }
    Ok((Document::parse(out.as_bytes()), unmapped))
}

fn collect_parts<'a>(e: &'a El, out: &mut Vec<&'a El>) {
    for k in e.elements() {
        if k.tag == "Part" {
            out.push(k);
        } else {
            collect_parts(k, out);
        }
    }
}

/// The model (submodels flattened) as LXFML, in the shape Studio writes (version 7).
pub fn export(instances: &[Instance], title: &str, map: &Mapping) -> String {
    let mut root = El::new("LXFML").with("versionMajor", "7").with("versionMinor", "0").with("versionPatch", "0").with("name", title);
    let mut meta = El::new("Meta");
    meta.push(El::new("Application").with("name", "BrickCraft").with("versionMajor", env!("CARGO_PKG_VERSION")).with("versionMinor", "0"));
    root.push(meta);
    let mut cams = El::new("Cameras");
    cams.push(El::new("Camera").with("refID", "0").with("orthographic", "False").with("fieldOfView", "80").with("distance", "100").with("transformation", "1,0,0,0,1,0,0,0,1,0,0,100"));
    root.push(cams);
    let mut bricks = El::new("Bricks").with("cameraRef", "0");
    for (k, i) in instances.iter().enumerate() {
        let name = i.name.to_lowercase();
        let (design, turn) = map.by_ldraw.get(&name).cloned().unwrap_or_else(|| {
            let d = name.trim_end_matches(".dat").trim_start_matches(|c: char| !c.is_ascii_digit()).split(|c: char| !c.is_ascii_digit()).next().and_then(|d| d.parse().ok()).unwrap_or(3001);
            (d, Turn { ldraw: name.clone(), angle: 0.0, axis: Vec3::X, t: Vec3::ZERO })
        });
        let bone = to_bone(&i.m, &turn);
        let mat = map.to_lego_colour.get(&i.color).copied().unwrap_or(194);
        let id = k.to_string();
        let mut part = El::new("Part").with("refID", id.clone()).with("designID", design.to_string()).with("partType", "rigid").with("materials", format!("{mat}:0"));
        part.push(El::new("Bone").with("refID", id.clone()).with("transformation", bone.iter().map(|v| fmt_num(*v)).collect::<Vec<_>>().join(",")));
        let mut brick = El::new("Brick").with("refID", id).with("designID", design.to_string());
        brick.push(part);
        bricks.push(brick);
    }
    root.push(bricks);
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\" ?>\r\n{}\r\n", Doc::new(root).write())
}

/// An .lxf: a zip holding IMAGE100.LXFML and its picture IMAGE100.PNG.
pub fn lxf_zip(lxfml: &str, png: &[u8]) -> Vec<u8> {
    crate::iofile::write_zip(&[("IMAGE100.LXFML".to_string(), lxfml.as_bytes().to_vec()), ("IMAGE100.PNG".to_string(), png.to_vec())], None)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = r#"<LDrawMapping><Material ldraw="4" lego="21" /><Material ldraw="1" lego="23" />
<Transformation ldraw="3001.dat" lego="3001" angle="0" ax="1" ay="0" az="0" tx="-1.2" ty="-0.96" tz="0.4" />
<Transformation ldraw="41239.dat" lego="41239" angle="2.094395" ax="-0.5773503" ay="-0.5773503" az="-0.5773503" tx="0" ty="0.4" tz="-4.8" /></LDrawMapping>"#;

    #[test]
    fn ldd_and_ldraw_convert_both_ways() {
        let map = Mapping::parse(TABLE, None);
        let turned = Mat4::from_cols_array(&[0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 50.0, -70.0, 110.0, 1.0]);
        let inst = vec![
            Instance { line: 0, step: 0, m: Mat4::from_translation(Vec3::new(20.0, -24.0, -40.0)), color: 4, name: "3001.dat".into(), glow: None, glue: None },
            Instance { line: 1, step: 0, m: turned, color: 1, name: "41239.dat".into(), glow: None, glue: None },
        ];
        let x = export(&inst, "t", &map);
        assert!(x.contains("designID=\"3001\"") && x.contains("materials=\"21:0\""));
        let (doc, unmapped) = import(&x, "t", &map).unwrap();
        assert_eq!(unmapped, 0);
        let back: Vec<PartLine> = doc.lines.iter().filter_map(|l| if let Line::Part(p) = l { Some(p.clone()) } else { None }).collect();
        assert_eq!(back.len(), 2);
        for (p, i) in back.iter().zip(&inst) {
            assert_eq!((p.name.as_str(), p.color), (i.name.as_str(), i.color));
            assert!(p.m.abs_diff_eq(i.m, 1e-3), "{:?} vs {:?}", p.m, i.m);
        }
    }

    #[test]
    fn studios_own_lxfml_lands_like_its_ldraw() {
        // From the owner's sturdyCar.io: Studio wrote 3703 at LDD (-6.8, -0.02, -2) and LDraw
        // (-20, -24, 50) with ldraw.xml's offset (-6, -0.98, 0).
        let map = Mapping::parse(r#"<Transformation ldraw="3703.dat" lego="3703" angle="0" ax="1" ay="0" az="0" tx="-6" ty="-0.98" tz="0" />"#, None);
        let m = to_ldraw(&[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, -6.8, -0.02, -2.0], &map.turn(3703));
        assert!(m.w_axis.truncate().abs_diff_eq(Vec3::new(-20.0, -24.0, 50.0), 0.01), "{:?}", m.w_axis);
    }
}
