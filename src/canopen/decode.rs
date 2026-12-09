//! Frame classification by COB-ID (CiA 301 predefined connection set) and
//! decoded text, with object names and PDO signals from assigned EDS files.

use super::nmt::{NmtCommand, NodeState};
use super::pdo::{configs_from_od, extract_bits, PdoConfig, PdoKind};
use super::types::{self, DataType, DisplayMode};
use super::*;
use crate::can::CanFrame;
use crate::eds::ObjectDictionary;
use crate::objnotes::{ObjNote, ObjNotes};
use crate::j1939::{J1939Id, TpReassembler, PGN_TP_CM, PGN_TP_DT};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MsgClass {
    Nmt,
    Sync,
    Emcy,
    Time,
    Tpdo,
    Rpdo,
    SdoResp,
    SdoReq,
    Heartbeat,
    Lss,
    /// An extended frame decoded as SAE J1939 (setting "Extended IDs are").
    J1939,
    Other,
}

impl MsgClass {
    pub const ALL: [MsgClass; 12] = [
        MsgClass::Nmt,
        MsgClass::Sync,
        MsgClass::Emcy,
        MsgClass::Time,
        MsgClass::Tpdo,
        MsgClass::Rpdo,
        MsgClass::SdoReq,
        MsgClass::SdoResp,
        MsgClass::Heartbeat,
        MsgClass::Lss,
        MsgClass::J1939,
        MsgClass::Other,
    ];
    pub fn label(self) -> &'static str {
        match self {
            MsgClass::Nmt => "NMT",
            MsgClass::Sync => "SYNC",
            MsgClass::Emcy => "EMCY",
            MsgClass::Time => "TIME",
            MsgClass::Tpdo => "TPDO",
            MsgClass::Rpdo => "RPDO",
            MsgClass::SdoResp => "SDO resp",
            MsgClass::SdoReq => "SDO req",
            MsgClass::Heartbeat => "Heartbeat",
            MsgClass::Lss => "LSS",
            MsgClass::J1939 => "J1939",
            MsgClass::Other => "Other",
        }
    }
    pub fn bit(self) -> u16 {
        1 << (MsgClass::ALL.iter().position(|&c| c == self).unwrap_or(MsgClass::ALL.len() - 1) as u16)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoded {
    pub class: MsgClass,
    pub node: Option<u8>,
    /// Short type label ("TPDO1", "SDO resp", "EMCY", ...).
    pub label: String,
    pub text: String,
}

/// Classification by the predefined connection set only.
pub fn classify(id: u32, extended: bool) -> (MsgClass, Option<u8>, String) {
    if extended {
        return (MsgClass::Other, None, "Ext".to_string());
    }
    let node = (id & 0x7F) as u8;
    let n = if node == 0 { None } else { Some(node) };
    match id {
        COB_NMT => (MsgClass::Nmt, None, "NMT".into()),
        COB_SYNC => (MsgClass::Sync, None, "SYNC".into()),
        0x081..=0x0FF => (MsgClass::Emcy, n, "EMCY".into()),
        COB_TIME => (MsgClass::Time, None, "TIME".into()),
        COB_LSS_SLAVE | COB_LSS_MASTER => (MsgClass::Lss, None, "LSS".into()),
        0x181..=0x57F if node != 0 => {
            let f = (id >> 7) as u8; // 3 = TPDO1, 4 = RPDO1, 5 = TPDO2 ...
            if f % 2 == 1 {
                (MsgClass::Tpdo, n, format!("TPDO{}", (f - 1) / 2))
            } else {
                (MsgClass::Rpdo, n, format!("RPDO{}", (f - 2) / 2))
            }
        }
        0x581..=0x5FF => (MsgClass::SdoResp, n, "SDO resp".into()),
        0x601..=0x67F => (MsgClass::SdoReq, n, "SDO req".into()),
        0x701..=0x77F => (MsgClass::Heartbeat, n, "Heartbeat".into()),
        _ => (MsgClass::Other, None, "".into()),
    }
}

/// Assigned dictionaries per node and the PDO lookup by COB-ID.
#[derive(Clone)]
///
/// The PDO lookup comes from the EDS defaults of each assigned node, unless
/// a PDO configuration read from the device was set for the node
/// (`set_node_pdos`): that one is used instead of the EDS defaults, also for
/// a node without an EDS.
pub struct DecodeContext {
    pub nodes: HashMap<u8, Arc<ObjectDictionary>>,
    overrides: HashMap<u8, Vec<PdoConfig>>,
    pdos: HashMap<u32, (u8, PdoConfig)>,
    /// User signals (0.3): their values follow the decoded text.
    user: Arc<Vec<crate::usersig::UserSignal>>,
    /// Extended frames are decoded as J1939 (on by default); off: raw.
    j1939: bool,
    /// The object notes (scaling, unit, bit names) of each node's EDS
    /// (behind an `Arc`: the context travels in bus commands).
    notes: Arc<HashMap<u8, Arc<ObjNotes>>>,
}

/// A mapped object of a known PDO of a node: where its value is in the
/// frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MappedObject {
    pub index: u16,
    pub sub: u8,
    pub cob_id: u32,
    /// The first bit of the field in the frame and its length.
    pub offset: u32,
    pub bits: u32,
    pub tpdo: bool,
    /// "TPDO1", "RPDO2".
    pub label: String,
}

