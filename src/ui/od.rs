//! Object dictionary tab: EDS table with Read / Write per entry, Read all,
//! and a manual SDO box that works without an EDS (with the transfer mode,
//! upload to a file, download from a file, progress and cancel). In the
//! box a new Index or Sub of an EDS object sets its type, Enter reads
//! (Index, Sub) or writes (Value), and Recent lists the last writes.
//!
//! The Value column shows the newest value of an object from an SDO read
//! or write, or from a PDO of the node whose mapping is known (tagged
//! "PDO"; whichever is newer). Values with object notes (scaling, unit, bit
//! names; `crate::objnotes`) show the notes text, the raw value on hover.
//! "Scaling and bits..." edits the notes of an object; "Read all objects"
//! reads every readable object once, one SDO after the other.

use super::{theme, App};
use crate::bus::BusCommand;
use crate::can::CanId;
use crate::canopen::decode::MappedObject;
use crate::canopen::pdo::extract_bits;
use crate::canopen::sdo::{SdoOutcome, SdoRequest, TransferMode};
use crate::canopen::types::{check_limits, format_value, parse_int, parse_text, type_name, DataType, DisplayMode};
use crate::eds::{eval_int, ObjectDictionary, ObjectType, OdEntry};
use crate::objnotes::{self, ObjNote, ObjNotes};
use crate::signals::{NoteDefaults, RawKind, SignalDef, SignalSource};
use eframe::egui;
use egui_extras::{Column, TableBuilder};
use egui_phosphor::regular as icon;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

pub(crate) enum Pending {
    Row { index: u16, sub: u8, write: Option<Vec<u8>> },
    Manual { write: bool },
    /// Upload into this file.
    ToFile(PathBuf),
    /// Download of a file (its size).
    FromFile(usize),
}

enum RowValue {
    Value(Vec<u8>),
    Error(String),
    Busy,
}

/// The object notes of one EDS file of the library, as loaded.
#[derive(Clone, Default)]
pub(crate) struct NotesEntry {
    pub notes: Arc<ObjNotes>,
    /// The notes file did not parse (it is ignored, and kept as it is
    /// until the user saves notes).
    pub error: Option<String>,
}

/// The "Scaling and bits" dialog of one object.
pub(crate) struct NotesDraft {
    /// The EDS file name in the library.
    file: String,
    node: u8,
    index: u16,
    sub: u8,
    factor: String,
    offset: String,
    unit: String,
    /// One name per bit (empty without bit rows).
    bits: Vec<String>,
    error: Option<String>,
}

/// "Read all objects": the objects to read, one SDO after the other.
pub(crate) struct ReadJob {
    node: u8,
    items: Vec<(u16, u8)>,
    /// The next item to send.
    next: usize,
    /// The tag of the read in flight.
    tag: Option<u64>,
    errors: usize,
}

/// The newest value of an object from a PDO frame.
struct PdoValue {
    bytes: Vec<u8>,
    /// Time stamp of the frame (the clock of the frames).
    at_us: u64,
    label: String,
    cob_id: u32,
}

pub(crate) struct OdView {
    filter: String,
    expanded: HashSet<u16>,
    selected: Option<u16>,
    /// The values from SDO reads and writes, with the frame time stamp
    /// (`MsgStats::latest_us`) at the time they were set: a PDO frame with
    /// a later time stamp shows instead.
    values: HashMap<(u16, u8), (RowValue, u64)>,
    edits: HashMap<(u16, u8), String>,
    pub(crate) pending: HashMap<u64, Pending>,
    m_index: String,
    m_sub: String,
    pub(crate) m_type: Option<DataType>,
    m_value: String,
    m_result: String,
    m_error: bool,
    m_data: Option<Vec<u8>>,
    /// The last writes of the manual SDO box in this run (not saved).
    pub(crate) recent: RecentWrites,
    /// The width the table had last frame, and a reset of the column
    /// widths for the next frame (the view got narrower than the columns).
    table_avail: Option<f32>,
    reset_cols: bool,
    /// The open "Scaling and bits" dialog.
    pub(crate) notes_dlg: Option<NotesDraft>,
    /// The running "Read all objects".
    pub(crate) read_job: Option<ReadJob>,
    /// The read in flight of a stopped "Read all objects": it fills its row
    /// but leaves the status line alone.
    quiet_tag: Option<u64>,
}

impl Default for OdView {
    fn default() -> Self {
        OdView {
            filter: String::new(),
            expanded: HashSet::new(),
            selected: None,
            values: HashMap::new(),
            edits: HashMap::new(),
            pending: HashMap::new(),
            m_index: "1000".to_string(),
            m_sub: "0".to_string(),
            m_type: Some(DataType::Unsigned32),
            m_value: String::new(),
            m_result: String::new(),
            m_error: false,
            m_data: None,
            recent: RecentWrites::default(),
            table_avail: None,
            reset_cols: false,
            notes_dlg: None,
            read_job: None,
            quiet_tag: None,
        }
    }
}

impl OdView {
    /// Forget the read values (another device or node); a running "Read
    /// all objects" stops.
    pub(crate) fn reset_values(&mut self) {
        self.values.clear();
        self.edits.clear();
        self.read_job = None;
        self.notes_dlg = None;
    }

    /// The Messages statistics started again (connect, replay seek): the
    /// frame clock may start again too, so the SDO values lose their time
    /// stamps (any PDO frame after this is newer).
    pub(crate) fn on_msgs_reset(&mut self) {
        for (_, at) in self.values.values_mut() {
            *at = 0;
        }
    }

    /// (done, total) of the running "Read all objects" (tests).
    #[cfg(test)]
    pub(crate) fn read_job_progress(&self) -> Option<(usize, usize)> {
        self.read_job.as_ref().map(|j| (j.next.saturating_sub(usize::from(j.tag.is_some())), j.items.len()))
    }
}

/// The objects that "Read all objects" reads, in index and sub order:
/// every readable entry; write-only entries and DOMAIN objects or entries
/// are left out.
pub(crate) fn read_all_items(od: &ObjectDictionary) -> Vec<(u16, u8)> {
    let mut v = Vec::new();
    for (&index, o) in &od.objects {
        if o.object_type == ObjectType::Domain {
            continue;
        }
        for e in o.subs.values() {
            if e.access.readable() && e.data_type != DataType::Domain.code() {
                v.push((index, e.sub));
            }
        }
    }
    v
}

/// The text of an object value: the notes text (bit names, scaling) with
/// the raw value as the second item, else the raw value in the display
/// mode and `None`.
fn value_texts(dt: Option<DataType>, index: u16, sub: u8, data: &[u8], mode: DisplayMode, note: Option<&ObjNote>) -> (String, Option<String>) {
    let raw = format_value(dt, data, mode);
    match objnotes::note_text(dt, index, sub, data, note) {
        Some(t) => (t, Some(raw)),
        None => (raw, None),
    }
}

/// "350 ms", "2.4 s", "3 min".
fn age_text(us: u64) -> String {
    if us < 1_000_000 {
        format!("{} ms", us / 1000)
    } else if us < 60_000_000 {
        format!("{:.1} s", us as f64 / 1e6)
    } else {
        format!("{} min", us / 60_000_000)
    }
}

/// The newest PDO value of an object: the mapped field of the newest frame
/// of each PDO that carries it (`msgs` keeps the last frame per COB-ID).
fn pdo_value(srcs: &[MappedObject], msgs: &crate::msgstats::MsgStats, dt: Option<DataType>) -> Option<PdoValue> {
    let mut best: Option<PdoValue> = None;
    for m in srcs {
        let Some(e) = msgs.get(CanId::new(m.cob_id, false)) else { continue };
        if e.rtr {
            continue;
        }
        let data = &e.data[..(e.dlc.min(8) as usize)];
        let Some(raw) = extract_bits(data, m.offset, m.bits) else { continue };
        if best.as_ref().is_some_and(|b| b.at_us >= e.last_us) {
            continue;
        }
        best = Some(PdoValue { bytes: objnotes::pdo_bytes(dt, raw, m.bits), at_us: e.last_us, label: m.label.clone(), cob_id: m.cob_id });
    }
    best
}

