//! Per-identifier statistics for the Messages view (one row per COB-ID):
//! count, newest data, smoothed period, per-byte change time / direction /
//! rate and per-bit toggle counts. Fed from the same frame stream as the
//! trace (also while a trace tab is paused); the memory is bounded by
//! `MAX_IDS`. The UI only draws from it.

use crate::can::{CanFrame, CanId, Dir};
use crate::canopen::decode::{Decoded, MsgClass};
use std::collections::HashMap;

/// Most identifiers kept; frames of further identifiers are counted in
/// `MsgStats::ignored` only.
pub const MAX_IDS: usize = 2048;
/// A byte that changed in at least this share of the compared frames is
/// "noisy" (for example a counter).
pub const NOISY_RATE: f32 = 0.9;
/// A byte is judged noisy only after this many compared frames.
pub const NOISY_MIN_FRAMES: u64 = 10;
/// Weight of a new interval in the smoothed period.
const PERIOD_ALPHA: f64 = 0.2;

/// The identifier of a row: an 11-bit and a 29-bit frame with the same
/// number are different rows (the shared `CanId`; standard rows sort
/// before extended rows).
pub type MsgKey = CanId;

/// The direction of the last change of a byte value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ByteStat {
    /// Time stamp of the frame with the last change.
    pub last_change_us: Option<u64>,
    pub dir: Option<Change>,
    /// Frames in which this byte changed since the last reset.
    pub changes: u64,
}

#[derive(Clone, Debug)]
pub struct MsgEntry {
    pub key: MsgKey,
    pub class: MsgClass,
    pub node: Option<u8>,
    /// Type label of the decoder ("TPDO1", "SDO resp", "HB", ...).
    pub label: String,
    /// Frames since the last reset.
    pub count: u64,
    pub rtr: bool,
    pub dlc: u8,
    /// Data of the newest frame (bytes past the DLC are zero).
    pub data: [u8; 8],
    pub dir: Dir,
    pub last_us: u64,
    /// Smoothed interval between frames in microseconds.
    pub period_us: Option<f64>,
    pub bytes: [ByteStat; 8],
    /// Time stamp of the frame with the last change of bit `k` (byte
    /// `k / 8`, bit `k % 8`): the change flash of the bit view. Set per
    /// frame, so a 0 -> 1 -> 0 between two repaints is kept.
    pub bit_change_us: [Option<u64>; 64],
    /// Toggles of bit `k` (byte `k / 8`, bit `k % 8`) since the last reset.
    pub bit_toggles: [u32; 64],
    /// Frames that were compared with a previous frame since the last
    /// reset (the base of the change and toggle rates).
    pub compared: u64,
    /// Lower-case text for the filter (COB-ID hex, type, node).
    search: String,
}

impl MsgEntry {
    fn new(f: &CanFrame, d: &Decoded) -> MsgEntry {
        let node = d.node.map(|n| format!(" node {n}")).unwrap_or_default();
        let search = format!("{} {:x} 0x{:x} {}{node}", CanId::of(f), f.id, f.id, d.label).to_lowercase();
        MsgEntry {
            key: MsgKey::of(f),
            class: d.class,
            node: d.node,
            label: d.label.clone(),
            count: 1,
            rtr: f.rtr,
            dlc: f.dlc,
            data: payload8(f),
            dir: f.dir,
            last_us: f.timestamp_us,
            period_us: None,
            bytes: [ByteStat::default(); 8],
            bit_change_us: [None; 64],
            bit_toggles: [0; 64],
            compared: 0,
            search,
        }
    }

    fn update(&mut self, f: &CanFrame, d: &Decoded) {
        let dt = f.timestamp_us.saturating_sub(self.last_us);
        if self.count > 0 && dt > 0 {
            let dt = dt as f64;
            self.period_us = Some(match self.period_us {
                None => dt,
                Some(p) => p + PERIOD_ALPHA * (dt - p),
            });
        }
        let new = payload8(f);
        if self.count > 0 && !f.rtr && !self.rtr {
            let n = (self.dlc.min(8)).min(f.dlc.min(8)) as usize;
            for i in 0..n {
                let (a, b) = (self.data[i], new[i]);
                if a == b {
                    continue;
                }
                let s = &mut self.bytes[i];
                s.last_change_us = Some(f.timestamp_us);
                s.dir = Some(if b > a { Change::Up } else { Change::Down });
                s.changes += 1;
                let mut x = a ^ b;
                while x != 0 {
                    let bit = x.trailing_zeros() as usize;
                    let t = &mut self.bit_toggles[i * 8 + bit];
                    *t = t.saturating_add(1);
                    self.bit_change_us[i * 8 + bit] = Some(f.timestamp_us);
                    x &= x - 1;
                }
            }
            self.compared += 1;
        }
        // The decoder may know more now (a PDO configuration was read).
        if self.class != d.class || self.node != d.node || self.label != d.label {
            self.class = d.class;
            self.node = d.node;
            self.label = d.label.clone();
        }
        self.count += 1;
        self.rtr = f.rtr;
        self.dlc = f.dlc;
        self.data = new;
        self.dir = f.dir;
        self.last_us = f.timestamp_us;
    }