impl Default for DecodeContext {
    fn default() -> Self {
        DecodeContext::new(HashMap::new())
    }
}

fn put_pdo(pdos: &mut HashMap<u32, (u8, PdoConfig)>, node: u8, c: PdoConfig) {
    if c.extended || c.mapping.is_empty() {
        return;
    }
    match pdos.get(&c.cob_id) {
        Some((_, old)) if old.valid || !c.valid => {}
        _ => {
            pdos.insert(c.cob_id, (node, c));
        }
    }
}

impl DecodeContext {
    pub fn new(nodes: HashMap<u8, Arc<ObjectDictionary>>) -> Self {
        let mut c = DecodeContext { nodes, overrides: HashMap::new(), pdos: HashMap::new(), user: Arc::default(), j1939: true, notes: Arc::default() };
        c.rebuild();
        c
    }

    fn rebuild(&mut self) {
        let mut pdos: HashMap<u32, (u8, PdoConfig)> = HashMap::new();
        let mut ids: Vec<u8> = self.nodes.keys().copied().filter(|n| !self.overrides.contains_key(n)).collect();
        ids.sort_unstable();
        for node in ids {
            for c in configs_from_od(&self.nodes[&node], node) {
                put_pdo(&mut pdos, node, c);
            }
        }
        // Read configurations win over EDS defaults.
        let mut read: HashMap<u32, (u8, PdoConfig)> = HashMap::new();
        let mut ids: Vec<u8> = self.overrides.keys().copied().collect();
        ids.sort_unstable();
        for node in ids {
            for c in &self.overrides[&node] {
                put_pdo(&mut read, node, c.clone());
            }
        }
        pdos.extend(read);
        self.pdos = pdos;
    }

    /// Replace the assigned dictionaries (keeps the read PDO configurations).
    pub fn set_nodes(&mut self, nodes: HashMap<u8, Arc<ObjectDictionary>>) {
        self.nodes = nodes;
        self.rebuild();
    }

    /// Decode the PDOs of `node` with this configuration (read from the device).
    pub fn set_node_pdos(&mut self, node: u8, pdos: Vec<PdoConfig>) {
        self.overrides.insert(node, pdos);
        self.rebuild();
    }

    /// Back to the EDS defaults for `node`.
    pub fn clear_node_pdos(&mut self, node: u8) {
        if self.overrides.remove(&node).is_some() {
            self.rebuild();
        }
    }

    /// The user signals whose values the decoded text shows.
    pub fn set_user_signals(&mut self, v: Arc<Vec<crate::usersig::UserSignal>>) {
        self.user = v;
    }

    pub fn user_signals(&self) -> &Arc<Vec<crate::usersig::UserSignal>> {
        &self.user
    }

    /// Decode extended frames as J1939 (true) or as raw frames.
    pub fn set_j1939(&mut self, on: bool) {
        self.j1939 = on;
    }