/// A number of the notes dialog ("" = `empty`; a comma is a decimal point).
fn parse_num(t: &str, empty: f64, what: &str) -> Result<f64, String> {
    let t = t.trim().replace(',', ".");
    if t.is_empty() {
        return Ok(empty);
    }
    t.parse::<f64>().ok().filter(|x| x.is_finite()).ok_or_else(|| format!("{what}: not a number"))
}

/// A number for a text field: "1", "0.001", "-40".
fn num_text(x: f64) -> String {
    format!("{x}")
}

/// Most entries of the Recent list.
pub(crate) const RECENT_MAX: usize = 10;

/// A write of the manual SDO box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecentWrite {
    pub node: u8,
    pub index: u16,
    pub sub: u8,
    /// `None`: raw bytes.
    pub dtype: Option<DataType>,
    pub value: String,
}

impl RecentWrite {
    /// "0x2001:00 = 12000 (UNSIGNED16)".
    pub(crate) fn text(&self) -> String {
        let t = self.dtype.map_or("raw bytes", |t| t.name());
        format!("0x{:04X}:{:02X} = {} ({t})", self.index, self.sub, self.value)
    }
}

/// The last distinct writes, newest first, at most `RECENT_MAX`.
#[derive(Clone, Debug, Default)]
pub(crate) struct RecentWrites {
    items: Vec<RecentWrite>,
}

impl RecentWrites {
    /// Add a write; the same write again moves to the top.
    pub(crate) fn push(&mut self, w: RecentWrite) {
        self.items.retain(|x| *x != w);
        self.items.insert(0, w);
        self.items.truncate(RECENT_MAX);
    }

    pub(crate) fn items(&self) -> &[RecentWrite] {
        &self.items
    }
}

/// The longest object name shown beside the Manual SDO fields (the hover
/// shows the whole name).
const NAME_CHARS: usize = 32;

/// A name cut to `max` characters with "..." at the end.
fn short_name(name: &str, max: usize) -> String {
    if name.chars().count() <= max {
        name.to_string()
    } else {
        let mut s: String = name.chars().take(max.saturating_sub(3)).collect();
        s.push_str("...");
        s
    }
}

#[derive(Clone, Copy)]
enum RowRef {
    /// Header row of an ARRAY / RECORD.
    Object(u16),
    Entry(u16, u8),
}

fn matches(od: &ObjectDictionary, index: u16, f: &str) -> bool {
    if f.is_empty() {
        return true;
    }
    let o = &od.objects[&index];
    format!("{index:04x}").contains(f)
        || format!("0x{index:04x}").contains(f)
        || o.name.to_lowercase().contains(f)
        || o.subs.values().any(|e| e.name.to_lowercase().contains(f))
}

/// Parse "0x1018", "1018" (hex) for an index.
fn parse_index(s: &str) -> Option<u16> {
    let t = s.trim();
    let t = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    u16::from_str_radix(t, 16).ok()
}

fn parse_sub(s: &str) -> Option<u8> {
    parse_int(s.trim(), false).and_then(|v| u8::try_from(v).ok())
}

/// A limit text with `$NODEID` evaluated; other texts stay as they are.
fn limit_text(t: Option<&str>, node: u8) -> Option<String> {
    let t = t?;
    if t.to_ascii_uppercase().contains("$NODEID") {
        eval_int(t, node).map(|v| v.to_string())
    } else {
        Some(t.to_string())
    }
}

/// Text from the user to bytes, checked against type and limits.
fn entry_bytes(e: &OdEntry, text: &str, node: u8) -> Result<Vec<u8>, String> {
    let dt = e.dtype().unwrap_or(DataType::OctetString);
    let b = parse_text(dt, text, false).map_err(|x| x.to_string())?;
    let lo = limit_text(e.low.as_deref(), node);
    let hi = limit_text(e.high.as_deref(), node);
    check_limits(dt, &b, lo.as_deref(), hi.as_deref()).map_err(|x| x.to_string())?;
    Ok(b)
}

impl App {
    /// Set the SDO value of a row, stamped with the newest frame time.
    fn set_row(&mut self, index: u16, sub: u8, v: RowValue) {
        let at = self.msgs.latest_us();
        self.od.values.insert((index, sub), (v, at));
    }

    pub(crate) fn on_sdo_done(&mut self, tag: u64, o: SdoOutcome) {
        let Some(p) = self.od.pending.remove(&tag) else { return };
        let what = format!("node {} 0x{:04X}:{:02X}", o.node, o.index, o.sub);
        let job_read = self.od.read_job.as_ref().is_some_and(|j| j.tag == Some(tag));
        let quiet = self.od.quiet_tag == Some(tag);
        if quiet {
            self.od.quiet_tag = None;
        }
        let status_before = (self.status.clone(), self.status_error);
        match p {
            Pending::Row { index, sub, write } => match o.result {
                Ok(d) => {
                    let v = write.clone().unwrap_or(d);
                    self.set_row(index, sub, RowValue::Value(v));
                    let verb = if write.is_some() { "Written" } else { "Read" };
                    self.set_status(format!("{verb} {what}"), false);
                }
                Err(e) => {
                    let verb = if write.is_some() { "Write" } else { "Read" };
                    self.set_row(index, sub, RowValue::Error(e.to_string()));
                    if job_read {
                        if let Some(j) = self.od.read_job.as_mut() {
                            j.errors += 1;
                        }
                    }
                    self.set_status(format!("{verb} {what}: {e}"), true);
                }
            },
            Pending::Manual { write } => match o.result {
                Ok(d) => {
                    self.od.m_error = false;
                    if write {
                        self.od.m_result = format!("Written {what}");
                        self.od.m_data = None;
                    } else {
                        self.od.m_result = format!("{what}: {} byte(s)", d.len());
                        self.od.m_data = Some(d);
                    }
                    let r = self.od.m_result.clone();
                    self.set_status(r, false);
                }
                Err(e) => {
                    self.od.m_error = true;
                    self.od.m_data = None;
                    self.od.m_result = format!("{what}: {e}");
                    let r = self.od.m_result.clone();
                    self.set_status(r, true);
                }
            },
            Pending::ToFile(path) => {
                let r = o.result.map_err(|e| e.to_string()).and_then(|d| crate::library::write_atomic(&path, &d).map(|_| d.len()).map_err(|e| e.0));
                match r {
                    Ok(n) => {
                        self.od.m_error = false;
                        self.od.m_result = format!("{what}: {n} byte(s) saved to {}", path.display());
                    }
                    Err(e) => {
                        self.od.m_error = true;
                        self.od.m_result = format!("{what} to file: {e}");
                    }
                }
                let r = self.od.m_result.clone();
                let err = self.od.m_error;
                self.set_status(r, err);
            }
            Pending::FromFile(n) => {
                match o.result {
                    Ok(_) => {
                        self.od.m_error = false;
                        self.od.m_result = format!("Written {what}: {n} byte(s) from file");
                    }
                    Err(e) => {
                        self.od.m_error = true;
                        self.od.m_result = format!("{what} from file: {e}");
                    }
                }
                let r = self.od.m_result.clone();
                let err = self.od.m_error;
                self.set_status(r, err);
            }
        }
        if quiet {
            (self.status, self.status_error) = status_before;
        }
        if job_read {
            if let Some(j) = self.od.read_job.as_mut() {
                j.tag = None;
            }
            self.read_job_step();
        }
    }

    /// "Read all objects" was confirmed: read the items one after the other.
    fn start_read_job(&mut self, node: u8, items: Vec<(u16, u8)>) {
        self.od.read_job = Some(ReadJob { node, items, next: 0, tag: None, errors: 0 });
        self.read_job_step();
    }

    /// Send the next read of "Read all objects", or end it.
    fn read_job_step(&mut self) {
        let Some(j) = self.od.read_job.as_mut() else { return };
        if j.tag.is_some() {
            return;
        }
        if j.next >= j.items.len() {
            let (n, node, errors) = (j.items.len(), j.node, j.errors);
            self.od.read_job = None;
            let text = if errors == 0 { format!("Read {n} objects from node {node}") } else { format!("Read {n} objects from node {node}: {errors} error(s)") };
            self.set_status(text, errors > 0);
            return;
        }
        let (index, sub) = j.items[j.next];
        let node = j.node;
        j.next += 1;
        self.set_row(index, sub, RowValue::Busy);
        let tag = self.send_sdo(node, SdoRequest::Upload { index, sub }, Pending::Row { index, sub, write: None });
        if let Some(j) = self.od.read_job.as_mut() {
            j.tag = Some(tag);
        }
    }