    /// The share of compared frames in which byte `i` changed.
    pub fn change_rate(&self, i: usize) -> f32 {
        if self.compared == 0 || i >= 8 {
            0.0
        } else {
            self.bytes[i].changes as f32 / self.compared as f32
        }
    }

    /// The share of compared frames in which bit `k` (0..64) toggled.
    pub fn toggle_rate(&self, k: usize) -> f32 {
        if self.compared == 0 || k >= 64 {
            0.0
        } else {
            self.bit_toggles[k] as f32 / self.compared as f32
        }
    }

    /// Byte `i` changes in nearly every frame (see `NOISY_RATE`).
    pub fn is_noisy(&self, i: usize) -> bool {
        self.compared >= NOISY_MIN_FRAMES && self.change_rate(i) >= NOISY_RATE
    }

    /// The bit value of bit `k` of the newest data.
    pub fn bit(&self, k: usize) -> bool {
        k < 64 && self.data[k / 8] >> (k % 8) & 1 == 1
    }

    /// The filter text (already lower case) matches this row.
    pub fn matches(&self, filter_lower: &str) -> bool {
        filter_lower.is_empty() || self.search.contains(filter_lower)
    }

    /// Zero the statistics; the newest data stays shown.
    fn reset_stats(&mut self) {
        self.count = 0;
        self.period_us = None;
        self.bytes = [ByteStat::default(); 8];
        self.bit_change_us = [None; 64];
        self.bit_toggles = [0; 64];
        self.compared = 0;
    }

    /// The change flash of bit `k` at the time `now_us` (see
    /// [`flash_strength`]).
    pub fn bit_flash(&self, k: usize, now_us: u64) -> f32 {
        if k >= 64 {
            return 0.0;
        }
        flash_strength(self.bit_change_us[k], now_us)
    }

    /// The change flash of byte `i`: that of its last changed bit.
    pub fn byte_flash(&self, i: usize, now_us: u64) -> f32 {
        (0..8).map(|b| self.bit_flash(i * 8 + b, now_us)).fold(0.0, f32::max)
    }
}

/// The change flash of the bit view holds at full strength this long after
/// the last change of a bit ...
pub const FLASH_HOLD_US: u64 = 1_000_000;
/// ... and then fades out over this time.
pub const FLASH_FADE_US: u64 = 1_000_000;

/// The strength (1 = full, 0 = none) of the change flash of a bit that
/// changed at `change_us`, at the time `now_us`: full for
/// [`FLASH_HOLD_US`], then a linear fade over [`FLASH_FADE_US`].
pub fn flash_strength(change_us: Option<u64>, now_us: u64) -> f32 {
    let Some(c) = change_us else { return 0.0 };
    let age = now_us.saturating_sub(c);
    if age <= FLASH_HOLD_US {
        1.0
    } else {
        (1.0 - (age - FLASH_HOLD_US) as f64 / FLASH_FADE_US as f64).clamp(0.0, 1.0) as f32
    }
}

fn payload8(f: &CanFrame) -> [u8; 8] {
    let mut d = [0u8; 8];
    let p = f.payload();
    d[..p.len()].copy_from_slice(p);
    d
}

/// The statistics of all identifiers.
#[derive(Clone, Debug, Default)]
pub struct MsgStats {
    map: HashMap<MsgKey, MsgEntry>,
    /// Frames of identifiers past `MAX_IDS` since the last reset.
    ignored: u64,
    /// The newest time stamp seen.
    latest_us: u64,
    /// Bumped on each change (a frame or a reset), so that a view can tell
    /// that it must sort again.
    generation: u64,
}

impl MsgStats {
    pub fn new() -> MsgStats {
        MsgStats::default()
    }