    pub fn j1939(&self) -> bool {
        self.j1939
    }

    /// The read PDO configuration set for `node`.
    pub fn node_pdos(&self, node: u8) -> Option<&[PdoConfig]> {
        self.overrides.get(&node).map(|v| v.as_slice())
    }

    /// Nodes with a read PDO configuration, sorted.
    pub fn nodes_with_read_pdos(&self) -> Vec<u8> {
        let mut v: Vec<u8> = self.overrides.keys().copied().collect();
        v.sort_unstable();
        v
    }

    /// Data type of an object of the node's assigned EDS.
    pub fn entry_type(&self, node: u8, index: u16, sub: u8) -> Option<DataType> {
        self.dtype_of(Some(node), index, sub)
    }

    pub fn pdo(&self, cob: u32) -> Option<&(u8, PdoConfig)> {
        self.pdos.get(&cob)
    }

    /// The object notes of each node (replaces the old ones).
    pub fn set_notes(&mut self, notes: HashMap<u8, Arc<ObjNotes>>) {
        self.notes = Arc::new(notes);
    }

    /// The notes of an object of a node.
    pub fn note(&self, node: u8, index: u16, sub: u8) -> Option<&ObjNote> {
        self.notes.get(&node)?.get(index, sub)
    }

    /// The text of a PDO field of an object of `node` (`raw`, `bits` long):
    /// the notes text (bit names, scaling, see `objnotes::note_text`), else
    /// the plain number as before.
    pub fn field_text(&self, node: u8, index: u16, sub: u8, raw: u64, bits: u32) -> String {
        self.note_field_text(node, index, sub, raw, bits).unwrap_or_else(|| signal_value(self.dtype_of(Some(node), index, sub), raw, bits))
    }

    /// The notes text of a PDO field (`None`: the object has no notes
    /// text, see `objnotes::note_text`).
    pub fn note_field_text(&self, node: u8, index: u16, sub: u8, raw: u64, bits: u32) -> Option<String> {
        let note = self.note(node, index, sub);
        if note.is_none() && !(index == 0x1001 && sub == 0) {
            return None;
        }
        let dt = self.dtype_of(Some(node), index, sub);
        crate::objnotes::note_text(dt, index, sub, &crate::objnotes::pdo_bytes(dt, raw, bits), note)
    }

    /// The mapped objects of the known PDOs of `node` (TPDOs and RPDOs, in
    /// COB-ID order; dummy entries left out).
    pub fn mapped_objects(&self, node: u8) -> Vec<MappedObject> {
        let mut cobs: Vec<u32> = self.pdos.iter().filter(|(_, (n, _))| *n == node).map(|(c, _)| *c).collect();
        cobs.sort_unstable();
        let mut v = Vec::new();
        for cob in cobs {
            let (_, cfg) = &self.pdos[&cob];
            let mut off = 0u32;
            for m in &cfg.mapping {
                let bits = m.bits as u32;
                if !m.is_dummy() && bits > 0 {
                    v.push(MappedObject { index: m.index, sub: m.sub, cob_id: cob, offset: off, bits, tpdo: cfg.kind == PdoKind::Tpdo, label: cfg.label() });
                }
                off += bits;
            }
        }
        v
    }

    fn name_of(&self, node: Option<u8>, index: u16, sub: u8) -> Option<String> {
        self.nodes.get(&node?)?.name_of(index, sub)
    }

    fn dtype_of(&self, node: Option<u8>, index: u16, sub: u8) -> Option<DataType> {
        self.nodes.get(&node?)?.entry(index, sub)?.dtype()
    }
}

pub fn decode(f: &CanFrame, ctx: &DecodeContext) -> Decoded {
    let mut d = decode_frame(f, ctx);
    push_user_text(f, ctx, &mut d.text);
    d
}

/// Append the values of the user signals that match `f`.
fn push_user_text(f: &CanFrame, ctx: &DecodeContext, text: &mut String) {
    if !f.rtr && !ctx.user.is_empty() {
        for s in ctx.user.iter().filter(|s| s.matches_frame(f.id, f.extended, ctx.j1939)) {
            if let Some(t) = s.text(f.payload()) {
                if !text.is_empty() {
                    text.push_str(if text.ends_with(';') { " " } else { "; " });
                }
                text.push_str(&t);
            }
        }
    }
}

