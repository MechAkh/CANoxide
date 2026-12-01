//! The commands. Each returns the fields of its JSON result or a
//! `CliError`; `monitor` and `watch` also write one JSON line per sample.

use super::{parse_node, spec, Args, CliError, CmdResult, Ctx, CLI_NAME};
#[cfg(not(target_os = "linux"))]
use canoxide::can::kvaser::KvaserAdapter;
#[cfg(not(target_os = "linux"))]
use canoxide::can::pcan::PcanAdapter;
#[cfg(not(target_os = "linux"))]
use canoxide::can::slcan;
#[cfg(not(target_os = "linux"))]
use canoxide::can::sontheim::SontheimAdapter;
use canoxide::can::CanAdapter;
use canoxide::can::{CanFrame, CanId};
use canoxide::canopen::decode::{j1939_id, DecodeContext, J1939Tracker, MsgClass, SdoBlockTracker};
use canoxide::canopen::lss::{bit_timing_index, LssCommand, LssError, LssIdentity, LssResult, DEFAULT_LSS_TIMEOUT_MS};
use canoxide::canopen::nmt::{nmt_frame, sync_frame, NmtCommand};
use canoxide::canopen::pdo::{
    configs_from_od, extract_bits, parse_map_entry, parse_pdo_name, plan_change, plan_enable, plan_enable_all, MapEntry, NodePdoConfig, PdoChange,
    PdoConfig, PdoKind, PdoReadOptions, PdoReadTask, DEFAULT_PDO_SCAN_STOP, MAX_PDOS,
};
use canoxide::canopen::pdocheck::{self, OtherPdo};
use canoxide::canopen::cia402::{self, Command, DriveStatus};
use canoxide::progdl::{self, ProgDlOptions, ProgDlTask};
use canoxide::signals::RawKind;
use canoxide::canopen::sdo::{SdoError, SdoRequest, StartOptions, TransferMode, MAX_BLOCK_SIZE};
use canoxide::canopen::task::{ReadsTask, SdoStep, SdoTask, StepsReport, StepsTask, TaskResult};
use canoxide::canopen::types::{self, format_value, hex_bytes, le_u64, parse_int, parse_text, DataType, DisplayMode, Value as TValue};
use canoxide::dcf::{readable_objects, DcfCommissioning, DcfCompareTask, DcfRestoreTask, ObjectAction, RestoreOptions};
use canoxide::edscheck::{CheckKind, EdsCheckOptions, EdsCheckTask, Severity};
use canoxide::eds::{self, ObjectDictionary};
use canoxide::emcy::{clear_history_step, error_history, error_history_task};
use canoxide::params::{restore_defaults, store_parameters, sub_name};
use canoxide::netinfo::{heartbeat_steps, NodeInfo, NodeInfoTask};
use canoxide::session::{download_from_file, upload_to_file, Ctl, FileTransferError, SessionError};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

// ---- helpers ----------------------------------------------------------

pub fn hex16(v: u16) -> String {
    format!("0x{v:04X}")
}

pub fn hex32(v: u32) -> String {
    format!("0x{v:08X}")
}

fn cob(v: u32) -> String {
    format!("0x{v:03X}")
}

/// The text form of a raw CAN ID in the JSON output: `0x` and the shared
/// form (3 digits standard, 8 digits extended).
fn can_id_text(c: CanId) -> String {
    format!("0x{c}")
}

/// A raw CAN ID argument (the shared parser: above 7FF, 8 digits or a
/// trailing `x` is extended).
fn parse_can_id(s: &str, what: &str) -> Result<CanId, CliError> {
    CanId::parse(s).map_err(|e| CliError::usage(format!("{what}: {e}")))
}

fn arg<'a>(pos: &'a [String], i: usize, what: &str) -> Result<&'a str, CliError> {
    pos.get(i).map(|s| s.as_str()).ok_or_else(|| CliError::usage(format!("missing argument: {what}")))
}

fn max_args(pos: &[String], n: usize) -> Result<(), CliError> {
    if pos.len() > n {
        return Err(CliError::usage(format!("unexpected argument '{}'", pos[n])));
    }
    Ok(())
}

fn parse_hex_u32(s: &str, what: &str) -> Result<u32, CliError> {
    let t = s.trim();
    let t = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    u32::from_str_radix(t, 16).map_err(|_| CliError::usage(format!("{what}: '{s}' is not a hex number")))
}

/// An index (hex, `0x` optional).
pub fn parse_index(s: &str) -> Result<u16, CliError> {
    let v = parse_hex_u32(s, "index")?;
    u16::try_from(v).map_err(|_| CliError::usage(format!("index '{s}' above 0xFFFF")))
}

/// `index[:sub]`: index hex, sub decimal or `0x` hex.
pub fn parse_obj(s: &str) -> Result<(u16, u8), CliError> {
    let (i, sub) = match s.split_once(':') {
        Some((i, sub)) => (i, Some(sub)),
        None => (s, None),
    };
    let index = parse_index(i)?;
    let sub = match sub {
        None => 0,
        Some(t) => match parse_int(t, false) {
            Some(x) if (0..=255).contains(&x) => x as u8,
            _ => return Err(CliError::usage(format!("sub-index '{t}' is not 0..255"))),
        },
    };
    Ok((index, sub))
}

pub fn parse_type(s: &str) -> Result<DataType, CliError> {
    use DataType::*;
    let l = s.trim().to_ascii_lowercase();
    let t = match l.as_str() {
        "bool" | "boolean" => Some(Boolean),
        "i8" | "int8" => Some(Integer8),
        "i16" | "int16" => Some(Integer16),
        "i24" | "int24" => Some(Integer24),
        "i32" | "int32" => Some(Integer32),
        "i40" => Some(Integer40),
        "i48" => Some(Integer48),
        "i56" => Some(Integer56),
        "i64" | "int64" => Some(Integer64),
        "u8" | "uint8" => Some(Unsigned8),
        "u16" | "uint16" => Some(Unsigned16),
        "u24" | "uint24" => Some(Unsigned24),
        "u32" | "uint32" => Some(Unsigned32),
        "u40" => Some(Unsigned40),
        "u48" => Some(Unsigned48),
        "u56" => Some(Unsigned56),
        "u64" | "uint64" => Some(Unsigned64),
        "f32" | "real32" | "float" => Some(Real32),
        "f64" | "real64" | "double" => Some(Real64),
        "string" | "str" | "visible_string" => Some(VisibleString),
        "unicode" | "unicode_string" => Some(UnicodeString),
        "octets" | "octet_string" => Some(OctetString),
        "domain" | "bytes" => Some(Domain),
        _ => None,
    };
    t.or_else(|| DataType::ALL.iter().copied().find(|d| d.name().eq_ignore_ascii_case(&l)))
        .or_else(|| parse_int(&l, false).and_then(|c| u16::try_from(c).ok()).and_then(DataType::from_code))
        .ok_or_else(|| CliError::usage(format!("--type: unknown data type '{s}'")))
}

fn parse_mode(a: &Args) -> Result<TransferMode, CliError> {
    match a.get("mode") {
        None => Ok(TransferMode::Auto),
        Some(m) => TransferMode::parse(m).ok_or_else(|| CliError::usage(format!("--mode: '{m}' is not auto, segmented or block"))),
    }
}

pub fn sess_err(e: SessionError) -> CliError {
    match e {
        SessionError::ListenOnly(w) => CliError::new("listen_only", format!("{w}: listen-only mode, nothing sent")),
        SessionError::Adapter(m) => CliError::new("adapter", m),
    }
}

pub fn sdo_err(e: &SdoError) -> CliError {
    let kind = match e {
        SdoError::ServerAbort(_) => "abort",
        SdoError::ClientAbort(_) => "protocol",
        SdoError::Timeout => "timeout",
        SdoError::Cancelled => "cancelled",
        SdoError::InvalidNode => "usage",
        SdoError::Busy => "device",
    };
    CliError { kind, message: e.to_string(), abort_code: e.abort_code(), detail: None }
}

fn ft_err(e: FileTransferError) -> CliError {
    match e {
        FileTransferError::Session(s) => sess_err(s),
        FileTransferError::Sdo(s) => sdo_err(&s),
        FileTransferError::Io(m) => CliError::new("file", m),
    }
}

fn lss_err(e: LssError) -> CliError {
    let kind = match &e {
        LssError::Timeout => "timeout",
        LssError::Refused { .. } | LssError::Busy => "device",
        LssError::Protocol(_) => "protocol",
        LssError::Cancelled => "cancelled",
        LssError::InvalidArgument(_) => "usage",
    };
    CliError::new(kind, e.to_string())
}

fn load_file_od(path: &str) -> Result<ObjectDictionary, CliError> {
    let od = eds::load(Path::new(path)).map_err(|e| CliError::new("file", format!("{path}: {e}")))?;
    if od.objects.is_empty() {
        return Err(CliError::new("eds", format!("{path}: no objects found (not an EDS/DCF?)")));
    }
    Ok(od)
}

/// A value as JSON: type, size, the typed value, hex, decimal and string
/// forms and the raw bytes.
fn value_json(dt: Option<DataType>, b: &[u8]) -> Map<String, Value> {
    let typed = match dt.and_then(|t| types::decode(t, b).ok()) {
        Some(TValue::Bool(x)) => json!(x),
        Some(TValue::Int(i)) => json!(i),
        Some(TValue::UInt(u)) => json!(u),
        Some(TValue::F32(f)) => json!(f as f64),
        Some(TValue::F64(f)) => json!(f),
        Some(TValue::Str(s)) => json!(s),
        Some(TValue::Bytes(x)) => json!(hex_bytes(&x)),
        None => json!(hex_bytes(b)),
    };
    let mut m = Map::new();
    m.insert("type".into(), json!(dt.map(|t| t.name())));
    m.insert("size".into(), json!(b.len()));
    m.insert("value".into(), typed);
    m.insert("hex".into(), json!(format_value(dt, b, DisplayMode::Hex)));
    m.insert("decimal".into(), json!(format_value(dt, b, DisplayMode::Decimal)));
    m.insert("string".into(), json!(format_value(dt, b, DisplayMode::String)));
    m.insert("raw".into(), json!(hex_bytes(b)));
    m
}

fn obj_head(node: u8, index: u16, sub: u8, od: Option<&ObjectDictionary>) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("node".into(), json!(node));
    m.insert("index".into(), json!(hex16(index)));
    m.insert("sub".into(), json!(sub));
    m.insert("name".into(), json!(od.and_then(|o| o.name_of(index, sub))));
    m
}

fn entry_type(od: Option<&ObjectDictionary>, index: u16, sub: u8) -> Option<DataType> {
    od.and_then(|o| o.entry(index, sub)).and_then(|e| e.dtype())
}

fn run_task(ctx: &mut Ctx, task: Box<dyn SdoTask>) -> Result<TaskResult, CliError> {
    let s = ctx.session()?;
    s.run_task(task, &mut Ctl::default()).map_err(sess_err)
}