    /// Count one frame with its decoding (the trace's decoding of it).
    pub fn on_frame(&mut self, f: &CanFrame, d: &Decoded) {
        self.latest_us = self.latest_us.max(f.timestamp_us);
        self.generation = self.generation.wrapping_add(1);
        let key = MsgKey::of(f);
        if let Some(e) = self.map.get_mut(&key) {
            e.update(f, d);
        } else if self.map.len() < MAX_IDS {
            self.map.insert(key, MsgEntry::new(f, d));
        } else {
            self.ignored += 1;
        }
    }

    /// Forget every identifier (reset all, and on connect).
    pub fn reset(&mut self) {
        self.map.clear();
        self.ignored = 0;
        self.latest_us = 0;
        self.generation = self.generation.wrapping_add(1);
    }

    /// Zero the statistics of one identifier (its newest data stays).
    pub fn reset_id(&mut self, key: MsgKey) {
        if let Some(e) = self.map.get_mut(&key) {
            e.reset_stats();
            self.generation = self.generation.wrapping_add(1);
        }
    }

    pub fn get(&self, key: MsgKey) -> Option<&MsgEntry> {
        self.map.get(&key)
    }

    pub fn entries(&self) -> impl Iterator<Item = &MsgEntry> {
        self.map.values()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn ignored(&self) -> u64 {
        self.ignored
    }

    pub fn latest_us(&self) -> u64 {
        self.latest_us
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// After a node scan: remove the SDO request rows (0x600 + node) of the
    /// scanned nodes `nodes` that did not answer (`answered` false), when
    /// the row holds nothing but the scan's own frame: one sent frame, the
    /// upload request of 0x1000:00. Returns the number of rows removed.
    pub fn remove_scan_rows(&mut self, nodes: std::ops::RangeInclusive<u8>, answered: impl Fn(u8) -> bool) -> usize {
        let mut n = 0;
        for node in nodes {
            if !(1..=127).contains(&node) || answered(node) {
                continue;
            }
            let key = MsgKey::std(0x600 + u32::from(node));
            if self.map.get(&key).is_some_and(is_scan_request_only) {
                self.map.remove(&key);
                n += 1;
            }
        }
        if n > 0 {
            self.generation = self.generation.wrapping_add(1);
        }
        n
    }
}

/// The SDO upload request of 0x1000:00 that the node scan sends.
pub const SCAN_REQUEST: [u8; 8] = [0x40, 0x00, 0x10, 0x00, 0, 0, 0, 0];

/// A row that holds only one sent frame, the scan request.
fn is_scan_request_only(e: &MsgEntry) -> bool {
    e.count == 1 && e.dir == Dir::Tx && !e.rtr && e.dlc == 8 && e.data == SCAN_REQUEST && e.class == MsgClass::SdoReq
}

/// One term of the Messages filter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilterTerm {
    /// `=701`: this identifier only (the text form of a CAN ID field: 8
    /// digits or a trailing `x` is a 29-bit ID).
    Exact(CanId),
    /// `700-77F`: identifiers in this range, both ends included (11-bit and
    /// 29-bit).
    Range(u32, u32),
    /// Any other term: a part of the row text (lower case).
    Text(String),
    /// A term that looks like `=` or a range but does not parse: matches
    /// nothing.
    Bad(String),
}

/// The Messages filter: the terms of the text (a row must match each one)
/// and the message type (`None`: all).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MsgFilter {
    pub terms: Vec<FilterTerm>,
    pub class: Option<MsgClass>,
}

/// A hex number of a range end (optional `0x`), at most 29 bits.
fn hex_id(s: &str) -> Option<u32> {
    let t = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
    if t.is_empty() || t.len() > 8 || !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(t, 16).ok().filter(|v| *v <= CanId::MAX_EXT)
}

/// The text before the first `-` is a hex number (with an optional `0x`):
/// the term is meant as a range.
fn looks_like_range(t: &str) -> bool {
    match t.split_once('-') {
        Some((a, _)) => {
            let a = a.strip_prefix("0x").or_else(|| a.strip_prefix("0X")).unwrap_or(a);
            !a.is_empty() && a.chars().all(|c| c.is_ascii_hexdigit())
        }
        None => false,
    }
}

impl FilterTerm {
    pub fn parse(t: &str) -> FilterTerm {
        if let Some(rest) = t.strip_prefix('=') {
            return match CanId::parse(rest) {
                Ok(id) if !rest.trim().is_empty() => FilterTerm::Exact(id),
                _ => FilterTerm::Bad(t.to_string()),
            };
        }
        if looks_like_range(t) {
            let (a, b) = t.split_once('-').unwrap_or((t, ""));
            return match (hex_id(a), hex_id(b)) {
                (Some(x), Some(y)) => FilterTerm::Range(x.min(y), x.max(y)),
                _ => FilterTerm::Bad(t.to_string()),
            };
        }
        FilterTerm::Text(t.to_lowercase())
    }