    /// Stop "Read all objects" (the read in flight still fills its row).
    fn cancel_read_job(&mut self, why: &str) {
        if let Some(j) = self.od.read_job.take() {
            self.od.quiet_tag = j.tag;
            let done = j.next.saturating_sub(usize::from(j.tag.is_some()));
            self.set_status(format!("Read all objects {why} after {done} of {}", j.items.len()), false);
        }
    }

    /// The question before "Read all objects".
    fn ask_read_all_objects(&mut self, od: &ObjectDictionary, node: u8) {
        let items = read_all_items(od);
        if items.is_empty() {
            self.set_status("No readable objects in the EDS", true);
            return;
        }
        let text = format!("Read {} objects from node {node}? Each object is read once by SDO. Nothing is written.", items.len());
        self.confirm_then(true, "Read all objects", text, "Read", false, move |app| app.start_read_job(node, items));
    }

    /// An SDO write, after the question of the Safety settings. `recent`:
    /// the entry of the Recent list, added when the write is sent.
    fn write_sdo(&mut self, node: u8, index: u16, sub: u8, data: Vec<u8>, pending: Pending, recent: Option<RecentWrite>) {
        let text = format!("Write {} byte(s) to node {node} object 0x{index:04X}:{sub:02X}?", data.len());
        self.confirm_sdo_write(text, move |app| {
            if let Pending::Row { index, sub, .. } = &pending {
                app.set_row(*index, *sub, RowValue::Busy);
            }
            if let Some(r) = recent {
                app.od.recent.push(r);
            }
            app.send_sdo(node, SdoRequest::Download { index, sub, data }, pending);
        });
    }

    /// Read of the manual SDO box (the Read button, Enter in Index or Sub).
    fn manual_read(&mut self, node: u8) {
        let Some((index, sub)) = parse_index(&self.od.m_index).zip(parse_sub(&self.od.m_sub)) else { return };
        self.od.m_result = "reading...".to_string();
        self.od.m_error = false;
        self.send_sdo(node, SdoRequest::Upload { index, sub }, Pending::Manual { write: false });
    }

    /// Write of the manual SDO box (the Write button, Enter in Value, the
    /// send icon of a Recent entry): the value is checked against the type
    /// first; the question of the Safety settings applies.
    fn manual_write(&mut self, node: u8) {
        let Some((index, sub)) = parse_index(&self.od.m_index).zip(parse_sub(&self.od.m_sub)) else { return };
        let dt = self.od.m_type.unwrap_or(DataType::OctetString);
        match parse_text(dt, &self.od.m_value, false) {
            Ok(data) => {
                self.od.m_result = "writing...".to_string();
                self.od.m_error = false;
                let recent = RecentWrite { node, index, sub, dtype: self.od.m_type, value: self.od.m_value.trim().to_string() };
                self.write_sdo(node, index, sub, data, Pending::Manual { write: true }, Some(recent));
            }
            Err(e) => {
                self.od.m_result = format!("Not sent: {e}");
                self.od.m_error = true;
            }
        }
    }

    /// Put a Recent entry into the fields of the manual SDO box.
    fn fill_from_recent(&mut self, w: &RecentWrite) {
        self.od.m_index = format!("{:04X}", w.index);
        self.od.m_sub = format!("{}", w.sub);
        self.od.m_type = w.dtype;
        self.od.m_value = w.value.clone();
    }

    fn read_entry(&mut self, node: u8, index: u16, sub: u8) {
        self.set_row(index, sub, RowValue::Busy);
        self.send_sdo(node, SdoRequest::Upload { index, sub }, Pending::Row { index, sub, write: None });
    }

    // ------------------------------------------------------------ notes

    /// The object notes of an EDS file of the library (cached). A notes
    /// file that does not parse is ignored, with one warning in the status
    /// line when it is first read.
    pub(crate) fn notes_for(&mut self, file: &str) -> NotesEntry {
        if let Some(e) = self.notes_cache.get(file) {
            return e.clone();
        }
        let e = match &self.lib {
            Some(lib) => match ObjNotes::load(&lib.notes_path(file)) {
                Ok(n) => NotesEntry { notes: Arc::new(n), error: None },
                Err(err) => NotesEntry { notes: Arc::default(), error: Some(err) },
            },
            None => NotesEntry::default(),
        };
        if let Some(err) = &e.error {
            self.set_status(format!("Notes file not read, it is ignored: {err}"), true);
        }
        self.notes_cache.insert(file.to_string(), e.clone());
        e
    }

    /// Hand the notes of each node's EDS to the decoder (texts) and to the
    /// signal store (defaults of new signals).
    pub(crate) fn refresh_notes(&mut self) {
        let pairs: Vec<(u8, String)> = match &self.lib {
            Some(l) => l.devices.iter().filter_map(|d| Some((d.node_id, d.eds_file.clone()?))).collect(),
            None => Vec::new(),
        };
        let mut map: HashMap<u8, Arc<ObjNotes>> = HashMap::new();
        let mut seen: HashSet<u8> = HashSet::new();
        let mut defaults = NoteDefaults::new();
        for (node, file) in pairs {
            if !seen.insert(node) {
                continue;
            }
            let e = self.notes_for(&file);
            if e.notes.is_empty() {
                continue;
            }
            for ((i, s), n) in e.notes.iter() {
                if let Some(d) = objnotes::signal_defaults(Some(n)) {
                    defaults.insert((node, *i, *s), d);
                }
            }
            map.insert(node, e.notes);
        }
        self.decode_ctx.set_notes(map);
        if let Ok(mut s) = self.bus.signals.lock() {
            s.set_note_defaults(defaults);
        }
    }

    /// The notes of the active device's EDS.
    fn active_notes(&mut self) -> Option<NotesEntry> {
        let file = self.active_device()?.eds_file.clone()?;
        Some(self.notes_for(&file))
    }

    /// A new signal with the scale, offset and unit of the object notes
    /// when it has none of its own.
    pub(crate) fn with_note_defaults(&self, mut def: SignalDef) -> SignalDef {
        let d = self.bus.signals.lock().ok().and_then(|s| s.note_defaults(&def.source).cloned());
        objnotes::apply_defaults(&mut def, d.as_ref());
        def
    }

    /// Open "Scaling and bits" for an object of the active device's EDS.
    fn open_notes_dialog(&mut self, od: &ObjectDictionary, index: u16, sub: u8) {
        let Some(file) = self.active_device().and_then(|d| d.eds_file.clone()) else { return };
        let node = self.active_node();
        let note = self.notes_for(&file).notes.get(index, sub).cloned().unwrap_or_default();
        let width = od.entry(index, sub).and_then(|e| objnotes::bit_width(e.dtype())).unwrap_or(0);
        let bits = (0..width).map(|b| note.bit_name(b).unwrap_or("").to_string()).collect();
        self.od.notes_dlg = Some(NotesDraft {
            file,
            node,
            index,
            sub,
            factor: num_text(note.factor),
            offset: num_text(note.offset),
            unit: note.unit.clone(),
            bits,
            error: None,
        });
    }

    /// Write the notes of the dialog's object (`None`: remove its entry).
    fn save_notes(&mut self, d: &NotesDraft, note: Option<ObjNote>) -> Result<(), String> {
        let entry = self.notes_for(&d.file);
        let path = self.lib.as_ref().ok_or("The library is not available")?.notes_path(&d.file);
        let mut notes = (*entry.notes).clone();
        match note {
            Some(n) => notes.set(d.index, d.sub, n),
            None => {
                if !notes.remove(d.index, d.sub) && !path.exists() {
                    return Ok(());
                }
            }
        }
        if entry.error.is_some() && path.exists() {
            // The file that did not parse is kept beside the new one.
            let bad = path.with_extension("json.bad");
            std::fs::copy(&path, &bad).map_err(|e| format!("cannot copy {} to {}: {e}", path.display(), bad.display()))?;
        }
        notes.save(&path).map_err(|e| e.0)?;
        self.notes_cache.insert(d.file.clone(), NotesEntry { notes: Arc::new(notes), error: None });
        self.refresh_notes();
        Ok(())
    }