/// The Decoded text of a Messages row: `PGN n NAME  SA n` for a J1939
/// frame, else the Trace text; with the user-signal values.
pub fn row_text(f: &CanFrame, ctx: &DecodeContext) -> String {
    match j1939_id(f, ctx) {
        Some(j) => {
            let mut t = format!("{}  SA {}", crate::j1939::pgn_text(j.pgn()), j.sa);
            push_user_text(f, ctx, &mut t);
            t
        }
        None => decode(f, ctx).text,
    }
}

/// The J1939 fields of `f` when the context decodes it as J1939.
pub fn j1939_id(f: &CanFrame, ctx: &DecodeContext) -> Option<J1939Id> {
    if ctx.j1939 {
        J1939Id::parse(f.id, f.extended)
    } else {
        None
    }
}

fn decode_frame(f: &CanFrame, ctx: &DecodeContext) -> Decoded {
    if let Some(j) = j1939_id(f, ctx) {
        let text = if f.rtr { format!("{}  RTR", crate::j1939::pgn_text(j.pgn())) } else { crate::j1939::frame_text(&j, f.payload(), None) };
        return Decoded { class: MsgClass::J1939, node: Some(j.sa), label: "J1939".to_string(), text };
    }
    if !f.extended {
        if let Some((node, cfg)) = ctx.pdo(f.id) {
            let class = if cfg.kind == PdoKind::Tpdo { MsgClass::Tpdo } else { MsgClass::Rpdo };
            return Decoded { class, node: Some(*node), label: cfg.label(), text: pdo_text(f, *node, cfg, ctx) };
        }
    }
    let (class, node, label) = classify(f.id, f.extended);
    let d = f.payload();
    let text = match class {
        MsgClass::Nmt => nmt_text(d),
        MsgClass::Sync => match d.len() {
            0 => "SYNC".to_string(),
            _ => format!("SYNC counter {}", d[0]),
        },
        MsgClass::Emcy => emcy_text(d),
        MsgClass::Time => time_text(d),
        MsgClass::Tpdo | MsgClass::Rpdo => {
            if f.rtr {
                format!("{label} RTR")
            } else {
                format!("{label} node {}", node.unwrap_or(0))
            }
        }
        MsgClass::SdoResp | MsgClass::SdoReq => sdo_text(f, class == MsgClass::SdoReq, node, ctx),
        MsgClass::Heartbeat => {
            if f.rtr {
                "Node guarding request".to_string()
            } else if d.is_empty() {
                "Heartbeat (no data)".to_string()
            } else {
                let st = NodeState::from_byte(d[0]);
                let mut s = if st == NodeState::BootUp { "Boot-up".to_string() } else { format!("Heartbeat {}", st.label()) };
                if d[0] & 0x80 != 0 {
                    s.push_str(" (toggle 1)");
                }
                s
            }
        }
        MsgClass::Lss => super::lss::lss_text(f.id == COB_LSS_MASTER, d),
        MsgClass::J1939 | MsgClass::Other => String::new(),
    };
    Decoded { class, node, label, text }
}

fn nmt_text(d: &[u8]) -> String {
    if d.len() < 2 {
        return "NMT (short frame)".to_string();
    }
    let target = if d[1] == 0 { "all nodes".to_string() } else { format!("node {}", d[1]) };
    match NmtCommand::from_code(d[0]) {
        Some(c) => format!("NMT {} {}", c.label(), target),
        None => format!("NMT command 0x{:02X} {}", d[0], target),
    }
}

/// The EMCY error codes of CiA 301 with a full-code text.
const EMCY_CODES: &[(u16, &str)] = &[
    (0x0000, "Error reset / no error"),
    (0x8110, "CAN overrun (objects lost)"),
    (0x8120, "CAN in error passive mode"),
    (0x8130, "Life guard or heartbeat error"),
    (0x8140, "Recovered from bus off"),
    (0x8150, "CAN-ID collision"),
    (0x8210, "PDO not processed (length error)"),
    (0x8220, "PDO length exceeded"),
    (0x8230, "DAM MPDO not processed (destination object not available)"),
    (0x8240, "Unexpected SYNC data length"),
    (0x8250, "RPDO time-out"),
];

