//! Object notes: an optional sidecar file per EDS of the library
//! (`<stem>.notes.json` beside `<stem>.eds`) with a factor, an offset, a
//! unit and bit names per object, and the one function that decides the
//! text of an object value (`note_text`): bit names first, then the scaled
//! value with the unit, else the caller's raw text.
//!
//! File format (`version` 1):
//!
//! ```json
//! {
//!   "version": 1,
//!   "objects": {
//!     "2100:00": { "bits": { "0": "ready", "7": "fault" } },
//!     "6401:01": { "factor": 0.001, "unit": "V" }
//!   }
//! }
//! ```
//!
//! Keys are `index:sub` in hex. Unknown fields (at the top, per object) and
//! entries that do not parse are kept when the file is written again.

use crate::canopen::decode::ERROR_REGISTER_BITS;
use crate::canopen::types::{self, DataType, Value};
use crate::signals::{SignalDef, SignalSource};
use serde_json::{Map, Value as Json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The file version written.
pub const NOTES_VERSION: u64 = 1;
/// The end of a notes file name (`<stem>.notes.json`).
pub const NOTES_SUFFIX: &str = ".notes.json";
/// The most decimals of a scaled value.
const MAX_DECIMALS: usize = 6;

/// The notes of one object.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjNote {
    pub factor: f64,
    pub offset: f64,
    pub unit: String,
    /// Bit number -> short name.
    pub bits: BTreeMap<u8, String>,
    /// Fields of the file that this version does not know (kept).
    extra: Map<String, Json>,
}

impl Default for ObjNote {
    fn default() -> Self {
        ObjNote { factor: 1.0, offset: 0.0, unit: String::new(), bits: BTreeMap::new(), extra: Map::new() }
    }
}

impl ObjNote {
    /// A factor, an offset or a unit is set.
    pub fn has_scaling(&self) -> bool {
        self.factor != 1.0 || self.offset != 0.0 || !self.unit.trim().is_empty()
    }

    /// At least one bit has a name.
    pub fn has_bits(&self) -> bool {
        self.bits.values().any(|n| !n.trim().is_empty())
    }

    /// Nothing is set (the entry can go).
    pub fn is_empty(&self) -> bool {
        !self.has_scaling() && !self.has_bits() && self.extra.is_empty()
    }

    /// The name of bit `b` (an empty name is no name).
    pub fn bit_name(&self, b: u32) -> Option<&str> {
        let b = u8::try_from(b).ok()?;
        self.bits.get(&b).map(|s| s.trim()).filter(|s| !s.is_empty())
    }

    fn to_json(&self) -> Json {
        let mut m = self.extra.clone();
        if self.factor != 1.0 {
            m.insert("factor".into(), num(self.factor));
        }
        if self.offset != 0.0 {
            m.insert("offset".into(), num(self.offset));
        }
        if !self.unit.is_empty() {
            m.insert("unit".into(), Json::String(self.unit.clone()));
        }
        let bits: Map<String, Json> = self.bits.iter().filter(|(_, n)| !n.trim().is_empty()).map(|(b, n)| (b.to_string(), Json::String(n.trim().to_string()))).collect();
        if !bits.is_empty() {
            m.insert("bits".into(), Json::Object(bits));
        }
        Json::Object(m)
    }

    fn from_json(v: &Json) -> Result<ObjNote, String> {
        let Json::Object(m) = v else { return Err("not an object".to_string()) };
        let mut n = ObjNote::default();
        for (k, v) in m {
            match k.as_str() {
                "factor" => n.factor = v.as_f64().filter(|x| x.is_finite()).ok_or("factor is not a number")?,
                "offset" => n.offset = v.as_f64().filter(|x| x.is_finite()).ok_or("offset is not a number")?,
                "unit" => n.unit = v.as_str().ok_or("unit is not a text")?.to_string(),
                "bits" => {
                    let Json::Object(bm) = v else { return Err("bits is not a map".to_string()) };
                    for (bk, bv) in bm {
                        let b: u8 = bk.trim().parse().ok().filter(|b| *b < 64).ok_or_else(|| format!("bit number '{bk}'"))?;
                        n.bits.insert(b, bv.as_str().ok_or_else(|| format!("bit {b}: name is not a text"))?.to_string());
                    }
                }
                _ => {
                    n.extra.insert(k.clone(), v.clone());
                }
            }
        }
        Ok(n)
    }
}