fn internal() -> CliError {
    CliError::new("device", "internal error: unexpected task result")
}

fn pdo_json(c: &PdoConfig, od: Option<&ObjectDictionary>) -> Value {
    json!({
        "name": c.short_name(),
        "kind": c.kind.label(),
        "number": c.number,
        "cob_id": cob(c.cob_id),
        "valid": c.valid,
        "extended": c.extended,
        "rtr_allowed": c.rtr_allowed,
        "trans_type": c.trans_type,
        "inhibit_100us": c.inhibit_100us,
        "event_timer_ms": c.event_timer_ms,
        "sync_start": c.sync_start,
        "mapping": c.mapping.iter().map(|m| json!({
            "index": hex16(m.index),
            "sub": m.sub,
            "bits": m.bits,
            "name": od.and_then(|o| o.name_of(m.index, m.sub)),
        })).collect::<Vec<_>>(),
    })
}

fn node_pdo_json(cfg: &NodePdoConfig, od: Option<&ObjectDictionary>) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("node".into(), json!(cfg.node));
    m.insert("read_time".into(), json!(cfg.read_time));
    m.insert("read_time_text".into(), json!(cfg.read_time_text()));
    m.insert("complete".into(), json!(cfg.complete));
    m.insert("errors".into(), json!(cfg.errors));
    m.insert("pdos".into(), Value::Array(cfg.pdos.iter().map(|p| pdo_json(p, od)).collect()));
    m
}

fn step_json(s: &SdoStep) -> Value {
    json!({"what": s.what, "node": s.node, "index": hex16(s.index), "sub": s.sub, "data": hex_bytes(&s.data)})
}

fn steps_json(r: &StepsReport) -> Value {
    json!({
        "ok": r.ok,
        "cancelled": r.cancelled,
        "done": r.done.iter().map(|d| {
            let mut v = step_json(&d.step);
            v["ok"] = json!(d.ok);
            v["error"] = json!(d.error);
            v["abort_code"] = json!(d.abort_code.map(hex32));
            v
        }).collect::<Vec<_>>(),
        "not_run": r.not_run.iter().map(step_json).collect::<Vec<_>>(),
    })
}

/// Ok(out), or a device error that carries `out` as the detail.
fn finish_steps(r: &StepsReport, out: Map<String, Value>) -> CmdResult {
    if r.ok {
        return Ok(Value::Object(out));
    }
    let (msg, code) = match r.first_error() {
        Some(e) => (format!("{}: {}", e.step.what, e.error.clone().unwrap_or_default()), e.abort_code),
        None => ("cancelled".to_string(), None),
    };
    let kind = if code.is_some() { "abort" } else { "device" };
    Err(CliError { kind, message: msg, abort_code: code, detail: Some(Value::Object(out)) })
}

fn run_steps(ctx: &mut Ctx, label: &str, steps: Vec<SdoStep>, stop_on_error: bool) -> Result<StepsReport, CliError> {
    match run_task(ctx, Box::new(StepsTask::new(label, steps, stop_on_error)))? {
        TaskResult::Steps(r) => Ok(r),
        _ => Err(internal()),
    }
}

fn read_pdos(ctx: &mut Ctx, only: Option<(PdoKind, u16)>, stop: u16) -> Result<NodePdoConfig, CliError> {
    let node = ctx.node;
    let opts = PdoReadOptions { stop_after_missing: stop, max: MAX_PDOS, only };
    match run_task(ctx, Box::new(PdoReadTask::new(node, opts)))? {
        TaskResult::PdoConfig(c) => Ok(c),
        _ => Err(internal()),
    }
}

fn pdo_name(s: &str) -> Result<(PdoKind, u16), CliError> {
    parse_pdo_name(s).ok_or_else(|| CliError::usage(format!("'{s}' is not a PDO name (rpdo1..rpdo512, tpdo1..tpdo512)")))
}

/// Read one PDO from the node; an error when the node does not have it.
fn read_one_pdo(ctx: &mut Ctx, kind: PdoKind, n: u16) -> Result<PdoConfig, CliError> {
    let cfg = read_pdos(ctx, Some((kind, n)), DEFAULT_PDO_SCAN_STOP)?;
    cfg.get(kind, n).cloned().ok_or_else(|| {
        let e = if cfg.errors.is_empty() { String::new() } else { format!(" ({})", cfg.errors.join("; ")) };
        CliError::new("device", format!("{}{n} does not exist on node {}{e}", kind.label(), ctx.node))
    })
}

/// Nodes of `--nodes`, `--all` (a scan) or `--node`.
fn target_nodes(ctx: &mut Ctx, a: &Args) -> Result<Vec<u8>, CliError> {
    if a.flag("all") {
        if a.get("nodes").is_some() {
            return Err(CliError::usage("give --nodes or --all, not both"));
        }
        return Ok(scan_nodes(ctx, 1, 127, 100)?.into_iter().map(|(n, _)| n).collect());
    }
    match a.get("nodes") {
        Some(list) => list.split(',').map(|n| parse_node(n.trim(), "--nodes")).collect(),
        None => Ok(vec![ctx.node]),
    }
}

/// A node that answered a scan, with its 0x1000 read.
type ScanHit = (u8, Result<Vec<u8>, SdoError>);

/// Nodes that answer (data or abort) a read of 0x1000.
fn scan_nodes(ctx: &mut Ctx, from: u8, to: u8, wait_ms: u64) -> Result<Vec<ScanHit>, CliError> {
    let s = ctx.session()?;
    let mut found = Vec::new();
    for n in from..=to {
        let opts = StartOptions { mode: TransferMode::Auto, timeout_ms: Some(wait_ms), abort_on_timeout: false };
        let o = s.sdo(n, SdoRequest::Upload { index: 0x1000, sub: 0 }, opts).map_err(sess_err)?;
        match o.result {
            Err(SdoError::Timeout) => {}
            r => found.push((n, r)),
        }
    }
    Ok(found)
}

// ---- dispatch -----------------------------------------------------------

/// `help` at the top level: usage text, or the schema with --json.
pub fn help(rest: &[String], a: &Args, out: &mut dyn Write) -> i32 {
    match help_value(rest, a) {
        Ok(Value::String(t)) => {
            let _ = out.write_all(t.as_bytes());
            0
        }
        Ok(v) => {
            let _ = writeln!(out, "{v}");
            0
        }
        Err(e) => {
            let code = e.exit_code();
            let _ = writeln!(out, "{}", e.to_json());
            code
        }
    }
}

fn help_value(rest: &[String], a: &Args) -> Result<Value, CliError> {
    let version = canoxide::VERSION;
    if rest.is_empty() {
        return Ok(if a.flag("json") { spec::schema(CLI_NAME, version) } else { Value::String(spec::usage_text(CLI_NAME, version)) });
    }
    let name = rest.join(" ").to_ascii_lowercase();
    let c = spec::find(&name).ok_or_else(|| CliError::usage(format!("help: unknown command '{name}'")))?;
    if a.flag("json") {
        let all = spec::schema(CLI_NAME, version);
        let one = all["commands"].as_array().and_then(|v| v.iter().find(|x| x["name"] == c.name)).cloned().unwrap_or(Value::Null);
        return Ok(one);
    }
    Ok(Value::String(spec::command_text(c)))
}

pub fn dispatch(ctx: &mut Ctx, name: &str, pos: &[String], a: &Args, out: &mut dyn Write) -> CmdResult {
    match name {
        "help" => {
            let v = help_value(pos, a)?;
            Ok(match v {
                Value::String(t) => json!({ "text": t }),
                v => json!({ "schema": v }),
            })
        }
        "version" => {
            max_args(pos, 0)?;
            Ok(json!({"name": CLI_NAME, "version": canoxide::VERSION}))
        }
        "adapters" => adapters(ctx, pos),
        "eds info" => eds_info(pos),
        "eds objects" => eds_objects(pos),
        "eds pdos" => eds_pdos(ctx, pos),
        "dbc info" => dbc_info(pos),
        "j1939 decode-id" => j1939_decode_id(pos),
        "scan" => scan(ctx, pos, a),
        "info" => info(ctx, pos, a),
        "sdo read" => sdo_read(ctx, pos, a),
        "sdo write" => sdo_write(ctx, pos, a),
        "od dump" => od_dump(ctx, pos),
        "nmt" => nmt(ctx, pos, a),
        "sync" => {
            max_args(pos, 0)?;
            ctx.session()?.send(sync_frame()).map_err(sess_err)?;
            Ok(json!({"sent": 1, "id": cob(0x080)}))
        }
        "send" => send(ctx, pos, a),
        "monitor" => monitor(ctx, pos, a, out),
        "pdo read" => pdo_read(ctx, pos, a),
        "pdo enable" => pdo_enable(ctx, pos, true),
        "pdo disable" => pdo_enable(ctx, pos, false),
        "pdo set" => pdo_set(ctx, pos, a),
        "pdo map" => pdo_map(ctx, pos, a),
        "heartbeat set" => heartbeat_set(ctx, pos, a),
        "watch" => watch(ctx, pos, a, out),
        n if n.starts_with("lss ") => lss(ctx, &n[4..], pos, a),
        "dcf save" => dcf_save(ctx, pos, a),
        "dcf restore" => dcf_restore(ctx, pos, a),
        "dcf compare" => dcf_compare(ctx, pos, a),
        "check" => check(ctx, pos, a),
        "emcy history" => emcy_history(ctx, pos),
        "emcy clear" => emcy_clear(ctx, pos),
        "store" => store_restore(ctx, pos, a, false),
        "restore-defaults" => store_restore(ctx, pos, a, true),
        "program info" => program_info(ctx, pos, a),
        "program download" => program_download(ctx, pos, a),
        "drive status" => drive_status(ctx, pos),
        "drive command" => drive_command(ctx, pos, a),
        other => Err(CliError::usage(format!("'{other}' cannot run here"))),
    }
}

// ---- commands ---------------------------------------------------------