/// The EMCY error classes of CiA 301 (high byte of the code).
const EMCY_CLASSES: &[(u8, &str)] = &[
    (0x10, "Generic error"),
    (0x20, "Current"),
    (0x21, "Current, device input side"),
    (0x22, "Current inside the device"),
    (0x23, "Current, device output side"),
    (0x30, "Voltage"),
    (0x31, "Mains voltage"),
    (0x32, "Voltage inside the device"),
    (0x33, "Output voltage"),
    (0x40, "Temperature"),
    (0x41, "Ambient temperature"),
    (0x42, "Device temperature"),
    (0x50, "Device hardware"),
    (0x60, "Device software"),
    (0x61, "Internal software"),
    (0x62, "User software"),
    (0x63, "Data set"),
    (0x70, "Additional modules"),
    (0x80, "Monitoring"),
    (0x81, "Communication"),
    (0x82, "Protocol error"),
    (0x90, "External error"),
    (0xF0, "Additional functions"),
    (0xFF, "Device specific"),
];

/// Text for an EMCY error code (CiA 301): the full code, else the class
/// (high byte), else the 0xN0 class of the high byte, else "Unknown".
pub fn emcy_code_text(code: u16) -> &'static str {
    if let Some((_, t)) = EMCY_CODES.iter().find(|(c, _)| *c == code) {
        return t;
    }
    let class = |c: u8| EMCY_CLASSES.iter().find(|(x, _)| *x == c).map(|(_, t)| *t);
    let hi = (code >> 8) as u8;
    class(hi).or_else(|| class(hi & 0xF0)).unwrap_or("Unknown")
}

/// Names of the bits of the error register (0x1001), bit 0 first.
pub const ERROR_REGISTER_BITS: [&str; 8] = ["generic", "current", "voltage", "temperature", "communication", "device profile", "reserved", "manufacturer"];

/// The names of the set bits of the error register (0x1001).
pub fn error_register_words(reg: u8) -> Vec<&'static str> {
    (0..8).filter(|i| reg & (1 << i) != 0).map(|i| ERROR_REGISTER_BITS[i]).collect()
}

/// Names of the set bits of the error register (0x1001), joined by "+".
pub fn error_register_text(reg: u8) -> String {
    error_register_words(reg).join("+")
}

fn emcy_text(d: &[u8]) -> String {
    if d.len() < 3 {
        return format!("EMCY (short frame) {}", types::hex_bytes(d));
    }
    let code = u16::from_le_bytes([d[0], d[1]]);
    let reg = d[2];
    let mut s = format!("EMCY 0x{code:04X} reg 0x{reg:02X} {}", emcy_code_text(code));
    let r = error_register_text(reg);
    if !r.is_empty() {
        s.push_str(&format!(" [{r}]"));
    }
    if d.len() > 3 {
        s.push_str(&format!(" mfr {}", types::hex_bytes(&d[3..])));
    }
    s
}

fn time_text(d: &[u8]) -> String {
    if d.len() < 6 {
        return "TIME (short frame)".to_string();
    }
    let ms = u32::from_le_bytes([d[0], d[1], d[2], d[3]]) & 0x0FFF_FFFF;
    let days = u16::from_le_bytes([d[4], d[5]]);
    let (h, m, s, milli) = (ms / 3_600_000, (ms / 60_000) % 60, (ms / 1000) % 60, ms % 1000);
    format!("TIME {h:02}:{m:02}:{s:02}.{milli:03} day {days} (since 1984-01-01)")
}

fn obj_ref(index: u16, sub: u8) -> String {
    format!("0x{index:04X}:{sub:02X}")
}

fn with_name(s: String, ctx: &DecodeContext, node: Option<u8>, index: u16, sub: u8) -> String {
    match ctx.name_of(node, index, sub) {
        Some(n) => format!("{s} ({n})"),
        None => s,
    }
}