    /// The note of the dialog fields (on top of the saved note, so that
    /// unknown fields of the file stay).
    fn draft_note(&mut self, d: &NotesDraft) -> Result<ObjNote, String> {
        let factor = parse_num(&d.factor, 1.0, "Factor")?;
        if factor == 0.0 {
            return Err("Factor: must not be 0".to_string());
        }
        let offset = parse_num(&d.offset, 0.0, "Offset")?;
        let mut n = self.notes_for(&d.file).notes.get(d.index, d.sub).cloned().unwrap_or_default();
        n.factor = factor;
        n.offset = offset;
        n.unit = d.unit.trim().to_string();
        n.bits = d.bits.iter().enumerate().filter(|(_, s)| !s.trim().is_empty()).map(|(b, s)| (b as u8, s.trim().to_string())).collect::<BTreeMap<u8, String>>();
        Ok(n)
    }

    /// Where an object is in a known PDO of `node` (a TPDO first).
    fn pdo_place(&self, node: u8, index: u16, sub: u8) -> Option<MappedObject> {
        let v: Vec<MappedObject> = self.decode_ctx.mapped_objects(node).into_iter().filter(|m| m.index == index && m.sub == sub).collect();
        v.iter().find(|m| m.tpdo).or(v.first()).cloned()
    }