#[cfg(not(target_os = "linux"))]
fn adapters(ctx: &mut Ctx, pos: &[String]) -> CmdResult {
    max_args(pos, 0)?;
    let mut list = vec![json!({
        "name": "sim",
        "description": "Built-in simulated CANopen node (the default). Its state lives as long as the process; use `shell` for multi-step work.",
    })];
    let mut pcan = json!({
        "name": "pcan",
        "description": "PEAK PCAN-USB through PCANBasic.dll. Channels are listed with --adapter pcan (the driver is asked; no channel is opened).",
    });
    let canfox_asked = ctx.g.adapter == "canfox";
    let kvaser_asked = ctx.g.adapter == "kvaser";
    let slcan_asked = ctx.g.adapter == "slcan";
    if !ctx.is_sim() && !canfox_asked && !kvaser_asked && !slcan_asked {
        let mut a = PcanAdapter::load().map_err(|e| CliError::new("adapter", format!("PCAN driver: {e}")))?;
        let ch = a.list_channels().map_err(|e| CliError::new("adapter", format!("PCAN driver: {e}")))?;
        pcan["channels"] = Value::Array(
            ch.iter()
                .map(|c| {
                    let usb = canoxide::can::pcan::PCAN_USB_CHANNELS.iter().position(|&h| h as u32 == c.handle).map(|i| format!("usb{}", i + 1));
                    json!({"name": usb, "handle": format!("0x{:02X}", c.handle), "label": c.name, "available": c.available})
                })
                .collect(),
        );
    }
    list.push(pcan);
    let mut canfox = json!({
        "name": "canfox",
        "description": "ifm CANfox through the Sontheim MT-API (SIECA164.DLL). --channel is the net number (default 105). Nets are listed with --adapter canfox (the driver is asked; no net is opened).",
    });
    if canfox_asked {
        let mut a = SontheimAdapter::load().map_err(|e| CliError::new("adapter", format!("CANfox driver: {e}")))?;
        let ch = a.list_channels().map_err(|e| CliError::new("adapter", format!("CANfox driver: {e}")))?;
        canfox["channels"] = Value::Array(ch.iter().map(|c| json!({"net": c.handle, "label": c.name, "available": c.available})).collect());
    }
    list.push(canfox);
    let mut kvaser = json!({
        "name": "kvaser",
        "description": "Kvaser through CANlib (canlib32.dll). --channel is the CANlib channel number (default 0); virtual channels work. Channels are listed with --adapter kvaser (the driver is asked; no channel is opened). Not tested on hardware.",
    });
    if kvaser_asked {
        let mut a = KvaserAdapter::load().map_err(|e| CliError::new("adapter", format!("Kvaser driver: {e}")))?;
        let ch = a.list_channels().map_err(|e| CliError::new("adapter", format!("Kvaser driver: {e}")))?;
        kvaser["channels"] = Value::Array(ch.iter().map(|c| json!({"channel": c.handle, "label": c.name})).collect());
    }
    list.push(kvaser);
    let mut slcan = json!({
        "name": "slcan",
        "description": "SLCAN (Lawicel ASCII: CANable, CANUSB, USBtin, network gateways). --channel COM<n> or host:port (TCP). COM ports are listed with --adapter slcan (from the registry; no port is opened). Not tested on hardware.",
    });
    if slcan_asked {
        slcan["ports"] = Value::Array(slcan::list_com_ports().into_iter().map(Value::String).collect());
    }
    list.push(slcan);
    Ok(json!({ "adapters": list }))
}

/// Linux: the simulator, SocketCAN and SLCAN over TCP (PEAK, CANfox, Kvaser
/// and SLCAN on a COM port need Windows). No driver is asked, nothing is
/// opened; with `--adapter socketcan` the CAN interfaces of sysfs are listed.
#[cfg(target_os = "linux")]
fn adapters(ctx: &mut Ctx, pos: &[String]) -> CmdResult {
    max_args(pos, 0)?;
    let mut socketcan = json!({
        "name": "socketcan",
        "description": "A SocketCAN interface of the kernel (can0, vcan0): PEAK, Kvaser and other adapters with a Linux driver. --channel is the interface name, no default. This program never changes an interface: set the bit rate yourself (sudo ip link set can0 up type can bitrate 250000). Without --bitrate the bit rate of the interface is used; a --bitrate that differs from it is a usage error. With --listen-only this program sends nothing, but the controller still acknowledges frames unless the interface is in listen-only mode. Interfaces are listed with --adapter socketcan, with their kind, bit rate and listen-only mode (read with ip; nothing is opened). Tested on vcan and on a PEAK PCAN-USB (send and receive); the error states and other adapters are not tested.",
    });
    if ctx.g.adapter == "socketcan" {
        let mut a = canoxide::can::socketcan::SocketCanAdapter::new();
        let list = a.list_channels().map_err(|e| CliError::new("adapter", e.0))?;
        // The state of each interface from `ip` (no root); null fields when
        // it cannot be read.
        socketcan["interfaces"] = Value::Array(
            list.iter()
                .map(|c| {
                    let st = canoxide::can::socketcan::read_state(&c.name);
                    json!({
                        "name": c.name,
                        "index": c.handle,
                        "up": c.available,
                        "kind": st.as_ref().map(|s| s.kind.clone()).filter(|k| !k.is_empty()),
                        "bitrate": st.as_ref().and_then(|s| s.bitrate),
                        "listen_only": st.as_ref().filter(|s| s.is_can()).map(|s| s.listen_only),
                    })
                })
                .collect(),
        );
    }
    let list = vec![
        json!({
            "name": "sim",
            "description": "Built-in simulated CANopen node (the default). Its state lives as long as the process; use `shell` for multi-step work.",
        }),
        socketcan,
        json!({
            "name": "slcan",
            "description": "SLCAN (Lawicel ASCII) network gateway over TCP. --channel host:port. Not tested on hardware.",
        }),
    ];
    Ok(json!({ "adapters": list }))
}

fn kv(pairs: &[(String, String)]) -> Value {
    Value::Object(pairs.iter().map(|(k, v)| (k.clone(), json!(v))).collect())
}

fn eds_info(pos: &[String]) -> CmdResult {
    max_args(pos, 1)?;
    let path = arg(pos, 0, "<file>")?;
    let od = load_file_od(path)?;
    Ok(json!({
        "file": path,
        "objects": od.objects.len(),
        "entries": od.entry_count(),
        "is_dcf": od.is_dcf,
        "node_id": od.node_id,
        "baudrate_kbit": od.baudrate_kbit,
        "file_info": kv(&od.file_info),
        "device_info": kv(&od.device_info),
        "warnings": od.warnings,
    }))
}

fn dbc_info(pos: &[String]) -> CmdResult {
    max_args(pos, 1)?;
    let path = arg(pos, 0, "<file>")?;
    let imp = canoxide::dbc::load(Path::new(path)).map_err(|e| CliError::new("file", e))?;
    let messages: Vec<Value> = imp
        .messages
        .iter()
        .map(|m| {
            let sigs: Vec<Value> = m
                .signals
                .iter()
                .map(|s| {
                    json!({
                        "name": s.name,
                        "start_bit": s.start_bit,
                        "bits": s.bits,
                        "byte_order": if s.big_endian { "motorola" } else { "intel" },
                        "kind": match s.kind { RawKind::Unsigned => "unsigned", RawKind::Signed => "signed", RawKind::Float => "float32" },
                        "factor": s.factor,
                        "offset": s.offset,
                        "unit": s.unit,
                    })
                })
                .collect();
            json!({
                "id": can_id_text(CanId::new(m.id, m.extended)),
                "extended": m.extended,
                "name": m.name,
                "dlc": m.dlc,
                "signals": sigs,
            })
        })
        .collect();
    Ok(json!({
        "file": path,
        "messages": messages,
        "message_count": imp.messages.len(),
        "signals": imp.signal_count(),
        "multiplexed": imp.multiplexed,
        "skipped": imp.skipped,
    }))
}

fn eds_objects(pos: &[String]) -> CmdResult {
    max_args(pos, 1)?;
    let path = arg(pos, 0, "<file>")?;
    let od = load_file_od(path)?;
    let mut list = Vec::new();
    for o in od.objects.values() {
        for e in o.subs.values() {
            list.push(json!({
                "index": hex16(o.index),
                "sub": e.sub,
                "name": od.name_of(o.index, e.sub),
                "type": e.dtype().map(|t| t.name().to_string()).unwrap_or_else(|| types::type_name(e.data_type)),
                "access": e.access.label(),
                "default": e.default,
                "value": e.param_value,
                "low": e.low,
                "high": e.high,
                "pdo_mapping": e.pdo_mapping,
            }));
        }
    }
    Ok(json!({"file": path, "count": list.len(), "objects": list}))
}

fn eds_pdos(ctx: &mut Ctx, pos: &[String]) -> CmdResult {
    max_args(pos, 1)?;
    let path = arg(pos, 0, "<file>")?;
    let od = load_file_od(path)?;
    let node = od.node_id.filter(|_| od.is_dcf).unwrap_or(ctx.node);
    let pdos: Vec<Value> = configs_from_od(&od, node).iter().map(|p| pdo_json(p, Some(&od))).collect();
    Ok(json!({"file": path, "node": node, "pdos": pdos}))
}

fn scan(ctx: &mut Ctx, pos: &[String], a: &Args) -> CmdResult {
    max_args(pos, 0)?;
    let from = a.get("from").map(|s| parse_node(s, "--from")).transpose()?.unwrap_or(1);
    let to = a.get("to").map(|s| parse_node(s, "--to")).transpose()?.unwrap_or(127);
    if from > to {
        return Err(CliError::usage("--from is above --to"));
    }
    let wait = a.num::<u64>("scan-timeout")?.unwrap_or(100).clamp(10, 10_000);
    let found = scan_nodes(ctx, from, to, wait)?;
    let mut nodes = Vec::new();
    let mut errors = Vec::new();
    for (n, r) in found {
        match r {
            Ok(d) => nodes.push(json!({"node": n, "device_type": hex32(le_u64(&d) as u32)})),
            Err(e) if e.abort_code().is_some() => nodes.push(json!({"node": n, "device_type": null, "abort_code": e.abort_code().map(hex32)})),
            Err(e) => errors.push(json!({"node": n, "error": e.to_string()})),
        }
    }
    Ok(json!({"from": from, "to": to, "found": nodes.len(), "nodes": nodes, "errors": errors}))
}

fn node_info_json(i: &NodeInfo) -> Value {
    let h = |v: Option<u32>| v.map(hex32);
    json!({
        "node": i.node,
        "state": i.state,
        "device_type": h(i.device_type),
        "error_register": i.error_register.map(|r| format!("0x{r:02X}")),
        "vendor_id": h(i.vendor_id),
        "product_code": h(i.product_code),
        "revision": h(i.revision),
        "serial": h(i.serial),
        "device_name": i.device_name,
        "last_emcy": i.last_emcy.as_ref().map(|e| json!({"code": format!("0x{:04X}", e.code), "register": format!("0x{:02X}", e.register), "text": e.text, "data": hex_bytes(&e.data)})),
        "read_errors": i.read_errors,
    })
}

fn info(ctx: &mut Ctx, pos: &[String], a: &Args) -> CmdResult {
    max_args(pos, 0)?;
    let nodes = target_nodes(ctx, a)?;
    let infos = match run_task(ctx, Box::new(NodeInfoTask::new(&nodes)))? {
        TaskResult::NodeInfo(v) => v,
        _ => return Err(internal()),
    };
    if let Some(s) = ctx.session.as_mut() {
        for f in s.take_frames() {
            ctx.overview.on_frame(&f);
        }
    }
    let mut list = Vec::new();
    for i in &infos {
        ctx.overview.merge(i);
        if let Some(n) = ctx.overview.get(i.node) {
            list.push(node_info_json(n));
        }
    }
    Ok(json!({"nodes": list}))
}