fn expedited_value(ctx: &DecodeContext, node: Option<u8>, index: u16, sub: u8, data: &[u8]) -> String {
    match ctx.dtype_of(node, index, sub) {
        Some(dt) if dt.is_string() => format!("\"{}\"", types::format_value(Some(dt), data, DisplayMode::String)),
        Some(dt) if (dt.is_integer() || dt.is_float()) && dt.size().is_some_and(|n| n <= data.len()) => {
            types::format_value(Some(dt), data, DisplayMode::Hex)
        }
        _ => {
            let raw = types::le_u64(data);
            format!("0x{:0w$X}", raw, w = data.len() * 2)
        }
    }
}

fn sdo_text(f: &CanFrame, request: bool, node: Option<u8>, ctx: &DecodeContext) -> String {
    let d = f.data;
    if f.dlc < 1 {
        return "SDO (empty frame)".to_string();
    }
    let cs = d[0] >> 5;
    let index = u16::from_le_bytes([d[1], d[2]]);
    let sub = d[3];
    let r = obj_ref(index, sub);
    if cs == 4 {
        let code = u32::from_le_bytes([d[4], d[5], d[6], d[7]]);
        let who = if request { "client" } else { "server" };
        return with_name(format!("SDO abort by {who} {r} 0x{code:08X} {}", abort_text(code)), ctx, node, index, sub);
    }
    let seg_data = |d: &[u8; 8]| {
        let n = ((d[0] >> 1) & 0x07) as usize;
        let last = d[0] & 0x01 != 0;
        let bytes = &d[1..8 - n];
        (bytes.to_vec(), last, (d[0] >> 4) & 1)
    };
    if request {
        match cs {
            1 => {
                let e = d[0] & 0x02 != 0;
                let s = d[0] & 0x01 != 0;
                if e {
                    let len = if s { 4 - ((d[0] >> 2) & 3) as usize } else { 4 };
                    let v = expedited_value(ctx, node, index, sub, &d[4..4 + len]);
                    with_name(format!("SDO download req {r} = {v} ({len} bytes)"), ctx, node, index, sub)
                } else {
                    let size = if s { format!(", size {}", u32::from_le_bytes([d[4], d[5], d[6], d[7]])) } else { String::new() };
                    with_name(format!("SDO download req {r} segmented{size}"), ctx, node, index, sub)
                }
            }
            0 => {
                let (b, last, t) = seg_data(&d);
                format!("SDO download segment t={t} {} bytes \"{}\"{}", b.len(), types::ascii(&b), if last { " last" } else { "" })
            }
            2 => with_name(format!("SDO upload req {r}"), ctx, node, index, sub),
            3 => format!("SDO upload segment req t={}", (d[0] >> 4) & 1),
            5 => match d[0] & 0x03 {
                0 => with_name(format!("SDO block upload init {r} blksize {} pst {}{}", d[4], d[5], crc_flag(d[0])), ctx, node, index, sub),
                3 => "SDO block upload start".to_string(),
                2 => format!("SDO block upload ack seq {} blksize {}", d[1], d[2]),
                _ => "SDO block upload end resp".to_string(),
            },
            6 => {
                if d[0] & 0x01 == 0 {
                    with_name(format!("SDO block download init {r}{}{}", block_size_text(&d), crc_flag(d[0])), ctx, node, index, sub)
                } else {
                    block_end_text("download", &d)
                }
            }
            _ => format!("SDO request cs {cs}"),
        }
    } else {
        match cs {
            2 => {
                let e = d[0] & 0x02 != 0;
                let s = d[0] & 0x01 != 0;
                if e {
                    let len = if s { 4 - ((d[0] >> 2) & 3) as usize } else { 4 };
                    let v = expedited_value(ctx, node, index, sub, &d[4..4 + len]);
                    with_name(format!("SDO upload resp {r} = {v}"), ctx, node, index, sub)
                } else {
                    let size = if s { format!(", size {}", u32::from_le_bytes([d[4], d[5], d[6], d[7]])) } else { String::new() };
                    with_name(format!("SDO upload resp {r} segmented{size}"), ctx, node, index, sub)
                }
            }
            0 => {
                let (b, last, t) = seg_data(&d);
                format!("SDO upload segment t={t} {} bytes \"{}\"{}", b.len(), types::ascii(&b), if last { " last" } else { "" })
            }
            3 => with_name(format!("SDO download resp {r} OK"), ctx, node, index, sub),
            1 => format!("SDO download segment resp t={}", (d[0] >> 4) & 1),
            5 => match d[0] & 0x03 {
                0 => with_name(format!("SDO block download init resp {r} blksize {}{}", d[4], crc_flag(d[0])), ctx, node, index, sub),
                2 => format!("SDO block download ack seq {} blksize {}", d[1], d[2]),
                _ => "SDO block download end resp OK".to_string(),
            },
            6 => {
                if d[0] & 0x01 == 0 {
                    with_name(format!("SDO block upload init resp {r}{}{}", block_size_text(&d), crc_flag(d[0])), ctx, node, index, sub)
                } else {
                    block_end_text("upload", &d)
                }
            }
            _ => format!("SDO response cs {cs}"),
        }
    }
}