/// A number for JSON (an integer when it is one).
fn num(x: f64) -> Json {
    if x.fract() == 0.0 && x.abs() < 9.0e15 {
        Json::from(x as i64)
    } else {
        serde_json::Number::from_f64(x).map(Json::Number).unwrap_or(Json::Null)
    }
}

/// The notes of one EDS.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObjNotes {
    entries: BTreeMap<(u16, u8), ObjNote>,
    /// Object entries that do not parse, by their key (kept as they are).
    unparsed: Map<String, Json>,
    /// Top-level fields this version does not know (kept).
    extra: Map<String, Json>,
}

/// "2100:00".
pub fn object_key(index: u16, sub: u8) -> String {
    format!("{index:04X}:{sub:02X}")
}

/// "2100:00", "0x2100:0", "2100:1a" -> (index, sub).
pub fn parse_key(k: &str) -> Option<(u16, u8)> {
    let (i, s) = k.trim().split_once(':')?;
    let strip = |t: &str| {
        let t = t.trim();
        t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t).to_string()
    };
    let (i, s) = (strip(i), strip(s));
    if i.is_empty() || s.is_empty() {
        return None;
    }
    Some((u16::from_str_radix(&i, 16).ok()?, u8::from_str_radix(&s, 16).ok()?))
}

/// The notes file name of an EDS file name: `MyDevice.eds` ->
/// `MyDevice.notes.json`.
pub fn notes_file_name(eds_name: &str) -> String {
    let stem = match eds_name.rfind('.') {
        Some(p) if p > 0 => &eds_name[..p],
        _ => eds_name,
    };
    format!("{stem}{NOTES_SUFFIX}")
}

/// The notes file beside an EDS file.
pub fn notes_path(eds_path: &Path) -> PathBuf {
    let name = eds_path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    eds_path.with_file_name(notes_file_name(name))
}

impl ObjNotes {
    pub fn get(&self, index: u16, sub: u8) -> Option<&ObjNote> {
        self.entries.get(&(index, sub))
    }

    /// Set the notes of an object; an empty note removes the entry.
    pub fn set(&mut self, index: u16, sub: u8, note: ObjNote) {
        if note.is_empty() {
            self.entries.remove(&(index, sub));
        } else {
            self.entries.insert((index, sub), note);
        }
    }

    pub fn remove(&mut self, index: u16, sub: u8) -> bool {
        self.entries.remove(&(index, sub)).is_some()
    }

    /// No object has notes.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// The objects with notes, in index order.
    pub fn iter(&self) -> impl Iterator<Item = (&(u16, u8), &ObjNote)> {
        self.entries.iter()
    }

    /// Parse the text of a notes file.
    pub fn parse(text: &str) -> Result<ObjNotes, String> {
        let v: Json = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let Json::Object(top) = v else { return Err("the file is not a JSON object".to_string()) };
        let mut n = ObjNotes::default();
        for (k, v) in top {
            match k.as_str() {
                "version" => {}
                "objects" => {
                    let Json::Object(objs) = v else { return Err("\"objects\" is not a map".to_string()) };
                    for (ok, ov) in objs {
                        match (parse_key(&ok), ObjNote::from_json(&ov)) {
                            (Some((i, s)), Ok(note)) => {
                                n.entries.insert((i, s), note);
                            }
                            (Some(_), Err(e)) => return Err(format!("object {ok}: {e}")),
                            (None, _) => {
                                n.unparsed.insert(ok, ov);
                            }
                        }
                    }
                }
                _ => {
                    n.extra.insert(k, v);
                }
            }
        }
        Ok(n)
    }