fn sdo_read(ctx: &mut Ctx, pos: &[String], a: &Args) -> CmdResult {
    max_args(pos, 1)?;
    let (index, sub) = parse_obj(arg(pos, 0, "<index>[:sub]")?)?;
    let od = ctx.dict();
    let dt = match a.get("type") {
        Some(t) => Some(parse_type(t)?),
        None => entry_type(od.as_deref(), index, sub),
    };
    let mode = parse_mode(a)?;
    let bs = a.num::<u8>("block-size")?;
    if bs.is_some_and(|b| b == 0 || b > MAX_BLOCK_SIZE) {
        return Err(CliError::usage("--block-size must be 1..127"));
    }
    let node = ctx.node;
    let mut m = obj_head(node, index, sub, od.as_deref());
    let s = ctx.session()?;
    if let Some(b) = bs {
        s.sdo.block_size = b;
    }
    if let Some(p) = a.get("out") {
        let n = upload_to_file(s, node, index, sub, StartOptions::mode(mode), Path::new(p), &mut Ctl::default()).map_err(ft_err)?;
        m.insert("mode".into(), json!(mode.label()));
        m.insert("file".into(), json!(p));
        m.insert("size".into(), json!(n));
        return Ok(Value::Object(m));
    }
    let o = s.sdo(node, SdoRequest::Upload { index, sub }, StartOptions::mode(mode)).map_err(sess_err)?;
    let data = o.result.map_err(|e| sdo_err(&e))?;
    m.insert("mode".into(), json!(mode.label()));
    m.extend(value_json(dt, &data));
    Ok(Value::Object(m))
}

fn sdo_write(ctx: &mut Ctx, pos: &[String], a: &Args) -> CmdResult {
    let (index, sub) = parse_obj(arg(pos, 0, "<index>[:sub]")?)?;
    let od = ctx.dict();
    let entry = od.as_deref().and_then(|o| o.entry(index, sub)).cloned();
    let dt = match a.get("type") {
        Some(t) => Some(parse_type(t)?),
        None => entry.as_ref().and_then(|e| e.dtype()),
    };
    let mode = parse_mode(a)?;
    let bs = a.num::<u8>("block-size")?;
    if bs.is_some_and(|b| b == 0 || b > MAX_BLOCK_SIZE) {
        return Err(CliError::usage("--block-size must be 1..127"));
    }
    let node = ctx.node;
    let mut m = obj_head(node, index, sub, od.as_deref());
    m.insert("mode".into(), json!(mode.label()));
    if let Some(p) = a.get("in") {
        max_args(pos, 1)?;
        let s = ctx.session()?;
        if let Some(b) = bs {
            s.sdo.block_size = b;
        }
        let n = download_from_file(s, node, index, sub, StartOptions::mode(mode), Path::new(p), &mut Ctl::default()).map_err(ft_err)?;
        m.insert("file".into(), json!(p));
        m.insert("size".into(), json!(n));
        m.insert("written".into(), json!(true));
        return Ok(Value::Object(m));
    }
    if pos.len() < 2 {
        return Err(CliError::usage("missing argument: <value> (or --in <file>)"));
    }
    let text = pos[1..].join(" ");
    let Some(dt) = dt else {
        return Err(CliError::usage(format!("no data type for {}:{sub}: give --type or an --eds that has the object", hex16(index))));
    };
    let data = parse_text(dt, &text, false).map_err(|e| CliError::usage(format!("value '{text}': {e}")))?;
    if let Some(e) = &entry {
        if a.get("type").is_none() {
            types::check_limits(dt, &data, e.low.as_deref(), e.high.as_deref()).map_err(|x| CliError::usage(format!("value '{text}': {x} (EDS limits)")))?;
        }
    }
    let s = ctx.session()?;
    if let Some(b) = bs {
        s.sdo.block_size = b;
    }
    let o = s.sdo(node, SdoRequest::Download { index, sub, data: data.clone() }, StartOptions::mode(mode)).map_err(sess_err)?;
    o.result.map_err(|e| sdo_err(&e))?;
    m.insert("type".into(), json!(dt.name()));
    m.insert("size".into(), json!(data.len()));
    m.insert("data".into(), json!(hex_bytes(&data)));
    m.insert("written".into(), json!(true));
    Ok(Value::Object(m))
}

fn od_dump(ctx: &mut Ctx, pos: &[String]) -> CmdResult {
    max_args(pos, 0)?;
    let Some(od) = ctx.dict() else {
        return Err(CliError::usage("od dump needs --eds (the objects to read)"));
    };
    let node = ctx.node;
    let rep = match run_task(ctx, Box::new(ReadsTask::new("od dump", node, readable_objects(&od))))? {
        TaskResult::Reads(r) => r,
        _ => return Err(internal()),
    };
    let mut objects = Vec::new();
    let mut failed = 0;
    for r in &rep.reads {
        let dt = entry_type(Some(&od), r.index, r.sub);
        let mut m = obj_head(node, r.index, r.sub, Some(&od));
        m.remove("node");
        match &r.data {
            Some(d) => {
                let v = value_json(dt, d);
                m.insert("type".into(), v["type"].clone());
                m.insert("value".into(), v["value"].clone());
                m.insert("hex".into(), v["hex"].clone());
            }
            None => {
                failed += 1;
                m.insert("error".into(), json!(r.error));
                m.insert("abort_code".into(), json!(r.abort_code.map(hex32)));
            }
        }
        objects.push(Value::Object(m));
    }
    Ok(json!({"node": node, "read": rep.reads.len() - failed, "failed": failed, "cancelled": rep.cancelled, "objects": objects}))
}

fn nmt(ctx: &mut Ctx, pos: &[String], a: &Args) -> CmdResult {
    max_args(pos, 1)?;
    let w = arg(pos, 0, "start|stop|preop|reset-node|reset-comm")?.to_ascii_lowercase();
    let cmd = match w.as_str() {
        "start" => NmtCommand::Start,
        "stop" => NmtCommand::Stop,
        "preop" | "pre-operational" => NmtCommand::PreOperational,
        "reset-node" => NmtCommand::ResetNode,
        "reset-comm" | "reset-communication" => NmtCommand::ResetCommunication,
        _ => return Err(CliError::usage(format!("nmt: '{w}' is not start, stop, preop, reset-node or reset-comm"))),
    };
    if a.flag("all") && a.get("node").is_some() {
        return Err(CliError::usage("give --node or --all, not both"));
    }
    let node = if a.flag("all") { 0 } else { ctx.node };
    let s = ctx.session()?;
    s.send(nmt_frame(cmd, node)).map_err(sess_err)?;
    // Let a simulated node act on it before the next command.
    s.listen(Duration::from_millis(20), |_| true).map_err(sess_err)?;
    Ok(json!({"service": w, "label": cmd.label(), "node": node, "all": node == 0}))
}

fn send(ctx: &mut Ctx, pos: &[String], a: &Args) -> CmdResult {
    // --ext and the text form agree: either makes the ID extended.
    let cid = parse_can_id(arg(pos, 0, "<id>")?, "id")?;
    let cid = CanId::new(cid.id, cid.extended || a.flag("ext"));
    let (id, ext) = (cid.id, cid.extended);
    let rtr = a.flag("rtr");
    let data = if pos.len() > 1 {
        if rtr {
            return Err(CliError::usage("a remote frame has no data (use --dlc)"));
        }
        parse_text(DataType::Domain, &pos[1..].join(" "), false).map_err(|e| CliError::usage(format!("data: {e}")))?
    } else {
        Vec::new()
    };
    if data.len() > 8 {
        return Err(CliError::usage("data: at most 8 bytes"));
    }
    let mut f = CanFrame::new(id, &data);
    f.extended = ext;
    if rtr {
        f.rtr = true;
        f.dlc = a.num::<u8>("dlc")?.unwrap_or(0);
    } else if a.get("dlc").is_some() {
        return Err(CliError::usage("--dlc is for remote frames (--rtr)"));
    }
    f.validate().map_err(|e| CliError::usage(e.to_string()))?;
    let period = a.num::<u64>("period")?;
    let count = a.num::<u64>("count")?;
    let count = match (period, count) {
        (Some(_), None) => return Err(CliError::usage("--period needs --count (the number of frames)")),
        (None, Some(c)) if c > 1 => return Err(CliError::usage("--count above 1 needs --period")),
        (_, c) => c.unwrap_or(1),
    };
    if count == 0 || count > 100_000 {
        return Err(CliError::usage("--count must be 1..100000"));
    }
    let s = ctx.session()?;
    for i in 0..count {
        s.send(f).map_err(sess_err)?;
        if i + 1 < count {
            if let Some(p) = period {
                s.listen(Duration::from_millis(p), |_| true).map_err(sess_err)?;
            }
        }
    }
    Ok(json!({"id": can_id_text(cid), "ext": ext, "rtr": rtr, "dlc": f.dlc, "data": hex_bytes(f.payload()), "sent": count, "period_ms": period}))
}

/// The J1939 fields of a 29-bit ID.
fn j1939_json(j: &canoxide::j1939::J1939Id) -> Value {
    json!({"pgn": j.pgn(), "name": canoxide::j1939::pgn_name(j.pgn()), "priority": j.priority, "sa": j.sa, "da": j.da()})
}

/// `j1939 decode-id <id>`: the J1939 fields of a 29-bit ID (no bus).
fn j1939_decode_id(pos: &[String]) -> CmdResult {
    max_args(pos, 1)?;
    let s = pos.first().ok_or_else(|| CliError::usage("give the 29-bit ID, for example 0x18FEF100"))?;
    let t = s.trim();
    let id = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => u32::from_str_radix(h, 16).ok(),
        None => u32::from_str_radix(t, 16).ok(),
    };
    let Some(id) = id.filter(|&i| i <= 0x1FFF_FFFF) else {
        return Err(CliError::usage(format!("'{s}' is not a 29-bit ID (hex, 0 to 1FFFFFFF)")));
    };
    let sp = canoxide::j1939::J1939Id::split(id);
    let Some(j) = canoxide::j1939::J1939Id::parse(id, true) else {
        return Ok(json!({"id": format!("0x{id:08X}"), "j1939": false, "edp": sp.edp, "dp": sp.dp, "note": "EDP and DP both set: not a J1939 ID"}));
    };
    let mut v = j1939_json(&j);
    let m = v.as_object_mut().expect("object");
    m.insert("id".into(), json!(format!("0x{id:08X}")));
    m.insert("j1939".into(), json!(true));
    m.insert("pdu".into(), json!(if j.is_pdu1() { 1 } else { 2 }));
    m.insert("pf".into(), json!(j.pf));
    m.insert("ps".into(), json!(j.ps));
    m.insert("edp".into(), json!(j.edp));
    m.insert("dp".into(), json!(j.dp));
    Ok(v)
}