    pub fn matches(&self, e: &MsgEntry) -> bool {
        match self {
            FilterTerm::Exact(id) => e.key == *id,
            FilterTerm::Range(a, b) => (*a..=*b).contains(&e.key.id),
            FilterTerm::Text(s) => e.search.contains(s.as_str()),
            FilterTerm::Bad(_) => false,
        }
    }
}

impl MsgFilter {
    /// The filter of the text `text` (split at spaces) and the type `class`.
    pub fn parse(text: &str, class: Option<MsgClass>) -> MsgFilter {
        MsgFilter { terms: text.split_whitespace().map(FilterTerm::parse).collect(), class }
    }

    /// The bad terms (shown in the error colour).
    pub fn bad_terms(&self) -> Vec<&str> {
        self.terms.iter().filter_map(|t| if let FilterTerm::Bad(s) = t { Some(s.as_str()) } else { None }).collect()
    }

    pub fn matches(&self, e: &MsgEntry) -> bool {
        self.class.is_none_or(|c| e.class == c) && self.terms.iter().all(|t| t.matches(e))
    }
}

/// The strength (1 = full, 0 = none) of the change tint of a byte that
/// changed at `change_us`, at the time `now_us`, with the fade time
/// `fade_us`.
pub fn tint_strength(change_us: Option<u64>, now_us: u64, fade_us: u64) -> f32 {
    match change_us {
        Some(c) if fade_us > 0 => {
            let age = now_us.saturating_sub(c) as f64;
            (1.0 - age / fade_us as f64).clamp(0.0, 1.0) as f32
        }
        _ => 0.0,
    }
}

#[cfg(test)]
mod filter_tests {
    use super::*;
    use crate::canopen::decode::{decode, DecodeContext};

    fn feed(s: &mut MsgStats, f: CanFrame) {
        let d = decode(&f, &DecodeContext::default());
        s.on_frame(&f, &d);
    }

    fn rx(id: u32, data: &[u8]) -> CanFrame {
        let mut f = CanFrame::new(id, data);
        f.dir = Dir::Rx;
        f
    }

    fn ext(id: u32) -> CanFrame {
        let mut f = rx(id, &[1, 2]);
        f.extended = true;
        f
    }

    fn stats() -> MsgStats {
        let mut s = MsgStats::new();
        for id in [0x181, 0x701, 0x702, 0x77F, 0x780, 0x601, 0x581] {
            feed(&mut s, rx(id, &[0]));
        }
        feed(&mut s, ext(0x18FE_F100));
        feed(&mut s, ext(0x701));
        s
    }

    fn keys(s: &MsgStats, text: &str, class: Option<MsgClass>) -> Vec<String> {
        let f = MsgFilter::parse(text, class);
        let mut v: Vec<MsgKey> = s.entries().filter(|e| f.matches(e)).map(|e| e.key).collect();
        v.sort_unstable();
        v.into_iter().map(|k| k.to_string()).collect()
    }

    #[test]
    fn term_parse() {
        assert_eq!(FilterTerm::parse("=701"), FilterTerm::Exact(CanId::std(0x701)));
        assert_eq!(FilterTerm::parse("=0x701"), FilterTerm::Exact(CanId::std(0x701)));
        assert_eq!(FilterTerm::parse("=18FEF100"), FilterTerm::Exact(CanId::ext(0x18FE_F100)));
        assert_eq!(FilterTerm::parse("=701x"), FilterTerm::Exact(CanId::ext(0x701)));
        assert_eq!(FilterTerm::parse("700-77F"), FilterTerm::Range(0x700, 0x77F));
        assert_eq!(FilterTerm::parse("0x700-0x77f"), FilterTerm::Range(0x700, 0x77F));
        assert_eq!(FilterTerm::parse("77F-700"), FilterTerm::Range(0x700, 0x77F), "the ends in either order");
        assert_eq!(FilterTerm::parse("18FE0000-18FEFFFF"), FilterTerm::Range(0x18FE_0000, 0x18FE_FFFF));
        assert_eq!(FilterTerm::parse("SDO"), FilterTerm::Text("sdo".into()));
        assert_eq!(FilterTerm::parse("node"), FilterTerm::Text("node".into()));
        assert_eq!(FilterTerm::parse("-5"), FilterTerm::Text("-5".into()));
        for bad in ["=", "=70G", "=123456789", "=20000000", "700-", "700-7G", "700-77F-7FF", "1-20000000"] {
            assert_eq!(FilterTerm::parse(bad), FilterTerm::Bad(bad.into()), "{bad}");
        }
    }