    /// The file text (pretty JSON, keys `index:sub` in hex, LF).
    pub fn to_text(&self) -> String {
        let mut top = self.extra.clone();
        top.insert("version".into(), Json::from(NOTES_VERSION));
        let mut objs = self.unparsed.clone();
        for ((i, s), note) in &self.entries {
            objs.insert(object_key(*i, *s), note.to_json());
        }
        top.insert("objects".into(), Json::Object(objs));
        let mut t = serde_json::to_string_pretty(&Json::Object(top)).unwrap_or_default();
        t.push('\n');
        t
    }

    /// Read a notes file. A missing file gives empty notes; a file that
    /// does not parse is an error (the caller ignores the file and says so).
    pub fn load(path: &Path) -> Result<ObjNotes, String> {
        match std::fs::read(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(ObjNotes::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
            Ok(b) => {
                let text = crate::eds::decode_text(&b);
                ObjNotes::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
            }
        }
    }

    /// Write the notes file (through a temporary file and a rename).
    pub fn save(&self, path: &Path) -> Result<(), crate::library::LibError> {
        crate::library::write_atomic(path, self.to_text().as_bytes())
    }
}

// ------------------------------------------------------------ value text

/// The bit width of an integer type with bit rows (8, 16, 24 or 32 bits;
/// not BOOLEAN, not longer than 32 bits).
pub fn bit_width(dt: Option<DataType>) -> Option<u32> {
    let dt = dt?;
    if !dt.is_integer() || dt == DataType::Boolean {
        return None;
    }
    let n = dt.size()? as u32 * 8;
    (n <= 32).then_some(n)
}

/// `0x86 = ready | overload | fault`: the names of the set
/// bits in bit order, `bit 3` for a set bit without a name, `0x00 = -` for
/// zero. The hex width is `width` bits.
pub fn bits_text<'a>(value: u64, width: u32, name: impl Fn(u32) -> Option<&'a str>) -> String {
    let digits = (width.div_ceil(4) as usize).max(2);
    let v = if width >= 64 { value } else { value & ((1u64 << width) - 1) };
    let parts: Vec<String> = (0..width.min(64)).filter(|b| v >> b & 1 == 1).map(|b| name(b).map(|s| s.to_string()).unwrap_or_else(|| format!("bit {b}"))).collect();
    let names = if parts.is_empty() { "-".to_string() } else { parts.join(" | ") };
    format!("0x{v:0digits$X} = {names}")
}

/// The decimals that show `x` exactly (at most 6): 0.001 -> 3, 0.25 -> 2.
pub fn decimals_of(x: f64) -> usize {
    let x = x.abs();
    for d in 0..MAX_DECIMALS {
        let s = x * 10f64.powi(d as i32);
        if (s - s.round()).abs() <= 1e-9 * s.max(1.0) {
            return d;
        }
    }
    MAX_DECIMALS
}

/// The decimals of a scaled value: those of the factor and of the offset.
pub fn decimals_for(factor: f64, offset: f64) -> usize {
    decimals_of(factor).max(decimals_of(offset))
}

/// `raw * factor + offset` with the decimals of the factor and the unit:
/// `12.029 V`. A float `raw` keeps its own digits (at most 6 decimals,
/// trailing zeros dropped).
pub fn scaled_text(raw: f64, factor: f64, offset: f64, unit: &str, float: bool) -> String {
    let v = raw * factor + offset;
    let mut t = if float {
        let s = format!("{v:.prec$}", prec = MAX_DECIMALS.max(decimals_for(factor, offset)));
        let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
        s
    } else {
        format!("{v:.prec$}", prec = decimals_for(factor, offset))
    };
    // No "-0.000".
    if t.starts_with('-') && t[1..].chars().all(|c| c == '0' || c == '.') {
        t.remove(0);
    }
    let unit = unit.trim();
    if !unit.is_empty() {
        t.push(' ');
        t.push_str(unit);
    }
    t
}