fn class_name(c: MsgClass) -> &'static str {
    match c {
        MsgClass::Nmt => "nmt",
        MsgClass::Sync => "sync",
        MsgClass::Emcy => "emcy",
        MsgClass::Time => "time",
        MsgClass::Tpdo => "tpdo",
        MsgClass::Rpdo => "rpdo",
        MsgClass::SdoReq | MsgClass::SdoResp => "sdo",
        MsgClass::Heartbeat => "heartbeat",
        MsgClass::Lss => "lss",
        MsgClass::J1939 => "j1939",
        MsgClass::Other => "other",
    }
}

/// --duration and --count of monitor and watch; one is required, except
/// for a replay (a log file ends by itself).
fn bounds(a: &Args, replay: bool) -> Result<(Option<Duration>, Option<u64>), CliError> {
    let d = match a.get("duration") {
        Some(s) => match s.trim().parse::<f64>() {
            Ok(x) if x > 0.0 && x <= 86_400.0 => Some(Duration::from_secs_f64(x)),
            _ => return Err(CliError::usage(format!("--duration: '{s}' is not 0..86400 seconds"))),
        },
        None => None,
    };
    let c = a.num::<u64>("count")?;
    if c == Some(0) {
        return Err(CliError::usage("--count must be at least 1"));
    }
    if d.is_none() && c.is_none() && !replay {
        return Err(CliError::usage("give --duration <s> or --count <n> (the command must be bounded)"));
    }
    Ok((d, c))
}

fn line(out: &mut dyn Write, v: &Value, text: Option<String>) {
    let s = match text {
        Some(t) => format!("{t}\n"),
        None => format!("{v}\n"),
    };
    let _ = out.write_all(s.as_bytes());
    let _ = out.flush();
}

fn monitor(ctx: &mut Ctx, pos: &[String], a: &Args, out: &mut dyn Write) -> CmdResult {
    max_args(pos, 0)?;
    let replay = ctx.is_replay();
    let (dur, count) = bounds(a, replay)?;
    let node_f = a.get("filter-node").map(|s| parse_node(s, "--filter-node")).transpose()?;
    let classes: Option<Vec<String>> = a.get("class").map(|s| s.split(',').map(|c| c.trim().to_ascii_lowercase()).collect());
    if let Some(cs) = &classes {
        let known = ["nmt", "sync", "emcy", "time", "tpdo", "rpdo", "sdo", "heartbeat", "lss", "j1939", "other"];
        if let Some(bad) = cs.iter().find(|c| !known.contains(&c.as_str())) {
            return Err(CliError::usage(format!("--class: '{bad}' is not one of {}", known.join(" "))));
        }
    }
    let id_range = match a.get("id") {
        Some(s) => {
            let (lo, hi) = s.split_once('-').unwrap_or((s, s));
            // The CanId order: every standard ID before every extended ID.
            Some((parse_can_id(lo, "--id")?, parse_can_id(hi, "--id")?))
        }
        None => None,
    };
    let mut nodes = HashMap::new();
    if let Some(od) = ctx.dict() {
        nodes.insert(ctx.node, od);
    }
    let mut dctx = DecodeContext::new(nodes);
    dctx.set_j1939(!a.flag("ext-raw"));
    let mut tracker = SdoBlockTracker::new();
    let mut j1939 = J1939Tracker::new();
    let text = ctx.text;
    let s = ctx.session()?;
    let t0 = Instant::now();
    let mut n = 0u64;
    loop {
        // A replay counts --duration in log time.
        if (!replay && dur.is_some_and(|d| t0.elapsed() >= d)) || count.is_some_and(|c| n >= c) {
            break;
        }
        let Some(f) = s.receive(Duration::from_millis(2)).map_err(sess_err)? else {
            if s.finished() {
                break;
            }
            continue;
        };
        if replay && dur.is_some_and(|d| f.timestamp_us as u128 > d.as_micros()) {
            break;
        }
        let mut d = tracker.decode(&f, &dctx);
        j1939.annotate(&f, &dctx, &mut d);
        if node_f.is_some_and(|x| d.node != Some(x)) {
            continue;
        }
        if classes.as_ref().is_some_and(|cs| !cs.iter().any(|c| c == class_name(d.class))) {
            continue;
        }
        if id_range.is_some_and(|(lo, hi)| f.can_id() < lo || f.can_id() > hi) {
            continue;
        }
        n += 1;
        let t = f.timestamp_us as f64 / 1e6;
        let id = can_id_text(f.can_id());
        let mut v = json!({
            "t": (t * 1e6).round() / 1e6,
            "dir": f.dir.label(),
            "id": id,
            "ext": f.extended,
            "rtr": f.rtr,
            "dlc": f.dlc,
            "data": hex_bytes(f.payload()),
            "type": d.label,
            "class": class_name(d.class),
            "node": d.node,
            "text": d.text,
        });
        if let Some(j) = j1939_id(&f, &dctx) {
            v["j1939"] = j1939_json(&j);
        }
        let tl = text.then(|| format!("{t:>11.6} {} {id:>10} [{}] {:<23} {:<10} {}", f.dir.label(), f.dlc, hex_bytes(f.payload()), d.label, d.text));
        line(out, &v, tl);
    }
    Ok(json!({"frames": n, "duration_s": (t0.elapsed().as_secs_f64() * 1000.0).round() / 1000.0}))
}

fn pdo_read(ctx: &mut Ctx, pos: &[String], a: &Args) -> CmdResult {
    max_args(pos, 0)?;
    let stop = a.num::<u16>("stop-after")?.unwrap_or(DEFAULT_PDO_SCAN_STOP).clamp(1, MAX_PDOS);
    let only = a.get("only").map(pdo_name).transpose()?;
    let cfg = read_pdos(ctx, only, stop)?;
    let od = ctx.dict();
    let mut m = node_pdo_json(&cfg, od.as_deref());
    if let (Some(lib), Some(dev)) = (&ctx.lib, &ctx.g.device) {
        if only.is_none() {
            lib.save_pdo_config(dev, &cfg).map_err(|e| CliError::new("file", e.to_string()))?;
            m.insert("saved".into(), json!(lib.pdo_config_path(dev).display().to_string()));
        }
    }
    Ok(Value::Object(m))
}

fn pdo_enable(ctx: &mut Ctx, pos: &[String], enable: bool) -> CmdResult {
    max_args(pos, 1)?;
    let target = arg(pos, 0, "<rpdoN|tpdoN|all|all-rpdo|all-tpdo>")?.to_ascii_lowercase();
    let node = ctx.node;
    let all_kind = match target.as_str() {
        "all" => Some(None),
        "all-rpdo" => Some(Some(PdoKind::Rpdo)),
        "all-tpdo" => Some(Some(PdoKind::Tpdo)),
        _ => None,
    };
    let steps = match all_kind {
        Some(kind) => {
            let cfg = read_pdos(ctx, None, DEFAULT_PDO_SCAN_STOP)?;
            plan_enable_all(node, &cfg.pdos, kind, enable)
        }
        None => {
            let (k, n) = pdo_name(&target)?;
            let p = read_one_pdo(ctx, k, n)?;
            plan_enable(node, &p, enable)
        }
    };
    let label = if enable { "enable PDO" } else { "disable PDO" };
    let rep = run_steps(ctx, label, steps, true)?;
    let mut m = Map::new();
    m.insert("node".into(), json!(node));
    m.insert("pdo".into(), json!(target));
    m.insert("enable".into(), json!(enable));
    m.insert("changed".into(), json!(!rep.done.is_empty()));
    m.insert("steps".into(), steps_json(&rep));
    finish_steps(&rep, m)
}

/// The saved PDO configurations of the library devices (`pdo read
/// --device`), for the COB-ID comparison of the PDO check.
fn known_pdos(ctx: &Ctx) -> Vec<OtherPdo> {
    let Some(lib) = &ctx.lib else { return Vec::new() };
    let mut out = Vec::new();
    for d in &lib.devices {
        if let Ok(Some(cfg)) = lib.load_pdo_config(&d.name) {
            out.extend(cfg.pdos.into_iter().map(|config| OtherPdo { node: d.node_id, config }));
        }
    }
    out
}

fn pdo_change(ctx: &mut Ctx, name: &str, change: PdoChange, force: bool) -> CmdResult {
    let (k, n) = pdo_name(name)?;
    let node = ctx.node;
    let before = read_one_pdo(ctx, k, n)?;
    let after = change.apply(&before);
    let od = ctx.dict();
    let findings = pdocheck::check(node, &after, od.as_deref(), &known_pdos(ctx));
    let fj = serde_json::to_value(&findings).unwrap_or_default();
    if pdocheck::has_errors(&findings) && !force {
        let errs: Vec<String> = findings.iter().filter(|f| f.is_error()).map(|f| f.message.clone()).collect();
        return Err(CliError::new("pdo_check", format!("{}: the PDO check found {} error(s): {}; nothing written (--force writes anyway)", after.short_name(), errs.len(), errs.join("; ")))
            .with_detail(json!({"node": node, "pdo": after.short_name(), "after": pdo_json(&after, od.as_deref()), "findings": fj})));
    }
    let steps = plan_change(node, &before, &change);
    let rep = run_steps(ctx, "change PDO", steps, true)?;
    let mut m = Map::new();
    m.insert("findings".into(), fj);
    m.insert("forced".into(), json!(force && pdocheck::has_errors(&findings)));
    m.insert("node".into(), json!(node));
    m.insert("pdo".into(), json!(before.short_name()));
    m.insert("before".into(), pdo_json(&before, od.as_deref()));
    m.insert("after".into(), pdo_json(&after, od.as_deref()));
    m.insert("changed".into(), json!(!rep.done.is_empty()));
    m.insert("steps".into(), steps_json(&rep));
    finish_steps(&rep, m)
}

fn pdo_set(ctx: &mut Ctx, pos: &[String], a: &Args) -> CmdResult {
    max_args(pos, 1)?;
    let name = arg(pos, 0, "<rpdoN|tpdoN>")?;
    let change = PdoChange {
        cob_id: a.get("cob-id").map(|s| parse_hex_u32(s, "--cob-id")).transpose()?,
        trans_type: a.num::<u8>("type")?,
        inhibit_100us: a.num::<u16>("inhibit")?,
        event_timer_ms: a.num::<u16>("event")?,
        sync_start: a.num::<u8>("sync-start")?,
        ..Default::default()
    };
    if change == PdoChange::default() {
        return Err(CliError::usage("pdo set: give at least one of --cob-id --type --inhibit --event --sync-start"));
    }
    if change.cob_id.is_some_and(|c| c > 0x1FFF_FFFF) {
        return Err(CliError::usage("--cob-id above 0x1FFFFFFF"));
    }
    pdo_change(ctx, name, change, a.flag("force"))
}