    /// The "Scaling and bits" dialog.
    fn notes_dialog(&mut self, ctx: &egui::Context, od: &ObjectDictionary) {
        let Some(mut d) = self.od.notes_dlg.take() else { return };
        let file_error = self.notes_cache.get(&d.file).and_then(|e| e.error.clone());
        let place = self.pdo_place(d.node, d.index, d.sub);
        let name = od.name_of(d.index, d.sub).unwrap_or_default();
        let dtype = od.entry(d.index, d.sub).map(|e| type_name(e.data_type)).unwrap_or_default();
        let subs: Vec<u8> = od.objects.get(&d.index).filter(|o| !o.is_var()).map(|o| o.subs.keys().copied().collect()).unwrap_or_default();
        let builtin = d.index == 0x1001 && d.sub == 0;
        let p = if self.is_dark() { &theme::DARK } else { &theme::LIGHT };
        let (mut keep, mut save, mut clear) = (true, false, false);
        let mut new_sub: Option<u8> = None;
        let mut to_graph: Option<u32> = None;
        egui::Modal::new(egui::Id::new("notes_dlg")).show(ctx, |ui| {
            ui.set_max_width(460.0);
            ui.heading("Scaling and bits");
            ui.horizontal(|ui| {
                ui.label(format!("0x{:04X}:{:02X} {name} ({dtype})", d.index, d.sub));
                if !subs.is_empty() {
                    egui::ComboBox::from_id_salt("notes_sub").selected_text(format!("Sub {:02X}", d.sub)).show_ui(ui, |ui| {
                        for s in &subs {
                            if ui.selectable_label(*s == d.sub, format!("Sub {s:02X}")).clicked() && *s != d.sub {
                                new_sub = Some(*s);
                            }
                        }
                    });
                }
            });
            ui.label(egui::RichText::new(format!("Notes file: {}", objnotes::notes_file_name(&d.file))).small().color(p.text_secondary));
            if let Some(e) = &file_error {
                ui.add(egui::Label::new(egui::RichText::new(format!("The notes file could not be read: {e}. Save replaces it; the old file is kept as .bad.")).color(p.warning)).wrap());
            }
            ui.add_space(4.0);
            egui::Grid::new("notes_grid").num_columns(2).show(ui, |ui| {
                ui.label("Factor");
                ui.add(egui::TextEdit::singleline(&mut d.factor).desired_width(100.0)).on_hover_text("value = raw x factor + offset");
                ui.end_row();
                ui.label("Offset");
                ui.add(egui::TextEdit::singleline(&mut d.offset).desired_width(100.0));
                ui.end_row();
                ui.label("Unit");
                ui.add(egui::TextEdit::singleline(&mut d.unit).desired_width(100.0));
                ui.end_row();
            });
            if d.bits.is_empty() {
                ui.label(egui::RichText::new("No bit names for this type (only integer types of up to 32 bits).").small().color(p.text_secondary));
            } else {
                ui.add_space(4.0);
                ui.label(egui::RichText::new("Bit names (bit names win over the scaling)").small().color(p.text_secondary));
                egui::ScrollArea::vertical().id_salt("notes_bits").max_height(300.0).show(ui, |ui| {
                    egui::Grid::new("notes_bits_grid").num_columns(3).show(ui, |ui| {
                        for (b, text) in d.bits.iter_mut().enumerate() {
                            let b = b as u32;
                            ui.label(format!("Bit {b}"));
                            let hint = if builtin { crate::canopen::decode::ERROR_REGISTER_BITS.get(b as usize).copied().unwrap_or("") } else { "" };
                            ui.add(egui::TextEdit::singleline(text).desired_width(200.0).hint_text(hint));
                            let named = !text.trim().is_empty();
                            let ok = named && place.as_ref().is_some_and(|m| b < m.bits);
                            let hint = if !named {
                                "Name the bit first"
                            } else if place.is_none() {
                                "not in a PDO"
                            } else {
                                "Add this bit as a signal to the Graph (from the PDO frame)"
                            };
                            let r = ui.add_enabled(ok, egui::Button::new("Add to graph").small()).on_hover_text(hint).on_disabled_hover_text(hint);
                            let label = format!("Add bit {b} to graph");
                            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ok, &label));
                            if r.clicked() {
                                to_graph = Some(b);
                            }
                            ui.end_row();
                        }
                    });
                });
            }
            if let Some(e) = &d.error {
                ui.colored_label(p.error, e);
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(egui::RichText::new("Save").color(p.on_accent)).fill(p.accent_fill)).clicked() {
                    save = true;
                }
                if ui.button("Clear").on_hover_text("Remove the notes of this object").clicked() {
                    clear = true;
                }
                if ui.button("Cancel").clicked() {
                    keep = false;
                }
            });
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            keep = false;
        }
        if let Some(s) = new_sub {
            self.open_notes_dialog(od, d.index, s);
            return;
        }
        if let Some(b) = to_graph {
            if let Some(m) = &place {
                let bit_name = d.bits.get(b as usize).map(|s| s.trim().to_string()).unwrap_or_default();
                let source = SignalSource::Raw { cob_id: m.cob_id, extended: false, start_bit: m.offset + b, bits: 1, raw_kind: RawKind::Unsigned, big_endian: false };
                let def = SignalDef::new(format!("N{} {:04X}:{:02X} bit {b} {bit_name}", d.node, d.index, d.sub), source);
                self.signal_to_graph(def);
            }
        }
        if save || clear {
            let note = if clear { Ok(None) } else { self.draft_note(&d).map(Some) };
            match note.and_then(|n| self.save_notes(&d, n)) {
                Ok(()) => {
                    let what = if clear { "cleared" } else { "saved" };
                    self.set_status(format!("Scaling and bits of 0x{:04X}:{:02X} {what} ({})", d.index, d.sub, objnotes::notes_file_name(&d.file)), false);
                    keep = false;
                }
                Err(e) => d.error = Some(e),
            }
        }
        if keep {
            self.od.notes_dlg = Some(d);
        }
    }

    pub(crate) fn od_tab(&mut self, ui: &mut egui::Ui) {
        let node = self.active_node();
        let can_send = self.can_send();
        let p = theme::pal(ui);
        let od = match self.active_od() {
            Some(Ok(od)) => Some(od),
            Some(Err(e)) => {
                ui.colored_label(p.error, e);
                None
            }
            None => None,
        };
        let dev = self.active_device().map(|d| d.name.clone());

        // Toolbar.
        theme::toolbar(ui, |ui| {
            match &dev {
                Some(n) => ui.strong(format!("{n}, node {node}")),
                None => ui.strong(format!("No active device, node {node}")),
            };
            ui.separator();
            ui.label("Filter");
            ui.add(egui::TextEdit::singleline(&mut self.od.filter).desired_width(140.0).hint_text("index or name"));
            ui.separator();
            ui.label("Values");
            let before = self.settings.value_display;
            for m in DisplayMode::ALL {
                ui.selectable_value(&mut self.settings.value_display, m, m.label());
            }
            if before != self.settings.value_display {
                self.mark_settings();
            }
            ui.separator();
            let sel = self.od.selected;
            let label = match sel {
                Some(i) => format!("Read all 0x{i:04X}"),
                None => "Read all (select an object)".to_string(),
            };
            if theme::icon_button(ui, can_send && sel.is_some() && od.is_some(), icon::DOWNLOAD_SIMPLE, &label, &label).clicked() {
                if let (Some(i), Some(od)) = (sel, &od) {
                    self.read_all(od, node, i);
                }
            }
            if theme::icon_button(ui, od.is_some(), icon::CARET_DOUBLE_DOWN, "Expand all", "Expand all objects").clicked() {
                if let Some(od) = &od {
                    self.od.expanded = od.objects.keys().copied().collect();
                }
            }
            if theme::icon_button(ui, od.is_some(), icon::CARET_DOUBLE_UP, "Collapse all", "Collapse all objects").clicked() {
                self.od.expanded.clear();
            }
            ui.separator();
            let ok = can_send && od.is_some() && self.od.read_job.is_none();
            let tip = if od.is_none() { "Needs a device with an EDS file" } else { "Read every readable object of the device once (asks first; writes nothing)" };
            if theme::icon_button(ui, ok, icon::LIST_CHECKS, "Read all objects", tip).clicked() {
                if let Some(od) = &od {
                    self.ask_read_all_objects(od, node);
                }
            }
            let notes_ok = od.is_some() && sel.is_some();
            let tip = if od.is_none() {
                "Needs a device with an EDS file from the library"
            } else if sel.is_none() {
                "Scaling and bits: select an object first (or right-click its name)"
            } else {
                "Scaling and bits: factor, offset, unit and bit names of the selected object (saved in the notes file beside the EDS)"
            };
            if theme::icon_button(ui, notes_ok, icon::SLIDERS_HORIZONTAL, "Scaling and bits...", tip).clicked() {
                if let (Some(i), Some(od)) = (sel, &od) {
                    let sub = od.objects.get(&i).and_then(|o| if o.is_var() { o.subs.keys().next().copied() } else { o.subs.keys().find(|s| **s > 0).or(o.subs.keys().next()).copied() });
                    if let Some(s) = sub {
                        self.open_notes_dialog(od, i, s);
                    }
                }
            }
            if !can_send {
                ui.colored_label(p.warning, if self.listen_only_active { "listen only: SDO disabled" } else { "not connected" });
            }
        });

        self.manual_box(ui, node, can_send, od.as_ref());
        self.sdo_progress_line(ui);
        if self.od.read_job.is_some() && !can_send {
            self.cancel_read_job("stopped (not connected)");
        }
        self.read_job_line(ui);
        ui.separator();
        if let Some(od) = &od {
            self.notes_dialog(ui.ctx(), od);
        }

        let Some(od) = od else {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new(egui_phosphor::regular::LIST_MAGNIFYING_GLASS).size(32.0).color(p.text_secondary));
                ui.label("No object dictionary. Select a device with an EDS file in the Devices view, or add an EDS file in the EDS library.");
                ui.label(egui::RichText::new("The manual SDO box above works without an EDS.").color(p.text_secondary));
            });
            return;
        };
        self.od_table(ui, &od, node, can_send);
    }

    fn read_all(&mut self, od: &Arc<ObjectDictionary>, node: u8, index: u16) {
        let Some(o) = od.objects.get(&index) else { return };
        let subs: Vec<u8> = o.subs.values().filter(|e| e.access.readable()).map(|e| e.sub).collect();
        for s in &subs {
            self.read_entry(node, index, *s);
        }
        self.set_status(format!("Reading {} sub-object(s) of 0x{index:04X}", subs.len()), false);
    }

    fn manual_box(&mut self, ui: &mut egui::Ui, node: u8, can_send: bool, od: Option<&Arc<ObjectDictionary>>) {
        egui::CollapsingHeader::new("Manual SDO").default_open(true).show(ui, |ui| {
            theme::toolbar(ui, |ui| {
                let enter = |r: &egui::Response| r.lost_focus() && r.ctx.input(|i| i.key_pressed(egui::Key::Enter));
                ui.label(format!("Node {node}"));
                ui.label("Index 0x");
                let ri = ui.add(egui::TextEdit::singleline(&mut self.od.m_index).id_salt("m_index").desired_width(50.0)).on_hover_text("Enter: Read");
                ui.label("Sub");
                let rs = ui.add(egui::TextEdit::singleline(&mut self.od.m_sub).id_salt("m_sub").desired_width(36.0)).on_hover_text("Enter: Read");
                // A new Index or Sub of an object of the EDS: its type.
                let entry = match (od, parse_index(&self.od.m_index), parse_sub(&self.od.m_sub)) {
                    (Some(od), Some(i), Some(s)) => od.entry(i, s).map(|e| (e.dtype(), od.name_of(i, s).unwrap_or_else(|| e.name.clone()))),
                    _ => None,
                };
                if ri.changed() || rs.changed() {
                    if let Some((Some(t), _)) = &entry {
                        self.od.m_type = Some(*t);
                    }
                }
                let read_enter = enter(&ri) || enter(&rs);
                ui.label("Type");
                let cur = self.od.m_type.map(|t| t.name().to_string()).unwrap_or_else(|| "raw bytes".to_string());
                theme::toolbar_combo(ui, "m_type", None, &cur, None, |ui| {
                    ui.selectable_value(&mut self.od.m_type, None, "raw bytes");
                    for t in DataType::ALL {
                        ui.selectable_value(&mut self.od.m_type, Some(t), t.name());
                    }
                });
                if let Some((_, name)) = &entry {
                    ui.label(egui::RichText::new(short_name(name, NAME_CHARS)).color(theme::pal(ui).text_secondary)).on_hover_text(name.as_str());
                }
                ui.label("Value");
                // Own ids: the name label before it comes and goes.
                let rv = ui.add(egui::TextEdit::singleline(&mut self.od.m_value).id_salt("m_value").desired_width(140.0).hint_text("dec, 0x hex, text")).on_hover_text("Enter: Write");
                let write_enter = enter(&rv);
                let ok = parse_index(&self.od.m_index).zip(parse_sub(&self.od.m_sub));
                if ui.add_enabled(can_send && ok.is_some(), egui::Button::new("Read")).clicked() || (read_enter && can_send && ok.is_some()) {
                    self.manual_read(node);
                }
                if ui.add_enabled(can_send && ok.is_some(), egui::Button::new("Write")).clicked() || (write_enter && can_send && ok.is_some()) {
                    self.manual_write(node);
                }
                let mut fill: Option<RecentWrite> = None;
                let mut send: Option<RecentWrite> = None;
                ui.menu_button("Recent", |ui| {
                    if self.od.recent.items().is_empty() {
                        ui.label("No write yet");
                    }
                    for w in self.od.recent.items() {
                        ui.horizontal(|ui| {
                            let tip = format!("Fill the fields (sends nothing). Written to node {}.", w.node);
                            if ui.add(egui::Button::new(egui::RichText::new(w.text()).monospace()).frame(false)).on_hover_text(tip).clicked() {
                                fill = Some(w.clone());
                                ui.close_menu();
                            }
                            let name = format!("Write {}", w.text());
                            if theme::icon_button(ui, can_send, icon::PAPER_PLANE_RIGHT, &name, &format!("Fill the fields and write to node {node}")).clicked() {
                                send = Some(w.clone());
                                ui.close_menu();
                            }
                        });
                    }
                })
                .response
                .on_hover_text("The last writes of this box (this run only)");
                if let Some(w) = fill {
                    self.fill_from_recent(&w);
                }
                if let Some(w) = send {
                    self.fill_from_recent(&w);
                    self.manual_write(node);
                }
                ui.separator();
                ui.label("Transfer");
                let before = self.settings.sdo_transfer_mode;
                theme::toolbar_combo(ui, "od_mode", None, self.settings.sdo_transfer_mode.label(), Some(100.0), |ui| {
                    for m in TransferMode::ALL {
                        ui.selectable_value(&mut self.settings.sdo_transfer_mode, m, m.label());
                    }
                });
                if before != self.settings.sdo_transfer_mode {
                    self.mark_settings();
                }
                if ui.add_enabled(can_send && ok.is_some(), egui::Button::new("Upload to file...")).on_hover_text("Read the object (any size) into a file").clicked() {
                    if let Some((index, sub)) = ok {
                        if let Some(path) = rfd::FileDialog::new().set_file_name(format!("{index:04X}_{sub:02X}.bin")).save_file() {
                            self.od.m_result = "reading to file...".to_string();
                            self.od.m_error = false;
                            self.send_sdo(node, SdoRequest::Upload { index, sub }, Pending::ToFile(path));
                        }
                    }
                }
                if ui.add_enabled(can_send && ok.is_some(), egui::Button::new("Download from file...")).on_hover_text("Write the bytes of a file into the object").clicked() {
                    if let Some((index, sub)) = ok {
                        if let Some(path) = rfd::FileDialog::new().pick_file() {
                            match std::fs::read(&path) {
                                Ok(data) => {
                                    let n = data.len();
                                    self.od.m_result = "writing from file...".to_string();
                                    self.od.m_error = false;
                                    self.write_sdo(node, index, sub, data, Pending::FromFile(n), None);
                                }
                                Err(e) => {
                                    self.od.m_result = format!("{}: {e}", path.display());
                                    self.od.m_error = true;
                                }
                            }
                        }
                    }
                }
                if ok.is_none() {
                    ui.colored_label(theme::pal(ui).warning, "index: hex 0..FFFF, sub: 0..255");
                }
            });
            if !self.od.m_result.is_empty() {
                let c = if self.od.m_error { theme::pal(ui).error } else { theme::pal(ui).text_primary };
                theme::toolbar(ui, |ui| {
                    ui.colored_label(c, &self.od.m_result);
                    if let Some(d) = &self.od.m_data {
                        let v = format_value(self.od.m_type, d, self.settings.value_display);
                        ui.label(egui::RichText::new(v).monospace());
                    }
                });
            }
        });
    }

    /// Progress of "Read all objects", with Cancel.
    fn read_job_line(&mut self, ui: &mut egui::Ui) {
        let Some(j) = &self.od.read_job else { return };
        let done = j.next.saturating_sub(usize::from(j.tag.is_some()));
        let total = j.items.len().max(1);
        let text = format!("Reading objects from node {}: {done} / {}", j.node, j.items.len());
        let mut cancel = false;
        ui.horizontal(|ui| {
            ui.add(egui::ProgressBar::new(done as f32 / total as f32).desired_width(260.0).text(text));
            cancel = ui.button("Cancel").on_hover_text("Stop reading the objects").clicked();
        });
        if cancel {
            self.cancel_read_job("cancelled");
        }
    }

    /// Progress of a running SDO transfer, with Cancel.
    fn sdo_progress_line(&mut self, ui: &mut egui::Ui) {
        let prog = self.bus.shared.lock().ok().and_then(|s| s.sdo_progress);
        let Some((n, i, s, pr)) = prog else { return };
        ui.horizontal(|ui| {
            let text = match pr.total {
                Some(t) if t > 0 => format!("SDO node {n} 0x{i:04X}:{s:02X}: {} / {t} bytes", pr.done),
                _ => format!("SDO node {n} 0x{i:04X}:{s:02X}: {} bytes", pr.done),
            };
            let frac = pr.total.filter(|t| *t > 0).map(|t| pr.done as f32 / t as f32).unwrap_or(0.0);
            ui.add(egui::ProgressBar::new(frac.clamp(0.0, 1.0)).desired_width(200.0).text(text));
            if ui.button("Cancel transfer").clicked() {
                self.bus.send(BusCommand::CancelSdo);
            }
        });
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
    }

    fn od_table(&mut self, ui: &mut egui::Ui, od: &Arc<ObjectDictionary>, node: u8, can_send: bool) {
        let f = self.od.filter.trim().to_lowercase();
        let mut rows: Vec<RowRef> = Vec::new();
        for (&index, o) in &od.objects {
            if !matches(od, index, &f) {
                continue;
            }
            if o.is_var() {
                if let Some(e) = o.subs.values().next() {
                    rows.push(RowRef::Entry(index, e.sub));
                }
            } else {
                rows.push(RowRef::Object(index));
                if self.od.expanded.contains(&index) || !f.is_empty() {
                    for &s in o.subs.keys() {
                        rows.push(RowRef::Entry(index, s));
                    }
                }
            }
        }
        let mode = self.settings.value_display;
        let row_h = self.settings.row_density.row_height().max(ui.spacing().interact_size.y.max(ui.text_style_height(&egui::TextStyle::Body)) + 2.0);
        let zebra = self.settings.zebra;
        let err_c = theme::pal(ui).error;
        let mut reads: Vec<(u16, u8)> = Vec::new();
        let mut writes: Vec<(u16, u8)> = Vec::new();
        let mut read_all: Option<u16> = None;
        let mut toggle: Option<u16> = None;
        let mut select: Option<u16> = None;
        let mut notes_for: Option<(u16, u8)> = None;
        // Live PDO values: where each mapped object of the node is in its
        // PDO frames (a few dozen entries, built per frame); the value is
        // taken from the newest frame of that COB-ID in the Messages
        // statistics, only for the rows that are drawn.
        let mut live: HashMap<(u16, u8), Vec<MappedObject>> = HashMap::new();
        for m in self.decode_ctx.mapped_objects(node) {
            live.entry((m.index, m.sub)).or_default().push(m);
        }
        let notes = self.active_notes().map(|e| e.notes).unwrap_or_default();
        let msgs = &self.msgs;
        let now = self.msgv.now_us();
        let tag_c = theme::pal(ui).info;

        let dis_c = theme::pal(ui).text_disabled;
        // Column widths from the width of the view (spec 8.2): the actions
        // column has a fixed width, measured from its two buttons (it
        // follows the font and the button padding); Name takes the rest.
        let gap = ui.spacing().item_spacing.x;
        let actions = (theme::icon_button_width(ui, icon::DOWNLOAD_SIMPLE) + gap + theme::icon_button_width(ui, icon::UPLOAD_SIMPLE)).ceil() + 1.0;
        let fixed = 76.0 + 30.0 + 48.0 + actions + gap * 9.0;
        // When the columns need more than the view (a tab too narrow for the
        // smallest widths, or columns the user made wider), the whole table
        // scrolls sideways, so that the actions column is never the one cut
        // off at the right edge. When the view gets narrower (window, dock
        // split, UI scale) and the columns no longer fit, the column widths
        // start again from the start values of the new width.
        egui::ScrollArea::horizontal().id_salt("od_hscroll").auto_shrink([false, false]).show(ui, |ui| {
            let (avail, right) = (ui.available_width(), ui.max_rect().right());
            let bar = ui.spacing().scroll.allocated_width();
            let narrower = self.od.table_avail.is_some_and(|a| avail < a - 0.5);
            self.od.table_avail = Some(avail);
            let reset = std::mem::take(&mut self.od.reset_cols);
            let mut table_right = f32::NEG_INFINITY;
            let rest = (avail - fixed).max(420.0);
            let w = |f: f32, min: f32| (rest * f).max(min);
            let tb = TableBuilder::new(ui).id_salt("od_table");
            if reset {
                tb.reset();
            }
            tb.striped(zebra)
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                // The user drags the column borders; the widths above are only
                // the start values. Name takes what is left; the actions stay fixed.
                .resizable(true)
                .column(Column::initial(76.0).at_least(60.0).clip(true))
                .column(Column::initial(30.0).at_least(26.0).clip(true))
                .column(Column::remainder().at_least(80.0).clip(true))
                .column(Column::initial(w(0.13, 56.0)).at_least(40.0).clip(true))
                .column(Column::initial(48.0).at_least(36.0).clip(true))
                .column(Column::initial(w(0.22, 70.0)).at_least(40.0).clip(true))
                .column(Column::initial(w(0.13, 50.0)).at_least(40.0).clip(true))
                .column(Column::initial(w(0.18, 64.0)).at_least(50.0).clip(true))
                .column(Column::exact(actions).resizable(false))
                .min_scrolled_height(0.0)
                .header(row_h, |mut h| {
                    for t in ["Index", "Sub", "Name", "Type", "Access", "Value", "Default", "New value", ""] {
                        let (r, _) = h.col(|ui| {
                            ui.strong(t);
                        });
                        table_right = table_right.max(r.right());
                    }
                })
                .body(|body| {
                    body.rows(row_h, rows.len(), |mut row| {
                        let r = rows[row.index()];
                        match r {
                            RowRef::Object(index) => {
                                let o = &od.objects[&index];
                                let open = self.od.expanded.contains(&index) || !f.is_empty();
                                let sel = self.od.selected == Some(index);
                                row.set_selected(sel);
                                row.col(|ui| {
                                    let (arrow, name) = if open { (icon::CARET_DOWN, "Collapse") } else { (icon::CARET_RIGHT, "Expand") };
                                    let r = ui.add(egui::Button::new(arrow).frame(false).small());
                                    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
                                    if r.clicked() {
                                        toggle = Some(index);
                                    }
                                    if ui.selectable_label(sel, format!("{index:04X}")).clicked() {
                                        select = Some(index);
                                    }
                                });
                                row.col(|ui| {
                                    ui.label(format!("{}", o.subs.len()));
                                });
                                row.col(|ui| {
                                    ui.add(egui::Label::new(egui::RichText::new(&o.name).strong()).truncate());
                                });
                                row.col(|ui| {
                                    ui.label(o.object_type.label());
                                });
                                row.col(|_| {});
                                row.col(|_| {});
                                row.col(|_| {});
                                row.col(|_| {});
                                row.col(|ui| {
                                    if theme::icon_button(ui, can_send, icon::DOWNLOAD_SIMPLE, "Read all", "Read all sub-objects from the device").clicked() {
                                        read_all = Some(index);
                                    }
                                });
                            }
                            RowRef::Entry(index, sub) => {
                                let o = &od.objects[&index];
                                let e = &o.subs[&sub];
                                let is_var = o.is_var();
                                row.set_selected(self.od.selected == Some(index));
                                row.col(|ui| {
                                    if is_var {
                                        if ui.selectable_label(self.od.selected == Some(index), format!("{index:04X}")).clicked() {
                                            select = Some(index);
                                        }
                                    } else {
                                        ui.weak(format!("{index:04X}"));
                                    }
                                });
                                row.col(|ui| {
                                    ui.label(format!("{sub:02X}"));
                                });
                                row.col(|ui| {
                                    let name = if is_var { o.name.as_str() } else { e.name.as_str() };
                                    let r = ui.add(egui::Label::new(name).truncate().sense(egui::Sense::click())).on_hover_text(name);
                                    r.context_menu(|ui| {
                                        if ui.button("Scaling and bits...").clicked() {
                                            notes_for = Some((index, sub));
                                            ui.close_menu();
                                        }
                                    });
                                });
                                row.col(|ui| {
                                    ui.add(egui::Label::new(type_name(e.data_type)).truncate());
                                });
                                row.col(|ui| {
                                    ui.label(e.access.label());
                                });
                                row.col(|ui| {
                                    let dt = e.dtype();
                                    let note = notes.get(index, sub);
                                    let sdo = self.od.values.get(&(index, sub));
                                    // A PDO value newer than the SDO value shows instead.
                                    let pdo = live.get(&(index, sub)).and_then(|v| pdo_value(v, msgs, dt)).filter(|p| sdo.is_none_or(|(_, at)| p.at_us > *at));
                                    if let Some(p) = pdo {
                                        let (t, raw) = value_texts(dt, index, sub, &p.bytes, mode, note);
                                        let mut tip = format!("From {} (COB-ID 0x{:03X}), {} ago", p.label, p.cob_id, age_text(now.saturating_sub(p.at_us)));
                                        if let Some(r) = raw {
                                            tip.push_str(&format!("\nRaw value: {r}"));
                                        }
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.label(egui::RichText::new("PDO").small().color(tag_c)).on_hover_text(&tip);
                                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                                ui.add(egui::Label::new(egui::RichText::new(&t).monospace()).truncate()).on_hover_text(&tip);
                                            });
                                        });
                                        return;
                                    }
                                    match sdo.map(|(v, _)| v) {
                                        Some(RowValue::Value(b)) => {
                                            let (t, raw) = value_texts(dt, index, sub, b, mode, note);
                                            let tip = match raw {
                                                Some(r) => format!("{t}\nRaw value: {r}"),
                                                None => t.clone(),
                                            };
                                            ui.add(egui::Label::new(egui::RichText::new(&t).monospace()).truncate()).on_hover_text(tip);
                                        }
                                        Some(RowValue::Error(t)) => {
                                            ui.add(egui::Label::new(egui::RichText::new(t).color(err_c)).truncate()).on_hover_text(t);
                                        }
                                        Some(RowValue::Busy) => {
                                            ui.weak("...");
                                        }
                                        None => {
                                            ui.label(egui::RichText::new("\u{2014}").color(dis_c)).on_hover_text("not read yet");
                                        }
                                    }
                                });
                                row.col(|ui| {
                                    let d = e.effective_text().unwrap_or("");
                                    ui.add(egui::Label::new(d).truncate()).on_hover_text(d);
                                });
                                row.col(|ui| {
                                    if e.access.writable() {
                                        let buf = self.od.edits.entry((index, sub)).or_default();
                                        ui.add(egui::TextEdit::singleline(buf).desired_width(f32::INFINITY).hint_text("dec / 0x hex"));
                                    }
                                });
                                row.col(|ui| {
                                    if theme::icon_button(ui, can_send && e.access.readable(), icon::DOWNLOAD_SIMPLE, "Read", "Read from the device").clicked() {
                                        reads.push((index, sub));
                                    }
                                    if theme::icon_button(ui, can_send && e.access.writable(), icon::UPLOAD_SIMPLE, "Write", "Write the new value to the device").clicked() {
                                        writes.push((index, sub));
                                    }
                                });
                            }
                        }
                    });
                });
            if narrower && table_right > right - bar + 0.5 {
                self.od.reset_cols = true;
                ui.ctx().request_repaint();
            }
        });

        if let Some(i) = toggle {
            if !self.od.expanded.remove(&i) {
                self.od.expanded.insert(i);
            }
        }
        if let Some(i) = select {
            self.od.selected = if self.od.selected == Some(i) { None } else { Some(i) };
        }
        if let Some(i) = read_all {
            self.od.selected = Some(i);
            self.read_all(od, node, i);
        }
        if let Some((i, s)) = notes_for {
            self.od.selected = Some(i);
            self.open_notes_dialog(od, i, s);
        }
        for (i, s) in reads {
            self.read_entry(node, i, s);
        }
        for (i, s) in writes {
            let Some(e) = od.entry(i, s) else { continue };
            let text = self.od.edits.get(&(i, s)).cloned().unwrap_or_default();
            match entry_bytes(e, &text, node) {
                Ok(data) => {
                    self.write_sdo(node, i, s, data.clone(), Pending::Row { index: i, sub: s, write: Some(data) }, None);
                }
                Err(err) => {
                    self.set_row(i, s, RowValue::Error(format!("not sent: {err}")));
                    self.set_status(format!("0x{i:04X}:{s:02X} not written: {err}"), true);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(index: u16, value: &str) -> RecentWrite {
        RecentWrite { node: 1, index, sub: 0, dtype: Some(DataType::Unsigned16), value: value.to_string() }
    }

    #[test]
    fn recent_writes_list() {
        let mut r = RecentWrites::default();
        assert!(r.items().is_empty());
        for i in 0..12u16 {
            r.push(w(0x2000 + i, "1"));
        }
        assert_eq!(r.items().len(), RECENT_MAX, "at most 10");
        assert_eq!(r.items()[0].index, 0x200B, "newest first");
        assert_eq!(r.items()[9].index, 0x2002, "the oldest are dropped");
        // The same write again: one entry, now on top.
        r.push(w(0x2005, "1"));
        assert_eq!(r.items().len(), RECENT_MAX);
        assert_eq!(r.items()[0].index, 0x2005);
        assert_eq!(r.items().iter().filter(|x| x.index == 0x2005).count(), 1, "distinct");
        // Another value, type, sub or node is another write.
        r.push(w(0x2005, "2"));
        r.push(RecentWrite { dtype: None, ..w(0x2005, "2") });
        r.push(RecentWrite { sub: 1, ..w(0x2005, "2") });
        r.push(RecentWrite { node: 2, ..w(0x2005, "2") });
        assert_eq!(r.items().iter().filter(|x| x.index == 0x2005).count(), 5);
        assert_eq!(r.items().len(), RECENT_MAX);
    }

    /// A synthetic EDS: a status byte and a voltage in TPDO1 (node 5,
    /// 0x185), a DOMAIN, a write-only entry and a RECORD.
    const EDS: &str = "[1001]\nParameterName=Error register\nDataType=0x0005\nAccessType=ro\nPDOMapping=1\n\
[1800]\nParameterName=TPDO1 communication\nObjectType=0x9\nSubNumber=2\n\
[1800sub0]\nParameterName=Highest\nDataType=0x0005\nAccessType=ro\nDefaultValue=1\n\
[1800sub1]\nParameterName=COB-ID\nDataType=0x0007\nAccessType=rw\nDefaultValue=$NODEID+0x180\n\
[1A00]\nParameterName=TPDO1 mapping\nObjectType=0x9\nSubNumber=4\n\
[1A00sub0]\nParameterName=Count\nDataType=0x0005\nAccessType=rw\nDefaultValue=3\n\
[1A00sub1]\nParameterName=M1\nDataType=0x0007\nAccessType=rw\nDefaultValue=0x21000008\n\
[1A00sub2]\nParameterName=M2\nDataType=0x0007\nAccessType=rw\nDefaultValue=0x21010010\n\
[1A00sub3]\nParameterName=M3\nDataType=0x0007\nAccessType=rw\nDefaultValue=0x10010008\n\
[1F50]\nParameterName=Program data\nObjectType=0x2\nDataType=0x000F\nAccessType=rw\n\
[2100]\nParameterName=Status\nDataType=0x0005\nAccessType=ro\nPDOMapping=1\n\
[2101]\nParameterName=Voltage\nDataType=0x0003\nAccessType=ro\nPDOMapping=1\n\
[2102]\nParameterName=Command\nDataType=0x0006\nAccessType=wo\n\
[2103]\nParameterName=Block\nDataType=0x000F\nAccessType=ro\n";

    #[test]
    fn read_all_objects_list() {
        let od = crate::eds::parse_str(EDS);
        let v = read_all_items(&od);
        // In index and sub order; no DOMAIN, no write-only entry.
        assert_eq!(v, vec![(0x1001, 0), (0x1800, 0), (0x1800, 1), (0x1A00, 0), (0x1A00, 1), (0x1A00, 2), (0x1A00, 3), (0x2100, 0), (0x2101, 0)]);
        assert!(read_all_items(&ObjectDictionary::default()).is_empty());
    }

    #[test]
    fn pdo_value_path() {
        use crate::can::CanFrame;
        use crate::canopen::decode::{decode, DecodeContext};
        let od = Arc::new(crate::eds::parse_str(EDS));
        let mut ctx = DecodeContext::new(HashMap::from([(5u8, od.clone())]));
        let m = ctx.mapped_objects(5);
        assert_eq!(m.len(), 3);
        assert_eq!((m[1].index, m[1].sub, m[1].cob_id, m[1].offset, m[1].bits, m[1].tpdo, m[1].label.as_str()), (0x2101, 0, 0x185, 8, 16, true, "TPDO1"));
        assert!(ctx.mapped_objects(6).is_empty(), "other node");
        // Notes: bit names of the status, scaling of the voltage.
        let mut notes = ObjNotes::default();
        let mut status = ObjNote::default();
        status.bits = BTreeMap::from([(1, "ready".to_string()), (7, "fault".to_string())]);
        notes.set(0x2100, 0, status);
        let mut volt = ObjNote::default();
        volt.factor = 0.001;
        volt.unit = "V".to_string();
        notes.set(0x2101, 0, volt);
        ctx.set_notes(HashMap::from([(5u8, Arc::new(notes.clone()))]));
        // Two frames: the newest one wins.
        let mut msgs = crate::msgstats::MsgStats::new();
        for (t, d) in [(1_000u64, [0x02u8, 0x10, 0x27, 0x00]), (2_000, [0x82, 0xFD, 0x2E, 0x03])] {
            let mut f = CanFrame::new(0x185, &d);
            f.timestamp_us = t;
            msgs.on_frame(&f, &decode(&f, &ctx));
        }
        let srcs: Vec<MappedObject> = m.iter().filter(|x| x.index == 0x2101).cloned().collect();
        let dt = od.entry(0x2101, 0).and_then(|e| e.dtype());
        let p = pdo_value(&srcs, &msgs, dt).expect("value from the frame");
        assert_eq!((p.bytes.clone(), p.at_us, p.label.as_str(), p.cob_id), (vec![0xFD, 0x2E], 2_000, "TPDO1", 0x185));
        assert_eq!(value_texts(dt, 0x2101, 0, &p.bytes, DisplayMode::Hex, notes.get(0x2101, 0)), ("12.029 V".to_string(), Some("0x2EFD".to_string())));
        let srcs: Vec<MappedObject> = m.iter().filter(|x| x.index == 0x2100).cloned().collect();
        let dt = od.entry(0x2100, 0).and_then(|e| e.dtype());
        let p = pdo_value(&srcs, &msgs, dt).unwrap();
        assert_eq!(value_texts(dt, 0x2100, 0, &p.bytes, DisplayMode::Decimal, notes.get(0x2100, 0)), ("0x82 = ready | fault".to_string(), Some("130".to_string())));
        // The error register without notes: the built-in names.
        let srcs: Vec<MappedObject> = m.iter().filter(|x| x.index == 0x1001).cloned().collect();
        let p = pdo_value(&srcs, &msgs, Some(DataType::Unsigned8)).unwrap();
        assert_eq!(value_texts(Some(DataType::Unsigned8), 0x1001, 0, &p.bytes, DisplayMode::Hex, None).0, "0x03 = generic | current");
        // The decoded text of the frame uses the same texts.
        let mut f = CanFrame::new(0x185, &[0x82, 0xFD, 0x2E, 0x03]);
        f.timestamp_us = 3_000;
        assert_eq!(decode(&f, &ctx).text, "Status = 0x82 = ready | fault, Voltage = 12.029 V, Error register = 0x03 = generic | current");
        // Without notes: the numbers as before (the error register has its names).
        ctx.set_notes(HashMap::new());
        assert_eq!(decode(&f, &ctx).text, "Status = 130, Voltage = 12029, Error register = 0x03 = generic | current");
        // No frame of the PDO yet: no value.
        assert!(pdo_value(&srcs, &crate::msgstats::MsgStats::new(), Some(DataType::Unsigned8)).is_none());
    }

    #[test]
    fn age_and_numbers() {
        assert_eq!(age_text(350_000), "350 ms");
        assert_eq!(age_text(2_400_000), "2.4 s");
        assert_eq!(age_text(180_000_000), "3 min");
        assert_eq!(parse_num(" 0,001 ", 1.0, "Factor"), Ok(0.001));
        assert_eq!(parse_num("", 1.0, "Factor"), Ok(1.0));
        assert!(parse_num("x", 1.0, "Factor").is_err());
        assert_eq!(num_text(1.0), "1");
        assert_eq!(num_text(0.001), "0.001");
        assert_eq!(num_text(-40.0), "-40");
    }

    #[test]
    fn recent_text_and_names() {
        assert_eq!(w(0x2001, "12000").text(), "0x2001:00 = 12000 (UNSIGNED16)");
        assert_eq!(RecentWrite { dtype: None, sub: 0x1A, ..w(0x1F50, "01 02") }.text(), "0x1F50:1A = 01 02 (raw bytes)");
        assert_eq!(short_name("Device type", 32), "Device type");
        let long = "Manufacturer specific parameter with a long name";
        let s = short_name(long, 32);
        assert_eq!(s.chars().count(), 32);
        assert!(s.ends_with("...") && long.starts_with(s.trim_end_matches("...")));
    }
}