fn crc_flag(b0: u8) -> &'static str {
    if b0 & 0x04 != 0 {
        " CRC"
    } else {
        ""
    }
}

fn block_size_text(d: &[u8; 8]) -> String {
    if d[0] & 0x02 != 0 {
        format!(" size {}", u32::from_le_bytes([d[4], d[5], d[6], d[7]]))
    } else {
        String::new()
    }
}

fn block_end_text(dir: &str, d: &[u8; 8]) -> String {
    format!("SDO block {dir} end, {} bytes unused, CRC 0x{:04X}", (d[0] >> 2) & 7, u16::from_le_bytes([d[1], d[2]]))
}

#[derive(Clone, Copy, Debug, Default)]
struct BlockState {
    /// Client sends sub-block segments (block download).
    client_segs: bool,
    /// Server sends sub-block segments (block upload).
    server_segs: bool,
    /// The last segment of the transfer was seen; the next frame is the end.
    last_seen: bool,
}

/// Stateful SDO decoder that labels the sub-block segments of a block
/// transfer, which a single frame cannot tell from other SDO frames.
/// Feed it every frame in order (both directions).
#[derive(Clone, Debug, Default)]
pub struct SdoBlockTracker {
    nodes: HashMap<u8, BlockState>,
}

impl SdoBlockTracker {
    pub fn new() -> Self {
        SdoBlockTracker::default()
    }

    pub fn reset(&mut self) {
        self.nodes.clear();
    }

    /// Decode one frame (like `decode`), with the block state.
    pub fn decode(&mut self, f: &CanFrame, ctx: &DecodeContext) -> Decoded {
        let mut dec = decode(f, ctx);
        let request = dec.class == MsgClass::SdoReq;
        if !(request || dec.class == MsgClass::SdoResp) || f.dlc < 1 {
            return dec;
        }
        let Some(node) = dec.node else { return dec };
        let st = self.nodes.entry(node).or_default();
        let b0 = f.data[0];
        let seg_dir = if request { st.client_segs } else { st.server_segs };
        if seg_dir && !st.last_seen {
            let seq = b0 & 0x7F;
            let last = b0 & 0x80 != 0;
            let what = if request { "download" } else { "upload" };
            dec.text = format!("SDO block {what} segment seq {seq}{} {}", if last { " last" } else { "" }, types::hex_bytes(&f.data[1..8]));
            if last {
                st.last_seen = true;
            }
            return dec;
        }
        let cs = b0 >> 5;
        if cs == 4 {
            self.nodes.remove(&node);
            return dec;
        }
        match (request, cs) {
            // Client block download init: wait for the server's init resp.
            (true, 6) if b0 & 0x01 == 0 => *st = BlockState::default(),
            // Server block download init resp or ack: client sends segments.
            (false, 5) if b0 & 0x03 == 0 => *st = BlockState { client_segs: true, ..BlockState::default() },
            // After the ack of the last sub-block the end follows.
            (false, 5) if b0 & 0x03 == 2 => st.client_segs = !st.last_seen,
            (true, 6) if b0 & 0x01 == 1 => {
                self.nodes.remove(&node);
            }
            (false, 5) => {
                self.nodes.remove(&node);
            }
            // Block upload: client start or ack starts server segments.
            (true, 5) if b0 & 0x03 == 3 => *st = BlockState { server_segs: true, ..BlockState::default() },
            (true, 5) if b0 & 0x03 == 2 => st.server_segs = !st.last_seen,
            (true, 5) if b0 & 0x03 == 1 => {
                self.nodes.remove(&node);
            }
            (true, 5) => *st = BlockState::default(),
            (false, 6) if b0 & 0x01 == 1 => st.server_segs = false,
            _ => {}
        }
        dec
    }
}