fn pdo_map(ctx: &mut Ctx, pos: &[String], a: &Args) -> CmdResult {
    let name = arg(pos, 0, "<rpdoN|tpdoN>")?;
    if pos.len() < 2 {
        return Err(CliError::usage("missing argument: <index:sub:bits>..."));
    }
    let mapping: Vec<MapEntry> = pos[1..]
        .iter()
        .map(|s| parse_map_entry(s).ok_or_else(|| CliError::usage(format!("'{s}' is not index:sub:bits (index hex, sub and bits decimal)"))))
        .collect::<Result<_, _>>()?;
    let bits: u32 = mapping.iter().map(|m| m.bits as u32).sum();
    if bits > 64 || mapping.len() > 64 {
        return Err(CliError::usage(format!("mapping has {bits} bits; a PDO holds at most 64")));
    }
    pdo_change(ctx, name, PdoChange { mapping: Some(mapping), ..Default::default() }, a.flag("force"))
}

fn heartbeat_set(ctx: &mut Ctx, pos: &[String], a: &Args) -> CmdResult {
    max_args(pos, 1)?;
    let ms_s = arg(pos, 0, "<ms>")?;
    let ms = parse_int(ms_s, false).and_then(|x| u16::try_from(x).ok()).ok_or_else(|| CliError::usage(format!("heartbeat time '{ms_s}' is not 0..65535 ms")))?;
    let nodes = target_nodes(ctx, a)?;
    let rep = run_steps(ctx, "set heartbeat", heartbeat_steps(&nodes, ms), false)?;
    let mut m = Map::new();
    m.insert("ms".into(), json!(ms));
    m.insert("nodes".into(), json!(nodes));
    m.insert("steps".into(), steps_json(&rep));
    finish_steps(&rep, m)
}

fn watch(ctx: &mut Ctx, pos: &[String], a: &Args, out: &mut dyn Write) -> CmdResult {
    max_args(pos, 1)?;
    let target = arg(pos, 0, "<index:sub | pdo:index:sub>")?;
    let (from_pdo, obj) = match target.strip_prefix("pdo:") {
        Some(o) => (true, o),
        None => (false, target),
    };
    let (index, sub) = parse_obj(obj)?;
    let replay = ctx.is_replay();
    if replay && !from_pdo {
        return Err(CliError::usage("an SDO watch sends requests; with --adapter replay use watch pdo:<index:sub>"));
    }
    let (dur, count) = bounds(a, replay)?;
    let period = a.num::<u64>("period")?.unwrap_or(100);
    if period < 50 {
        return Err(CliError::usage("--period: at least 50 ms"));
    }
    if from_pdo && a.get("period").is_some() {
        return Err(CliError::usage("--period is for SDO sampling; a PDO value comes when the node sends it"));
    }
    let od = ctx.dict();
    let dt = match a.get("type") {
        Some(t) => Some(parse_type(t)?),
        None => entry_type(od.as_deref(), index, sub),
    };
    let node = ctx.node;
    let text = ctx.text;
    let mut n = 0u64;
    let done = |n: u64, t0: Instant| (!replay && dur.is_some_and(|d| t0.elapsed() >= d)) || count.is_some_and(|c| n >= c);
    let mut res = Map::new();
    res.extend(obj_head(node, index, sub, od.as_deref()));
    if !from_pdo {
        let s = ctx.session()?;
        let t0 = Instant::now();
        while !done(n, t0) {
            let start = Instant::now();
            let o = s.sdo(node, SdoRequest::Upload { index, sub }, StartOptions::default()).map_err(sess_err)?;
            let d = o.result.map_err(|e| sdo_err(&e).with_detail(json!({"samples": n})))?;
            n += 1;
            let v = value_json(dt, &d);
            let t = (s.now_us() as f64 / 1e3).round() / 1e3;
            line(out, &json!({"t": t, "value": v["value"], "raw": v["raw"]}), text.then(|| format!("{t:>10.3} {}", v["hex"].as_str().unwrap_or(""))));
            let rest = Duration::from_millis(period).saturating_sub(start.elapsed());
            if !done(n, t0) && !rest.is_zero() {
                s.listen(rest, |_| true).map_err(sess_err)?;
            }
        }
        res.insert("source".into(), json!("sdo"));
        res.insert("period_ms".into(), json!(period));
    } else {
        // A replay cannot ask the node: the PDOs come from the defaults of
        // the --eds dictionary.
        let pdos = if replay {
            let od = od.clone().ok_or_else(|| CliError::usage("watch pdo: with --adapter replay needs --eds (the PDO mapping comes from it)"))?;
            canoxide::canopen::pdo::configs_from_od(&od, node)
        } else {
            read_pdos(ctx, None, DEFAULT_PDO_SCAN_STOP)?.pdos
        };
        let mut hit = None;
        for p in pdos.iter().filter(|p| p.kind == PdoKind::Tpdo && p.valid) {
            let mut off = 0u32;
            for m in &p.mapping {
                if m.index == index && m.sub == sub {
                    hit = Some((p.clone(), off, m.bits as u32));
                    break;
                }
                off += m.bits as u32;
            }
            if hit.is_some() {
                break;
            }
        }
        let Some((p, off, bits)) = hit else {
            return Err(CliError::new("device", format!("{}:{sub} is not mapped in a valid TPDO of node {node}", hex16(index))));
        };
        let s = ctx.session()?;
        let t0 = Instant::now();
        while !done(n, t0) {
            let Some(f) = s.receive(Duration::from_millis(2)).map_err(sess_err)? else {
                if s.finished() {
                    break;
                }
                continue;
            };
            if replay && dur.is_some_and(|d| f.timestamp_us as u128 > d.as_micros()) {
                break;
            }
            if f.id != p.cob_id || f.extended != p.extended || f.rtr {
                continue;
            }
            let Some(raw) = extract_bits(f.payload(), off, bits) else { continue };
            let bytes = raw.to_le_bytes()[..(bits as usize).div_ceil(8)].to_vec();
            n += 1;
            let v = value_json(dt, &bytes);
            let t = (f.timestamp_us as f64 / 1e3).round() / 1e3;
            line(out, &json!({"t": t, "value": v["value"], "raw": v["raw"]}), text.then(|| format!("{t:>10.3} {}", v["hex"].as_str().unwrap_or(""))));
        }
        res.insert("source".into(), json!("pdo"));
        res.insert("pdo".into(), json!(p.short_name()));
        res.insert("cob_id".into(), json!(cob(p.cob_id)));
    }
    res.insert("samples".into(), json!(n));
    Ok(Value::Object(res))
}

fn identity_json(i: &LssIdentity) -> Value {
    json!({"vendor": hex32(i.vendor), "product": hex32(i.product), "revision": hex32(i.revision), "serial": hex32(i.serial)})
}

fn num_arg<T: TryFrom<i128>>(pos: &[String], i: usize, what: &str) -> Result<T, CliError> {
    let s = arg(pos, i, what)?;
    parse_int(s, false).and_then(|x| T::try_from(x).ok()).ok_or_else(|| CliError::usage(format!("{what}: bad value '{s}'")))
}

fn lss(ctx: &mut Ctx, sub: &str, pos: &[String], a: &Args) -> CmdResult {
    let cmd = match sub {
        "switch-global" => {
            max_args(pos, 1)?;
            match arg(pos, 0, "configuration|waiting")?.to_ascii_lowercase().as_str() {
                "configuration" | "config" => LssCommand::SwitchGlobal { configuration: true },
                "waiting" | "wait" => LssCommand::SwitchGlobal { configuration: false },
                w => return Err(CliError::usage(format!("'{w}' is not configuration or waiting"))),
            }
        }
        "switch-selective" => {
            max_args(pos, 4)?;
            LssCommand::SwitchSelective {
                identity: LssIdentity {
                    vendor: num_arg(pos, 0, "<vendor>")?,
                    product: num_arg(pos, 1, "<product>")?,
                    revision: num_arg(pos, 2, "<revision>")?,
                    serial: num_arg(pos, 3, "<serial>")?,
                },
            }
        }
        "inquire-identity" => LssCommand::InquireIdentity,
        "inquire-node-id" => LssCommand::InquireNodeId,
        "set-node-id" => {
            max_args(pos, 1)?;
            let id: u8 = num_arg(pos, 0, "<node-ID>")?;
            if !(1..=127).contains(&id) && id != 255 {
                return Err(CliError::usage("node-ID must be 1..127 or 255 (unconfigured)"));
            }
            LssCommand::ConfigureNodeId { node_id: id }
        }
        "set-bit-timing" => {
            max_args(pos, 1)?;
            let s = arg(pos, 0, "<kbit>")?;
            let k = s.to_ascii_lowercase().trim_end_matches('k').parse::<u32>().ok();
            let index = k.and_then(bit_timing_index).ok_or_else(|| CliError::usage(format!("'{s}' is not one of 10 20 50 100 125 250 500 800 1000 kbit/s")))?;
            LssCommand::ConfigureBitTiming { table: 0, index }
        }
        "activate-bit-timing" => {
            max_args(pos, 1)?;
            LssCommand::ActivateBitTiming { delay_ms: num_arg(pos, 0, "<delay ms>")? }
        }
        "store" => LssCommand::StoreConfiguration,
        "fastscan" => LssCommand::Fastscan,
        "identify" => LssCommand::IdentifyNonConfigured,
        other => return Err(CliError::usage(format!("unknown lss command '{other}'"))),
    };
    if matches!(cmd, LssCommand::InquireIdentity | LssCommand::InquireNodeId | LssCommand::StoreConfiguration | LssCommand::Fastscan | LssCommand::IdentifyNonConfigured) {
        max_args(pos, 0)?;
    }
    let t = a.num::<u64>("lss-timeout")?.unwrap_or(DEFAULT_LSS_TIMEOUT_MS).clamp(10, 5000);
    let s = ctx.session()?;
    s.lss.timeout_ms = t;
    let r = s.lss(cmd.clone(), &mut Ctl::default()).map_err(sess_err)?.map_err(lss_err)?;
    let mut m = Map::new();
    m.insert("service".into(), json!(cmd.label()));
    match r {
        LssResult::Done => {
            m.insert("done".into(), json!(true));
        }
        LssResult::Identity(i) => {
            m.insert("identity".into(), identity_json(&i));
        }
        LssResult::NodeId(n) => {
            m.insert("node_id".into(), json!(n));
        }
        LssResult::Found(f) => {
            m.insert("found".into(), json!(f.is_some()));
            m.insert("identity".into(), f.map(|i| identity_json(&i)).unwrap_or(Value::Null));
        }
        LssResult::NonConfigured(n) => {
            m.insert("non_configured".into(), json!(n));
        }
    }
    Ok(Value::Object(m))
}