/// The number of an integer or float value.
fn number(dt: DataType, data: &[u8]) -> Option<(f64, bool)> {
    match types::decode(dt, data).ok()? {
        Value::Bool(b) => Some((b as u8 as f64, false)),
        Value::Int(i) => Some((i as f64, false)),
        Value::UInt(u) => Some((u as f64, false)),
        Value::F32(f) => Some((f as f64, true)),
        Value::F64(f) => Some((f, true)),
        _ => None,
    }
}

/// The text of an object value with its notes: the bit names (also the
/// built-in names of the error register 0x1001:00 when the notes have no
/// bit names of it), else the scaled value with its unit (numeric types),
/// else `None`: the caller shows its raw text as before. Bit names win over
/// scaling.
pub fn note_text(dt: Option<DataType>, index: u16, sub: u8, data: &[u8], note: Option<&ObjNote>) -> Option<String> {
    let error_reg = index == 0x1001 && sub == 0;
    let dt = dt.or(if error_reg && data.len() == 1 { Some(DataType::Unsigned8) } else { None });
    let own_bits = note.is_some_and(|n| n.has_bits());
    if own_bits || error_reg {
        if let Some(w) = bit_width(dt) {
            let n = (w / 8) as usize;
            if data.len() >= n {
                let v = types::le_u64(&data[..n]);
                return Some(match note.filter(|_| own_bits) {
                    Some(note) => bits_text(v, w, |b| note.bit_name(b)),
                    None => bits_text(v, w, |b| ERROR_REGISTER_BITS.get(b as usize).copied()),
                });
            }
        }
    }
    let note = note.filter(|n| n.has_scaling())?;
    let dt = dt?;
    if !(dt.is_integer() || dt.is_float()) {
        return None;
    }
    let (x, float) = number(dt, data)?;
    Some(scaled_text(x, note.factor, note.offset, &note.unit, float))
}

/// The bytes of a PDO field (`bits` long, raw value `raw`) as the object
/// value of type `dt` (a signed field shorter than its type is sign
/// extended).
pub fn pdo_bytes(dt: Option<DataType>, raw: u64, bits: u32) -> Vec<u8> {
    let n = dt.and_then(|d| d.size()).unwrap_or(bits.div_ceil(8) as usize).clamp(1, 8);
    let mut v = raw;
    if dt.is_some_and(|d| d.is_signed()) && bits > 0 && bits < 64 && (bits as usize) < n * 8 {
        let s = 64 - bits;
        v = (((raw << s) as i64) >> s) as u64;
    }
    v.to_le_bytes()[..n].to_vec()
}

/// The unit, factor and offset that the notes give a new signal of an
/// object (`None` without scaling).
pub fn signal_defaults(note: Option<&ObjNote>) -> Option<(f64, f64, String)> {
    let n = note.filter(|n| n.has_scaling())?;
    Some((n.factor, n.offset, n.unit.trim().to_string()))
}

/// The object of a PDO or SDO-poll signal: (node, index, sub).
pub fn signal_object(s: &SignalSource) -> Option<(u8, u16, u8)> {
    match s {
        SignalSource::Pdo { node, index, sub } | SignalSource::SdoPoll { node, index, sub, .. } => Some((*node, *index, *sub)),
        _ => None,
    }
}