/// Stateful J1939 decoder for the trace: a TP.DT shows "TP.DT n/N" and the
/// last packet of a complete message its PGN, size and DM1/DM2 faults,
/// which a single frame cannot tell. Feed it every frame in order (both
/// directions).
#[derive(Clone, Debug, Default)]
pub struct J1939Tracker {
    tp: TpReassembler,
}

impl J1939Tracker {
    pub fn new() -> Self {
        J1939Tracker::default()
    }

    pub fn reset(&mut self) {
        self.tp.reset();
    }

    /// Decode one frame (like `decode`), with the transport state.
    pub fn decode(&mut self, f: &CanFrame, ctx: &DecodeContext) -> Decoded {
        let mut d = decode(f, ctx);
        self.annotate(f, ctx, &mut d);
        d
    }

    /// Replace the text of a J1939 transport frame in `d` (a `decode` or
    /// `SdoBlockTracker::decode` result of `f`).
    pub fn annotate(&mut self, f: &CanFrame, ctx: &DecodeContext, d: &mut Decoded) {
        let Some(j) = j1939_id(f, ctx) else { return };
        let step = self.tp.on_frame(f);
        if f.rtr || !matches!(j.pgn(), PGN_TP_CM | PGN_TP_DT) {
            return;
        }
        let mut text = crate::j1939::frame_text(&j, f.payload(), Some(&step));
        push_user_text(f, ctx, &mut text);
        d.text = text;
    }
}

fn pdo_text(f: &CanFrame, node: u8, cfg: &PdoConfig, ctx: &DecodeContext) -> String {
    if f.rtr {
        return format!("{} RTR", cfg.label());
    }
    let od = ctx.nodes.get(&node);
    let data = f.payload();
    let mut parts: Vec<String> = Vec::new();
    let mut offset = 0u32;
    let mut short = false;
    for m in &cfg.mapping {
        let bits = m.bits as u32;
        if m.is_dummy() {
            offset += bits;
            continue;
        }
        let name = od
            .and_then(|o| o.entry(m.index, m.sub).map(|_| o.name_of(m.index, m.sub).unwrap_or_default()))
            .unwrap_or_else(|| obj_ref(m.index, m.sub));
        let Some(raw) = extract_bits(data, offset, bits) else {
            short = true;
            break;
        };
        offset += bits;
        parts.push(format!("{name} = {}", ctx.field_text(node, m.index, m.sub, raw, bits)));
    }
    let mut s = parts.join(", ");
    if short {
        if !s.is_empty() {
            s.push_str(", ");
        }
        s.push_str("(frame shorter than mapping)");
    }
    s
}

fn signal_value(dt: Option<DataType>, raw: u64, bits: u32) -> String {
    match dt {
        Some(DataType::Boolean) => (raw != 0).to_string(),
        Some(DataType::Real32) if bits == 32 => f32::from_bits(raw as u32).to_string(),
        Some(DataType::Real64) if bits == 64 => f64::from_bits(raw).to_string(),
        Some(t) if t.is_signed() && bits > 0 && bits < 64 => {
            let shift = 64 - bits;
            (((raw << shift) as i64) >> shift).to_string()
        }
        Some(t) if t.is_signed() => (raw as i64).to_string(),
        Some(t) if t.is_string() || t == DataType::OctetString => {
            let bytes: Vec<u8> = raw.to_le_bytes()[..(bits as usize).div_ceil(8)].to_vec();
            format!("\"{}\"", types::ascii(&bytes))
        }
        _ => raw.to_string(),
    }
}