fn dcf_save(ctx: &mut Ctx, pos: &[String], a: &Args) -> CmdResult {
    max_args(pos, 1)?;
    let path = arg(pos, 0, "<out.dcf>")?;
    let (Some(od), Some(text)) = (ctx.dict(), ctx.dict_text()) else {
        return Err(CliError::usage("dcf save needs --eds (the EDS of the node)"));
    };
    let node = ctx.node;
    let file_name = Path::new(path).file_name().and_then(|f| f.to_str()).unwrap_or(path).to_string();
    let comm = DcfCommissioning {
        node_id: node,
        baudrate_kbit: ctx.g.bitrate.kbit(),
        node_name: a.get("node-name").unwrap_or("").to_string(),
        net_number: 0,
        network_name: a.get("network-name").unwrap_or("").to_string(),
    };
    let task = canoxide::dcf::DcfSaveTask::new(node, od, text, comm, file_name);
    let rep = match run_task(ctx, Box::new(task))? {
        TaskResult::DcfSave(r) => r,
        _ => return Err(internal()),
    };
    canoxide::library::write_atomic(Path::new(path), rep.text.as_bytes()).map_err(|e| CliError::new("file", e.to_string()))?;
    Ok(json!({
        "node": node,
        "file": path,
        "values": rep.values,
        "failed": rep.failed.iter().map(|(i, s, e)| json!({"index": hex16(*i), "sub": s, "error": e})).collect::<Vec<_>>(),
        "not_stored": rep.not_stored.iter().map(|(i, s)| json!({"index": hex16(*i), "sub": s})).collect::<Vec<_>>(),
        "cancelled": rep.cancelled,
    }))
}

fn dcf_restore(ctx: &mut Ctx, pos: &[String], a: &Args) -> CmdResult {
    max_args(pos, 1)?;
    let path = arg(pos, 0, "<in.dcf>")?;
    let dcf = load_file_od(path)?;
    let opts = RestoreOptions {
        dry_run: a.flag("dry-run"),
        use_default_values: a.flag("default-values"),
        from: a.get("from").map(parse_index).transpose()?,
        to: a.get("to").map(parse_index).transpose()?,
        continue_on_error: a.flag("continue"),
        store: a.flag("store"),
    };
    if opts.dry_run && opts.store {
        return Err(CliError::usage("--store writes; it cannot go with --dry-run"));
    }
    let node = ctx.node;
    let rep = match run_task(ctx, Box::new(DcfRestoreTask::new(node, Arc::new(dcf), opts)))? {
        TaskResult::DcfRestore(r) => r,
        _ => return Err(internal()),
    };
    let objects: Vec<Value> = rep
        .objects
        .iter()
        .map(|o| {
            let mut v = serde_json::to_value(o).unwrap_or(Value::Null);
            v["index"] = json!(hex16(o.index));
            if let ObjectAction::Failed { abort_code: Some(c), .. } = &o.action {
                v["abort_code"] = json!(hex32(*c));
            }
            v
        })
        .collect();
    let mut m = Map::new();
    m.insert("node".into(), json!(node));
    m.insert("file".into(), json!(path));
    m.insert("dry_run".into(), json!(rep.dry_run));
    m.insert("ok".into(), json!(rep.ok));
    m.insert("written".into(), json!(rep.count(|x| matches!(x, ObjectAction::Written))));
    m.insert("would_write".into(), json!(rep.count(|x| matches!(x, ObjectAction::WouldWrite))));
    m.insert("unchanged".into(), json!(rep.count(|x| matches!(x, ObjectAction::Unchanged))));
    m.insert("skipped".into(), json!(rep.count(|x| matches!(x, ObjectAction::Skipped { .. }))));
    m.insert("failed".into(), json!(rep.count(|x| matches!(x, ObjectAction::Failed { .. }))));
    m.insert("not_run".into(), json!(rep.count(|x| matches!(x, ObjectAction::NotRun))));
    m.insert("stored".into(), json!(rep.stored));
    m.insert("cancelled".into(), json!(rep.cancelled));
    m.insert("objects".into(), Value::Array(objects));
    m.insert("pdo_steps".into(), Value::Array(rep.pdo_steps.iter().map(step_json).collect()));
    if rep.ok {
        return Ok(Value::Object(m));
    }
    let first = rep.objects.iter().find_map(|o| match &o.action {
        ObjectAction::Failed { error, abort_code } => Some((format!("{}:{}: {error}", hex16(o.index), o.sub), *abort_code)),
        _ => None,
    });
    let (msg, code) = first.or_else(|| rep.steps.first_error().map(|e| (format!("{}: {}", e.step.what, e.error.clone().unwrap_or_default()), e.abort_code))).unwrap_or(("restore failed".to_string(), None));
    m.remove("ok");
    Err(CliError { kind: if code.is_some() { "abort" } else { "device" }, message: msg, abort_code: code, detail: Some(Value::Object(m)) })
}

fn dcf_compare(ctx: &mut Ctx, pos: &[String], a: &Args) -> CmdResult {
    max_args(pos, 1)?;
    let path = arg(pos, 0, "<in.dcf>")?;
    let dcf = load_file_od(path)?;
    let node = ctx.node;
    let rep = match run_task(ctx, Box::new(DcfCompareTask::new(node, Arc::new(dcf), a.flag("default-values"))))? {
        TaskResult::DcfCompare(r) => r,
        _ => return Err(internal()),
    };
    Ok(json!({
        "node": node,
        "file": path,
        "compared": rep.compared,
        "equal": rep.differences.is_empty(),
        "cancelled": rep.cancelled,
        "differences": rep.differences.iter().map(|d| json!({
            "index": hex16(d.index), "sub": d.sub, "name": d.name, "dcf_value": d.dcf_value, "node_value": d.node_value, "error": d.error,
        })).collect::<Vec<_>>(),
    }))
}

/// `check`: the node against its EDS. Exit code 1 (an error with the full
/// result as the detail) when an entry failed.
fn check(ctx: &mut Ctx, pos: &[String], a: &Args) -> CmdResult {
    max_args(pos, 0)?;
    let od = ctx.dict().ok_or_else(|| CliError::usage("check needs --eds <file> (or --device) unless the adapter is the simulator"))?;
    let eds_file = match &ctx.g.eds {
        Some(p) => p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.display().to_string()),
        None => "sim_builtin.eds".to_string(),
    };
    let defaults = EdsCheckOptions::default();
    let opts = EdsCheckOptions {
        skip_domain: !a.flag("include-domain"),
        from: a.get("from").map(parse_index).transpose()?.unwrap_or(defaults.from),
        to: a.get("to").map(parse_index).transpose()?.unwrap_or(defaults.to),
        stop_after_timeouts: a.num::<u32>("stop-after")?.unwrap_or(defaults.stop_after_timeouts),
    };
    if opts.from > opts.to {
        return Err(CliError::usage("--from is above --to"));
    }
    let node = ctx.node;
    let rep = match run_task(ctx, Box::new(EdsCheckTask::new(node, od, eds_file, opts)))? {
        TaskResult::EdsCheck(r) => r,
        _ => return Err(internal()),
    };
    let mut junit = None;
    if let Some(path) = a.get("junit") {
        std::fs::write(path, rep.to_junit()).map_err(|e| CliError::new("file", format!("--junit {path}: {e}")))?;
        junit = Some(path.to_string());
    }
    let all = a.flag("all");
    let counts: Map<String, Value> = CheckKind::ALL.iter().map(|k| (k.label().to_string(), json!(rep.count(*k)))).collect();
    let entries: Vec<Value> = rep
        .entries
        .iter()
        .filter(|e| all || e.severity != Severity::Pass)
        .map(|e| {
            json!({
                "index": hex16(e.index), "sub": e.sub, "name": e.name, "access": e.access, "data_type": e.data_type,
                "kind": e.kind.label(), "severity": e.severity.label(), "detail": e.detail, "abort_code": e.abort_code.map(hex32),
            })
        })
        .collect();
    let mut m = Map::new();
    m.insert("node".into(), json!(node));
    m.insert("eds_file".into(), json!(rep.eds_file));
    m.insert("passed".into(), json!(rep.passed()));
    m.insert("summary".into(), json!(rep.summary_line()));
    m.insert("checked".into(), json!(rep.checked()));
    // Not "ok": that is the field of the result object itself.
    m.insert("ok_entries".into(), json!(rep.count(CheckKind::Ok) + rep.count(CheckKind::WriteOnlyOk)));
    m.insert("failed".into(), json!(rep.failed()));
    m.insert("warnings".into(), json!(rep.warnings()));
    m.insert("not_checked".into(), json!(rep.count(CheckKind::NotChecked)));
    m.insert("skipped_domain".into(), json!(rep.skipped_domain));
    m.insert("duration_ms".into(), json!(rep.duration_ms));
    m.insert("cancelled".into(), json!(rep.cancelled));
    m.insert("stopped_on_timeouts".into(), json!(rep.stopped_on_timeouts));
    m.insert("counts".into(), Value::Object(counts));
    m.insert("junit".into(), json!(junit));
    m.insert("entries".into(), Value::Array(entries));
    if rep.passed() {
        return Ok(Value::Object(m));
    }
    Err(CliError { kind: "device", message: format!("EDS check failed: {}", rep.summary_line()), abort_code: None, detail: Some(Value::Object(m)) })
}

fn emcy_history(ctx: &mut Ctx, pos: &[String]) -> CmdResult {
    max_args(pos, 0)?;
    let node = ctx.node;
    let rep = match run_task(ctx, Box::new(error_history_task(node)))? {
        TaskResult::Reads(r) => r,
        _ => return Err(internal()),
    };
    match error_history(&rep) {
        Ok(v) => Ok(json!({
            "node": node,
            "count": v.len(),
            "entries": v.iter().map(|e| json!({
                "number": e.number, "raw": hex32(e.raw), "code": hex16(e.code()), "text": e.text(), "info": hex16(e.info()),
            })).collect::<Vec<_>>(),
        })),
        Err(msg) => {
            let code = rep.reads.iter().find(|x| x.index == 0x1003 && x.error.is_some()).and_then(|x| x.abort_code);
            let kind = if code.is_some() { "abort" } else if rep.cancelled { "cancelled" } else { "device" };
            Err(CliError { kind, message: msg, abort_code: code, detail: None })
        }
    }
}

fn emcy_clear(ctx: &mut Ctx, pos: &[String]) -> CmdResult {
    max_args(pos, 0)?;
    let node = ctx.node;
    let r = run_steps(ctx, "clear error history", vec![clear_history_step(node)], true)?;
    let mut m = Map::new();
    m.insert("node".into(), json!(node));
    m.insert("index".into(), json!(hex16(0x1003)));
    m.insert("sub".into(), json!(0));
    m.insert("cleared".into(), json!(r.ok));
    finish_steps(&r, m)
}