/// Fill scale, offset and unit of a new signal from the defaults when the
/// user set none of them (scale 1, offset 0, no unit). True when changed.
pub fn apply_defaults(def: &mut SignalDef, defaults: Option<&(f64, f64, String)>) -> bool {
    let Some((f, o, u)) = defaults else { return false };
    if def.scale != 1.0 || def.offset != 0.0 || !def.unit.trim().is_empty() {
        return false;
    }
    def.scale = *f;
    def.offset = *o;
    def.unit = u.clone();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note_bits(bits: &[(u8, &str)]) -> ObjNote {
        ObjNote { bits: bits.iter().map(|(b, n)| (*b, n.to_string())).collect(), ..ObjNote::default() }
    }

    fn note_scale(factor: f64, offset: f64, unit: &str) -> ObjNote {
        ObjNote { factor, offset, unit: unit.to_string(), ..ObjNote::default() }
    }

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(name: &str) -> Tmp {
            let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
            let p = std::env::temp_dir().join(format!("canoxide_objnotes_{name}_{}_{nanos}", std::process::id()));
            std::fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn keys_and_file_names() {
        assert_eq!(object_key(0x2100, 0), "2100:00");
        assert_eq!(parse_key("2100:00"), Some((0x2100, 0)));
        assert_eq!(parse_key("0x6401:1a"), Some((0x6401, 0x1A)));
        assert_eq!(parse_key(" 1001 : 0 "), Some((0x1001, 0)));
        assert_eq!(parse_key("2100"), None);
        assert_eq!(parse_key("zz:00"), None);
        assert_eq!(parse_key("12345:00"), None);
        assert_eq!(notes_file_name("MyDevice.eds"), "MyDevice.notes.json");
        assert_eq!(notes_file_name("a.b.dcf"), "a.b.notes.json");
        assert_eq!(notes_file_name("plain"), "plain.notes.json");
        assert_eq!(notes_path(Path::new("x/eds/Dev.EDS")), Path::new("x/eds/Dev.notes.json"));
    }

    #[test]
    fn round_trip_keeps_unknown_fields() {
        let text = r#"{
  "version": 1,
  "comment": "kept",
  "objects": {
    "2100:00": { "bits": { "0": "ready", "7": "fault" }, "colour": "red" },
    "6401:01": { "factor": 0.001, "unit": "V" },
    "bad key": { "factor": 2 }
  }
}"#;
        let n = ObjNotes::parse(text).unwrap();
        assert_eq!(n.len(), 2);
        let a = n.get(0x2100, 0).unwrap();
        assert_eq!(a.bit_name(0), Some("ready"));
        assert_eq!(a.bit_name(7), Some("fault"));
        assert_eq!(a.bit_name(1), None);
        assert!(a.has_bits() && !a.has_scaling());
        let b = n.get(0x6401, 1).unwrap();
        assert_eq!((b.factor, b.offset, b.unit.as_str()), (0.001, 0.0, "V"));
        assert!(n.get(0x6401, 2).is_none(), "lookup of an object without notes");
        // Write and read again: the same notes and the unknown fields.
        let out = n.to_text();
        assert!(out.ends_with('\n') && !out.contains('\r'));
        assert!(out.contains("\"comment\": \"kept\""), "{out}");
        assert!(out.contains("\"colour\": \"red\""), "{out}");
        assert!(out.contains("\"bad key\""), "{out}");
        assert!(out.contains("\"version\": 1"), "{out}");
        let again = ObjNotes::parse(&out).unwrap();
        assert_eq!(again, n);
        // Files on disk.
        let t = Tmp::new("rt");
        let p = t.0.join("Dev.notes.json");
        assert_eq!(ObjNotes::load(&p).unwrap(), ObjNotes::default(), "a missing file gives no notes");
        n.save(&p).unwrap();
        assert_eq!(ObjNotes::load(&p).unwrap(), n);
        assert!(!t.0.join("Dev.notes.tmp").exists(), "temporary file renamed");
    }

    #[test]
    fn set_clear_and_defaults_written() {
        let mut n = ObjNotes::default();
        n.set(0x2000, 0, note_scale(0.1, -40.0, "degC"));
        n.set(0x2001, 0, ObjNote::default());
        assert_eq!(n.len(), 1, "an empty note is no entry");
        let t = n.to_text();
        assert!(t.contains("\"2000:00\"") && t.contains("\"offset\": -40") && t.contains("\"factor\": 0.1"), "{t}");
        assert!(!t.contains("2001:00"));
        // Defaults are not written.
        n.set(0x2002, 0, note_scale(1.0, 0.0, "mA"));
        let t = n.to_text();
        let i = t.find("2002:00").unwrap();
        assert!(!t[i..].contains("factor"), "{t}");
        assert!(n.remove(0x2000, 0));
        assert!(!n.remove(0x2000, 0));
        assert_eq!(n.len(), 1);
    }

    #[test]
    fn bad_files() {
        assert!(ObjNotes::parse("{ not json").is_err());
        assert!(ObjNotes::parse("[1, 2]").is_err());
        assert!(ObjNotes::parse(r#"{"objects": 3}"#).is_err());
        assert!(ObjNotes::parse(r#"{"objects": {"2000:00": {"factor": "x"}}}"#).is_err());
        assert!(ObjNotes::parse(r#"{"objects": {"2000:00": {"bits": {"99": "x"}}}}"#).is_err());
        assert!(ObjNotes::parse(r#"{"objects": {"2000:00": {"bits": {"1": 5}}}}"#).is_err());
        // An empty file object is fine.
        assert_eq!(ObjNotes::parse("{}").unwrap(), ObjNotes::default());
        let t = Tmp::new("bad");
        let p = t.0.join("X.notes.json");
        std::fs::write(&p, b"{ oops").unwrap();
        let e = ObjNotes::load(&p).unwrap_err();
        assert!(e.contains("X.notes.json"), "{e}");
        assert_eq!(std::fs::read(&p).unwrap(), b"{ oops", "the bad file is not touched");
    }

    #[test]
    fn bit_names() {
        let n = note_bits(&[(1, "ready"), (2, "overload"), (7, "fault")]);
        let u8t = Some(DataType::Unsigned8);
        assert_eq!(note_text(u8t, 0x2100, 0, &[0x86], Some(&n)).unwrap(), "0x86 = ready | overload | fault");
        // A set bit without a name.
        assert_eq!(note_text(u8t, 0x2100, 0, &[0x0A], Some(&n)).unwrap(), "0x0A = ready | bit 3");
        // Zero.
        assert_eq!(note_text(u8t, 0x2100, 0, &[0x00], Some(&n)).unwrap(), "0x00 = -");
        // 16 and 32 bits: the hex width follows the type.
        let n16 = note_bits(&[(0, "on"), (15, "top")]);
        assert_eq!(note_text(Some(DataType::Unsigned16), 0x2100, 0, &[0x01, 0x80], Some(&n16)).unwrap(), "0x8001 = on | top");
        assert_eq!(note_text(Some(DataType::Integer16), 0x2100, 0, &[0x01, 0x00], Some(&n16)).unwrap(), "0x0001 = on");
        let n32 = note_bits(&[(31, "last")]);
        assert_eq!(note_text(Some(DataType::Unsigned32), 0x2100, 0, &[0, 0, 0, 0x80], Some(&n32)).unwrap(), "0x80000000 = last");
        assert_eq!(note_text(Some(DataType::Unsigned32), 0x2100, 0, &[4, 0, 0, 0], Some(&n32)).unwrap(), "0x00000004 = bit 2");
        // No bit rows for types longer than 32 bits or not integer.
        assert_eq!(note_text(Some(DataType::Unsigned64), 0x2100, 0, &[1, 0, 0, 0, 0, 0, 0, 0], Some(&n)), None);
        assert_eq!(note_text(Some(DataType::Real32), 0x2100, 0, &[0, 0, 0x80, 0x3F], Some(&n)), None);
        assert_eq!(bit_width(Some(DataType::Boolean)), None);
        assert_eq!(bit_width(Some(DataType::Unsigned24)), Some(24));
        assert_eq!(bits_text(0x000001, 24, |_| None), "0x000001 = bit 0");
    }

    #[test]
    fn error_register_default() {
        let u8t = Some(DataType::Unsigned8);
        assert_eq!(note_text(u8t, 0x1001, 0, &[0x03], None).unwrap(), "0x03 = generic | current");
        assert_eq!(note_text(None, 0x1001, 0, &[0x81], None).unwrap(), "0x81 = generic | manufacturer");
        assert_eq!(note_text(u8t, 0x1001, 0, &[0x00], None).unwrap(), "0x00 = -");
        // Scaling notes of 0x1001 do not hide the built-in names.
        let s = note_scale(2.0, 0.0, "");
        assert_eq!(note_text(u8t, 0x1001, 0, &[0x10], Some(&s)).unwrap(), "0x10 = communication");
        // Own bit names win.
        let own = note_bits(&[(0, "any error")]);
        assert_eq!(note_text(u8t, 0x1001, 0, &[0x03], Some(&own)).unwrap(), "0x03 = any error | bit 1");
        // Only sub 0 of 0x1001.
        assert_eq!(note_text(u8t, 0x1001, 1, &[0x03], None), None);
    }

    #[test]
    fn scaling() {
        let v = note_scale(0.001, 0.0, "V");
        let u16t = Some(DataType::Unsigned16);
        assert_eq!(note_text(u16t, 0x6401, 1, &12029u16.to_le_bytes(), Some(&v)).unwrap(), "12.029 V");
        assert_eq!(note_text(u16t, 0x6401, 1, &12000u16.to_le_bytes(), Some(&v)).unwrap(), "12.000 V", "the digits of the factor");
        // Negative values.
        let i16t = Some(DataType::Integer16);
        assert_eq!(note_text(i16t, 0x6401, 1, &(-2500i16).to_le_bytes(), Some(&v)).unwrap(), "-2.500 V");
        assert_eq!(note_text(i16t, 0x6401, 1, &0i16.to_le_bytes(), Some(&note_scale(-0.5, 0.0, ""))).unwrap(), "0.0");
        // Factor with offset.
        let t = note_scale(0.1, -40.0, "degC");
        assert_eq!(note_text(i16t, 0x2000, 0, &250i16.to_le_bytes(), Some(&t)).unwrap(), "-15.0 degC");
        assert_eq!(note_text(i16t, 0x2000, 0, &(-100i16).to_le_bytes(), Some(&t)).unwrap(), "-50.0 degC");
        let o = note_scale(1.0, 0.25, "");
        assert_eq!(note_text(Some(DataType::Unsigned8), 0x2000, 0, &[3], Some(&o)).unwrap(), "3.25");
        // A unit alone, an integer factor.
        assert_eq!(note_text(u16t, 0x2000, 0, &1500u16.to_le_bytes(), Some(&note_scale(1.0, 0.0, "mA"))).unwrap(), "1500 mA");
        assert_eq!(note_text(u16t, 0x2000, 0, &7u16.to_le_bytes(), Some(&note_scale(10.0, 0.0, "rpm"))).unwrap(), "70 rpm");
        // Floats keep their digits.
        assert_eq!(note_text(Some(DataType::Real32), 0x2000, 0, &1.5f32.to_le_bytes(), Some(&note_scale(2.0, 0.0, "bar"))).unwrap(), "3 bar");
        assert_eq!(note_text(Some(DataType::Real32), 0x2000, 0, &0.125f32.to_le_bytes(), Some(&note_scale(1.0, 0.0, "s"))).unwrap(), "0.125 s");
        // Neither: the caller's text.
        assert_eq!(note_text(u16t, 0x2000, 0, &[1, 0], None), None);
        assert_eq!(note_text(u16t, 0x2000, 0, &[1, 0], Some(&ObjNote::default())), None);
        // Strings get no scaling.
        assert_eq!(note_text(Some(DataType::VisibleString), 0x2000, 0, b"ab", Some(&v)), None);
        // Too few bytes: no text.
        assert_eq!(note_text(u16t, 0x2000, 0, &[1], Some(&v)), None);
        // Bit names win over scaling.
        let both = ObjNote { factor: 2.0, ..note_bits(&[(0, "on")]) };
        assert_eq!(note_text(Some(DataType::Unsigned8), 0x2000, 0, &[1], Some(&both)).unwrap(), "0x01 = on");
    }

    #[test]
    fn digits_of_the_factor() {
        assert_eq!(decimals_of(1.0), 0);
        assert_eq!(decimals_of(10.0), 0);
        assert_eq!(decimals_of(0.1), 1);
        assert_eq!(decimals_of(0.25), 2);
        assert_eq!(decimals_of(0.001), 3);
        assert_eq!(decimals_of(-0.05), 2);
        assert_eq!(decimals_of(1.0 / 3.0), 6, "at most 6");
        assert_eq!(decimals_for(0.1, 0.25), 2);
        assert_eq!(scaled_text(-1.0, 0.0001, 0.0, "", false), "-0.0001");
        assert_eq!(scaled_text(0.0, 0.001, 0.0, " V ", false), "0.000 V");
    }

    #[test]
    fn pdo_field_bytes() {
        assert_eq!(pdo_bytes(Some(DataType::Unsigned16), 0x1234, 16), vec![0x34, 0x12]);
        assert_eq!(pdo_bytes(Some(DataType::Integer16), 0xFFFE, 16), vec![0xFE, 0xFF]);
        // A 12-bit signed field of an INTEGER16 object is sign extended.
        assert_eq!(pdo_bytes(Some(DataType::Integer16), 0xFFF, 12), vec![0xFF, 0xFF]);
        assert_eq!(pdo_bytes(None, 0x03, 8), vec![0x03]);
        assert_eq!(note_text(Some(DataType::Integer16), 0x2000, 0, &pdo_bytes(Some(DataType::Integer16), 0xFFF, 12), Some(&note_scale(0.5, 0.0, ""))).unwrap(), "-0.5");
    }

    #[test]
    fn defaults_for_a_new_signal() {
        let src = SignalSource::Pdo { node: 3, index: 0x6401, sub: 1 };
        assert_eq!(signal_object(&src), Some((3, 0x6401, 1)));
        assert_eq!(signal_object(&SignalSource::SdoPoll { node: 4, index: 0x2000, sub: 0, period_ms: 100, data_type: None }), Some((4, 0x2000, 0)));
        assert_eq!(signal_object(&SignalSource::Raw { cob_id: 0x181, extended: false, start_bit: 0, bits: 1, raw_kind: crate::signals::RawKind::Unsigned, big_endian: false }), None);
        let v = note_scale(0.001, 0.0, "V");
        let d = signal_defaults(Some(&v));
        assert_eq!(d, Some((0.001, 0.0, "V".to_string())));
        assert_eq!(signal_defaults(Some(&note_bits(&[(0, "x")]))), None, "bit names give no scaling");
        assert_eq!(signal_defaults(None), None);
        // A new signal without scale, offset and unit takes the defaults.
        let mut def = SignalDef::new("a", src.clone());
        assert!(apply_defaults(&mut def, d.as_ref()));
        assert_eq!((def.scale, def.offset, def.unit.as_str()), (0.001, 0.0, "V"));
        // A signal with a scale, an offset or a unit of its own keeps them.
        for mut own in [SignalDef { scale: 2.0, ..SignalDef::new("b", src.clone()) }, SignalDef { offset: 1.0, ..SignalDef::new("c", src.clone()) }, SignalDef { unit: "mV".into(), ..SignalDef::new("d", src.clone()) }] {
            let before = own.clone();
            assert!(!apply_defaults(&mut own, d.as_ref()));
            assert_eq!(own, before);
        }
        let mut plain = SignalDef::new("e", src);
        assert!(!apply_defaults(&mut plain, None));
    }
}