    #[test]
    fn filter_rows() {
        let s = stats();
        assert_eq!(keys(&s, "", None).len(), 9);
        assert_eq!(keys(&s, "=701", None), ["701"], "exact: only 0x701 (11 bit)");
        assert_eq!(keys(&s, "=701x", None), ["00000701"]);
        assert_eq!(keys(&s, "=18FEF100", None), ["18FEF100"]);
        assert_eq!(keys(&s, "700-77F", None), ["701", "702", "77F", "00000701"], "range: both ends, 11 and 29 bit");
        assert_eq!(keys(&s, "18FE0000-18FEFFFF", None), ["18FEF100"]);
        // Every term must match.
        assert_eq!(keys(&s, "700-77F 702", None), ["702"]);
        assert_eq!(keys(&s, "  =701   701 ", None), ["701"]);
        // A substring term as before.
        assert_eq!(keys(&s, "18fe", None), ["18FEF100"]);
        // A bad term matches nothing and is reported.
        assert!(keys(&s, "700-7G", None).is_empty());
        assert!(keys(&s, "=701 =zz", None).is_empty());
        assert_eq!(MsgFilter::parse("181 =zz 700-", None).bad_terms(), ["=zz", "700-"]);
        assert!(MsgFilter::parse("181 =701 700-77F", None).bad_terms().is_empty());
    }

    #[test]
    fn filter_type() {
        let s = stats();
        assert_eq!(keys(&s, "", Some(MsgClass::Heartbeat)), ["701", "702", "77F"]);
        assert_eq!(keys(&s, "", Some(MsgClass::SdoReq)), ["601"]);
        assert_eq!(keys(&s, "", Some(MsgClass::SdoResp)), ["581"]);
        assert_eq!(keys(&s, "700-701", Some(MsgClass::Heartbeat)), ["701"], "type and text together");
        assert!(keys(&s, "=181", Some(MsgClass::Heartbeat)).is_empty());
        assert_eq!(keys(&s, "=181", Some(MsgClass::Tpdo)), ["181"]);
    }

    #[test]
    fn scan_rows() {
        let mut s = MsgStats::new();
        // Nodes 1..=6 scanned. 1: answered. 2: no answer (only the request).
        // 3: no answer, but the user sent a second request to it. 4: no
        // answer, the row is another request (not the scan's). 5: no
        // answer, the row has a received frame (another master).
        // 6: no answer, the row count was reset. 7: not in the range.
        for n in 1..=7u32 {
            let req = CanFrame::new(0x600 + n, &SCAN_REQUEST);
            match n {
                4 => feed(&mut s, CanFrame::new(0x604, &[0x40, 0x18, 0x10, 1, 0, 0, 0, 0])),
                5 => feed(&mut s, rx(0x605, &SCAN_REQUEST)),
                _ => feed(&mut s, req),
            }
        }
        feed(&mut s, CanFrame::new(0x603, &SCAN_REQUEST));
        feed(&mut s, rx(0x581, &[0x43, 0, 0x10, 0, 0x91, 1, 3, 0]));
        s.reset_id(MsgKey::std(0x606));
        let gen = s.generation();
        let removed = s.remove_scan_rows(1..=6, |n| n == 1);
        assert_eq!(removed, 1);
        assert!(s.generation() != gen, "the view sorts again");
        assert!(s.get(MsgKey::std(0x602)).is_none(), "the silent node's scan row is gone");
        for k in [0x601, 0x603, 0x604, 0x605, 0x606, 0x607, 0x581] {
            assert!(s.get(MsgKey::std(k)).is_some(), "row {k:X} stays");
        }
        // Again: nothing more to remove, the generation stays.
        let gen = s.generation();
        assert_eq!(s.remove_scan_rows(1..=127, |n| n == 1), 1, "now node 7 is in the range");
        assert!(s.get(MsgKey::std(0x607)).is_none());
        let gen2 = s.generation();
        assert!(gen2 != gen);
        assert_eq!(s.remove_scan_rows(1..=127, |n| n == 1), 0);
        assert_eq!(s.generation(), gen2);
    }
}