/// `store` (0x1010, "save") and `restore-defaults` (0x1011, "load").
fn store_restore(ctx: &mut Ctx, pos: &[String], a: &Args, restore: bool) -> CmdResult {
    max_args(pos, 0)?;
    let sub = a.num::<u8>("sub")?.unwrap_or(1);
    if sub == 0 || sub == 255 {
        return Err(CliError::usage("--sub must be 1..254"));
    }
    let node = ctx.node;
    let step = if restore { restore_defaults(node, sub) } else { store_parameters(node, sub) };
    let label = step.what.clone();
    let r = run_steps(ctx, &label, vec![step], true)?;
    let mut m = Map::new();
    m.insert("node".into(), json!(node));
    m.insert("index".into(), json!(hex16(if restore { 0x1011 } else { 0x1010 })));
    m.insert("sub".into(), json!(sub));
    m.insert("name".into(), json!(sub_name(sub)));
    if restore {
        m.insert("restored".into(), json!(r.ok));
        m.insert("note".into(), json!("The defaults are active after a reset node or a power cycle."));
    } else {
        m.insert("stored".into(), json!(r.ok));
    }
    finish_steps(&r, m)
}

// ------------------------------------------------------------ program (CiA 302-3)

fn program_number(a: &Args) -> Result<u8, CliError> {
    let p = a.num::<u8>("program")?.unwrap_or(1);
    if p == 0 || p == 255 {
        return Err(CliError::usage("--program must be 1..254"));
    }
    Ok(p)
}

fn le_u32_of(d: &[u8]) -> Option<u32> {
    (!d.is_empty() && d.len() <= 4).then(|| le_u64(d) as u32)
}

fn program_info(ctx: &mut Ctx, pos: &[String], a: &Args) -> CmdResult {
    max_args(pos, 0)?;
    let p = program_number(a)?;
    let node = ctx.node;
    let items = vec![(progdl::PROGRAM_ID, p), (progdl::FLASH_STATUS, p), (progdl::PROGRAM_CONTROL, p)];
    let rep = match run_task(ctx, Box::new(ReadsTask::new("program info", node, items)))? {
        TaskResult::Reads(r) => r,
        _ => return Err(internal()),
    };
    let get = |index: u16| rep.reads.iter().find(|x| x.index == index).and_then(|x| x.data.as_deref()).and_then(le_u32_of);
    let id = get(progdl::PROGRAM_ID);
    let flash = get(progdl::FLASH_STATUS);
    let control = get(progdl::PROGRAM_CONTROL);
    let mut m = Map::new();
    m.insert("node".into(), json!(node));
    m.insert("program".into(), json!(p));
    m.insert("identification".into(), json!(id.map(hex32)));
    m.insert("flash_status".into(), json!(flash.map(hex32)));
    m.insert("flash_in_progress".into(), json!(flash.map(|f| f & progdl::FLASH_IN_PROGRESS != 0)));
    m.insert("flash_error".into(), json!(flash.map(progdl::flash_error_code)));
    m.insert("flash_error_text".into(), json!(flash.map(|f| progdl::flash_error_text(progdl::flash_error_code(f)))));
    m.insert("control".into(), json!(control));
    m.insert(
        "objects".into(),
        Value::Array(
            rep.reads
                .iter()
                .map(|x| json!({"index": hex16(x.index), "sub": x.sub, "raw": x.data.as_deref().map(hex_bytes), "error": x.error, "abort_code": x.abort_code.map(hex32)}))
                .collect(),
        ),
    );
    if rep.cancelled {
        return Err(CliError { kind: "cancelled", message: "cancelled".into(), abort_code: None, detail: Some(Value::Object(m)) });
    }
    if rep.reads.iter().all(|x| x.data.is_none()) {
        let first = rep.reads.iter().find(|x| x.error.is_some());
        let msg = first.map(|x| format!("{}:{}: {}", hex16(x.index), x.sub, x.error.clone().unwrap_or_default())).unwrap_or_else(|| "no program object read".into());
        let code = first.and_then(|x| x.abort_code);
        let kind = if code.is_some() { "abort" } else { "device" };
        return Err(CliError { kind, message: msg, abort_code: code, detail: Some(Value::Object(m)) });
    }
    Ok(Value::Object(m))
}

fn program_download(ctx: &mut Ctx, pos: &[String], a: &Args) -> CmdResult {
    max_args(pos, 0)?;
    let path = a.get("file").ok_or_else(|| CliError::usage("program download needs --file <program file>"))?;
    let data = std::fs::read(path).map_err(|e| CliError::new("file", format!("--file {path}: {e}")))?;
    if data.is_empty() {
        return Err(CliError::new("file", format!("--file {path}: the file is empty")));
    }
    let mut o = ProgDlOptions::new(ctx.node);
    o.program = program_number(a)?;
    o.mode = parse_mode(a)?;
    o.stop = !a.flag("no-stop");
    o.clear = a.flag("clear");
    o.start = !a.flag("no-start");
    o.wait_boot = o.start;
    let mut head = Map::new();
    head.insert("node".into(), json!(o.node));
    head.insert("program".into(), json!(o.program));
    head.insert("file".into(), json!(path));
    head.insert("size".into(), json!(data.len()));
    head.insert("sha256".into(), json!(progdl::sha256_hex(&data)));
    head.insert("crc32".into(), json!(hex32(progdl::crc32(&data))));
    if !a.flag("yes") {
        head.insert("plan".into(), json!(o.plan(data.len())));
        return Err(CliError::usage(format!("program download stops and replaces the program of node {}; nothing was sent. Add --yes to run it (the plan is in detail.plan)", o.node)).with_detail(Value::Object(head)));
    }
    let r = match run_task(ctx, Box::new(ProgDlTask::new(o, data)))? {
        TaskResult::ProgramDownload(r) => r,
        _ => return Err(internal()),
    };
    let mut m = head;
    m.insert("ok".into(), json!(r.ok));
    m.insert("cancelled".into(), json!(r.cancelled));
    m.insert("old_id".into(), json!(r.old_id.map(hex32)));
    m.insert("new_id".into(), json!(r.new_id.map(hex32)));
    m.insert("flash_status".into(), json!(r.flash_status.map(hex32)));
    m.insert("bytes_done".into(), json!(r.bytes_done));
    m.insert(
        "steps".into(),
        Value::Array(r.steps.iter().map(|s| json!({"step": s.step, "name": s.step.name(), "state": s.state, "detail": s.detail, "abort_code": s.abort_code.map(hex32)})).collect()),
    );
    if r.ok {
        return Ok(Value::Object(m));
    }
    let (msg, code) = match r.failed() {
        Some(s) => (format!("{}: {}", s.step.name(), s.detail.clone().unwrap_or_default()), s.abort_code),
        None => ("cancelled".to_string(), None),
    };
    let kind = if r.cancelled { "cancelled" } else if code.is_some() { "abort" } else { "device" };
    Err(CliError { kind, message: msg, abort_code: code, detail: Some(Value::Object(m)) })
}

// ------------------------------------------------------------- drive (CiA 402)

/// Aborts that mean "the object is not there".
const NOT_THERE: [u32; 2] = [0x0602_0000, 0x0609_0011];

fn read_drive(ctx: &mut Ctx) -> Result<(DriveStatus, Vec<u16>, canoxide::canopen::task::ReadsReport), CliError> {
    let node = ctx.node;
    let items: Vec<(u16, u8)> = cia402::POLL_OBJECTS.iter().map(|i| (*i, 0)).collect();
    let rep = match run_task(ctx, Box::new(ReadsTask::new("drive status", node, items)))? {
        TaskResult::Reads(r) => r,
        _ => return Err(internal()),
    };
    let na: Vec<u16> = rep.reads.iter().filter(|x| x.abort_code.is_some_and(|c| NOT_THERE.contains(&c))).map(|x| x.index).collect();
    Ok((DriveStatus::from_reads(&rep), na, rep))
}

fn drive_json(node: u8, s: &DriveStatus, na: &[u16]) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("node".into(), json!(node));
    m.insert("statusword".into(), json!(s.statusword.map(hex16)));
    m.insert("state".into(), json!(s.state));
    m.insert("state_name".into(), json!(s.state.map(|x| x.name())));
    m.insert("bits".into(), json!(s.bits));
    m.insert("mode".into(), json!(s.mode));
    m.insert("mode_name".into(), json!(s.mode_name));
    m.insert("position".into(), json!(s.position));
    m.insert("velocity".into(), json!(s.velocity));
    m.insert("torque".into(), json!(s.torque));
    m.insert("error_code".into(), json!(s.error_code.map(hex16)));
    m.insert("allowed".into(), json!(s.state.map(|x| x.allowed().iter().map(|c| c.word()).collect::<Vec<_>>())));
    m.insert("na".into(), json!(na.iter().map(|i| hex16(*i)).collect::<Vec<_>>()));
    m
}

fn drive_status(ctx: &mut Ctx, pos: &[String]) -> CmdResult {
    max_args(pos, 0)?;
    let node = ctx.node;
    let (s, na, rep) = read_drive(ctx)?;
    let m = drive_json(node, &s, &na);
    if s.statusword.is_none() {
        let x = rep.reads.iter().find(|x| x.index == cia402::STATUSWORD);
        let msg = format!("statusword 0x6041: {}", x.and_then(|x| x.error.clone()).unwrap_or_else(|| "not read".into()));
        let code = x.and_then(|x| x.abort_code);
        let kind = if code.is_some() { "abort" } else { "device" };
        return Err(CliError { kind, message: msg, abort_code: code, detail: Some(Value::Object(m)) });
    }
    Ok(Value::Object(m))
}

fn drive_command(ctx: &mut Ctx, pos: &[String], a: &Args) -> CmdResult {
    max_args(pos, 1)?;
    let w = arg(pos, 0, "command")?;
    let words = Command::ALL.iter().map(|c| c.word()).collect::<Vec<_>>().join(", ");
    let c = Command::from_word(&w.to_ascii_lowercase()).ok_or_else(|| CliError::usage(format!("'{w}' is not a drive command ({words})")))?;
    let node = ctx.node;
    if c.moves() && !a.flag("yes") {
        return Err(CliError::usage(format!("'{}' (Enable operation) can make the drive of node {node} move; nothing was sent. Check that the drive can move safely, then add --yes", c.word())));
    }
    let steps: Vec<SdoStep> = c.controlwords().iter().map(|cw| SdoStep::write(node, cia402::CONTROLWORD, 0, cw.to_le_bytes().to_vec(), format!("{} (controlword 0x{cw:04X})", c.name()))).collect();
    let r = run_steps(ctx, c.name(), steps, true)?;
    let mut m = Map::new();
    m.insert("node".into(), json!(node));
    m.insert("action".into(), json!(c.word()));
    m.insert("controlwords".into(), json!(c.controlwords().iter().map(|cw| hex16(*cw)).collect::<Vec<_>>()));
    if r.ok {
        let (s, _, _) = read_drive(ctx)?;
        m.insert("state".into(), json!(s.state));
        m.insert("state_name".into(), json!(s.state.map(|x| x.name())));
        m.insert("statusword".into(), json!(s.statusword.map(hex16)));
    }
    m.insert("steps".into(), steps_json(&r));
    finish_steps(&r, m)
}