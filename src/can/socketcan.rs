//! SocketCAN (Linux): a raw CAN socket (`PF_CAN`, `SOCK_RAW`, `CAN_RAW`)
//! through the `libc` crate. One backend for every adapter with a kernel
//! driver (`can0`) and for the virtual interface (`vcan0`).
//!
//! - The channel is the interface index; `list_channels` reads the CAN
//!   interfaces (`type` 280, `ARPHRD_CAN`) from `/sys/class/net`.
//! - The adapter itself never changes an interface: the `bitrate` argument
//!   of `open` is used only in the hint text of an interface that is down.
//!   The GUI sets the bit rate and the listen-only mode before `open`
//!   (`prepare`: read the state with `ip -details -json`, no root; change
//!   it through `pkexec` only when it differs). The CLI never changes an
//!   interface.
//! - Listen only: `send` refuses. The controller still acknowledges frames
//!   unless the interface itself is in listen-only mode (`ip link set can0
//!   type can listen-only on`; `prepare` sets it for a `can` interface).
//! - Classic CAN only: CAN FD frames are not enabled on the socket.
//! - Local loopback stays on (the kernel default), so other programs on
//!   this PC (`candump`) see our frames. `CAN_RAW_RECV_OWN_MSGS` stays off:
//!   the bus thread and the CLI session put a sent frame into the trace
//!   themselves (as with the PEAK and Kvaser backends), so an echo would
//!   show it twice.
//! - Error frames (`CAN_RAW_ERR_FILTER`) feed `status()` only; they are
//!   never returned by `receive`.
//!
//! Not tested on hardware: the error states and bus off come from the
//! kernel driver of a real controller; `vcan` has none.

use super::{Bitrate, CanAdapter, CanError, CanFrame, ChannelInfo, Dir};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The network interfaces of the system (sysfs).
pub const SYS_NET: &str = "/sys/class/net";
/// The text where other backends show the bit rate, when the real bit rate
/// is not known (a `vcan` interface, or `ip` gave no answer).
pub const BITRATE_TEXT: &str = "set by the system";

/// The size of a classic `struct can_frame` (`CAN_MTU`).
const CAN_MTU: usize = std::mem::size_of::<libc::can_frame>();

/// The error classes that feed `status()`: controller state, bus off and
/// restart.
const ERR_FILTER: u32 = libc::CAN_ERR_CRTL | libc::CAN_ERR_BUSOFF | libc::CAN_ERR_RESTARTED;

// ---------------------------------------------------------------- sysfs

fn read_trim(p: &Path) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

/// The `flags` file of sysfs: hex with `0x` (`0x1c1`).
fn parse_flags(s: &str) -> Option<u32> {
    let t = s.trim();
    let t = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    u32::from_str_radix(t, 16).ok()
}

/// A name that can only be one folder of sysfs.
fn plain_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains('/') && !name.contains('\0')
}

/// One interface of `dir`: `(index, is CAN, is up)`. `None` when it does
/// not exist.
fn interface_in(dir: &Path, name: &str) -> Option<(u32, bool, bool)> {
    if !plain_name(name) {
        return None;
    }
    let d = dir.join(name);
    let index = read_trim(&d.join("ifindex"))?.parse::<u32>().ok()?;
    let can = read_trim(&d.join("type")).and_then(|t| t.parse::<u16>().ok()) == Some(libc::ARPHRD_CAN);
    let up = read_trim(&d.join("flags")).and_then(|f| parse_flags(&f)).is_some_and(|f| f & libc::IFF_UP as u32 != 0);
    Some((index, can, up))
}

/// The CAN interfaces of `dir` (the layout of `/sys/class/net`), sorted by
/// name. `handle` is the interface index, `available` the `IFF_UP` bit of
/// `flags` (`operstate` of a vcan interface is `unknown` while it is up).
/// A missing folder gives an empty list.
pub fn list_interfaces(dir: &Path) -> Vec<ChannelInfo> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<ChannelInfo> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|name| match interface_in(dir, &name) {
            Some((handle, true, up)) => Some(ChannelInfo { handle, name, available: up }),
            _ => None,
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// The interface index of a CAN interface in `dir`, or a clear error.
pub fn index_in(dir: &Path, name: &str) -> Result<u32, CanError> {
    let name = name.trim();
    match interface_in(dir, name) {
        None => Err(CanError::new(missing_text(name))),
        Some((_, false, _)) => Err(CanError::new(format!("{name} is not a CAN interface"))),
        Some((index, true, _)) => Ok(index),
    }
}

/// The interface index of the CAN interface `name` (`can0`, `vcan0`).
pub fn interface_index(name: &str) -> Result<u32, CanError> {
    index_in(Path::new(SYS_NET), name)
}

/// The command that brings the interface up, with the bit rate for a real
/// CAN interface. A `vcan` interface has no bit rate.
pub fn up_command(name: &str, bitrate: Bitrate) -> String {
    if name.starts_with("vcan") {
        format!("sudo ip link set up {name}")
    } else {
        format!("sudo ip link set {name} up type can bitrate {}", bitrate.kbit() * 1000)
    }
}

/// The error text of an interface that is down, with the fix.
pub fn down_text(name: &str, bitrate: Bitrate) -> String {
    format!("{name} is down: {}", up_command(name, bitrate))
}

/// The error text of an interface that does not exist.
pub fn missing_text(name: &str) -> String {
    if name.is_empty() {
        "no CAN interface named (ip -brief link lists the interfaces)".to_string()
    } else {
        format!("no CAN interface {name} (ip -brief link lists the interfaces)")
    }
}

// ------------------------------------------------- interface state (ip)

/// The state of one interface, from `ip -details -json link show dev <name>`
/// (no root needed).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IfState {
    pub name: String,
    /// The `UP` flag.
    pub up: bool,
    /// `linkinfo.info_kind`: `can`, `vcan`, ...; empty when absent.
    pub kind: String,
    /// The bit rate in bit/s (`bittiming.bitrate`); `None` for vcan or a
    /// `can` interface whose bit rate was never set.
    pub bitrate: Option<u32>,
    /// `ctrlmode` contains `LISTEN-ONLY`.
    pub listen_only: bool,
    /// The controller state text (`ERROR-ACTIVE`, `BUS-OFF`, ...).
    pub controller: Option<String>,
}

impl IfState {
    pub fn is_can(&self) -> bool {
        self.kind == "can"
    }

    pub fn is_vcan(&self) -> bool {
        self.kind == "vcan"
    }
}

/// The state of the first interface of the JSON text of
/// `ip -details -json link show dev <name>`. `None` for text that is not
/// that JSON.
pub fn parse_link_json(text: &str) -> Option<IfState> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let o = v.as_array()?.first()?;
    let name = o.get("ifname")?.as_str()?.to_string();
    let up = o.get("flags").and_then(|f| f.as_array()).is_some_and(|a| a.iter().any(|x| x == "UP"));
    let info = o.get("linkinfo");
    let kind = info.and_then(|l| l.get("info_kind")).and_then(|k| k.as_str()).unwrap_or("").to_string();
    let data = info.and_then(|l| l.get("info_data"));
    let bitrate = data
        .and_then(|d| d.get("bittiming"))
        .and_then(|b| b.get("bitrate"))
        .and_then(|b| b.as_u64())
        .and_then(|b| u32::try_from(b).ok())
        .filter(|b| *b > 0);
    let listen_only = data.and_then(|d| d.get("ctrlmode")).and_then(|m| m.as_array()).is_some_and(|a| a.iter().any(|x| x == "LISTEN-ONLY"));
    let controller = data.and_then(|d| d.get("state")).and_then(|s| s.as_str()).map(str::to_string);
    Some(IfState { name, up, kind, bitrate, listen_only, controller })
}

/// An interface name that the kernel accepts: 1 to 15 bytes, not `.` or
/// `..`, no `/`, `:`, whitespace or NUL.
pub fn valid_ifname(name: &str) -> bool {
    !name.is_empty() && name.len() <= 15 && name != "." && name != ".." && !name.chars().any(|c| c == '/' || c == ':' || c == '\0' || c.is_whitespace())
}

/// Read the state of `name` with `ip -details -json link show dev <name>`
/// (no shell, no root). `None` ("unknown") when `ip` is missing, fails or
/// gives text that is not the expected JSON.
pub fn read_state(name: &str) -> Option<IfState> {
    if !valid_ifname(name) {
        return None;
    }
    let out = Command::new("ip").args(["-details", "-json", "link", "show", "dev", name]).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    if !out.status.success() {
        return None;
    }
    parse_link_json(&String::from_utf8_lossy(&out.stdout)).filter(|s| s.name == name)
}

/// A bit rate in bit/s as text: `500 kbit/s`, `1 Mbit/s`, `83.333 kbit/s`.
pub fn rate_text(bps: u32) -> String {
    if bps >= 1_000_000 && bps.is_multiple_of(1_000_000) {
        format!("{} Mbit/s", bps / 1_000_000)
    } else if bps.is_multiple_of(1000) {
        format!("{} kbit/s", bps / 1000)
    } else {
        format!("{:.3} kbit/s", bps as f64 / 1000.0)
    }
}

/// The bit rate of this program for a bit rate in bit/s, if it is one of
/// the list (`Bitrate::ALL`).
pub fn listed_rate(bps: u32) -> Option<Bitrate> {
    if bps.is_multiple_of(1000) {
        Bitrate::from_kbit(bps / 1000)
    } else {
        None
    }
}

/// What must change before the interface matches the Connect bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    /// It matches, or it is not ours to change (another kind, unknown).
    Nothing,
    /// A `vcan` interface that is down.
    BringUp,
    /// A `can` interface: down, set the bit rate and listen-only, up.
    Configure { bitrate: u32, listen_only: bool },
}

/// The bit rate (bit/s) that the Connect bar asks for. `None`: keep the
/// bit rate of the interface. That is the case when the interface runs at
/// a bit rate that is not in the list of this program (83333) and the user
/// did not touch the bit rate box (`keep_unlisted`).
pub fn wanted_bitrate(state: Option<&IfState>, chosen: Bitrate, keep_unlisted: bool) -> Option<u32> {
    match state.and_then(|s| s.bitrate) {
        Some(b) if keep_unlisted && listed_rate(b).is_none() => None,
        _ => Some(chosen.kbit() * 1000),
    }
}

/// Decide what to change. A `can` interface is made to match the Connect
/// bar: reconfigured when it is down, its bit rate differs or is unknown,
/// or its listen-only mode differs. A `vcan` interface has no bit rate and
/// no mode: brought up when it is down. Another kind or an unknown state:
/// nothing (it is opened as it is).
pub fn plan(state: Option<&IfState>, want_bitrate: Option<u32>, want_listen_only: bool) -> Plan {
    let Some(s) = state else { return Plan::Nothing };
    if s.is_vcan() {
        return if s.up { Plan::Nothing } else { Plan::BringUp };
    }
    if !s.is_can() {
        return Plan::Nothing;
    }
    let Some(bitrate) = want_bitrate.or(s.bitrate) else { return Plan::Nothing };
    if !s.up || s.bitrate != Some(bitrate) || s.listen_only != want_listen_only {
        Plan::Configure { bitrate, listen_only: want_listen_only }
    } else {
        Plan::Nothing
    }
}

/// The script of the privileged call for a `can` interface. A constant:
/// the name, the bit rate and on/off are its arguments `$1`, `$2`, `$3`,
/// never pasted into it. `restart-ms` is not passed, so it stays.
pub const SETUP_SCRIPT: &str = r#"ip link set "$1" down && ip link set "$1" type can bitrate "$2" listen-only "$3" && ip link set "$1" up"#;
/// The script of the privileged call for a `vcan` interface.
pub const UP_SCRIPT: &str = r#"ip link set "$1" up"#;
/// The program of the privileged call (the password dialog of the desktop).
pub const PKEXEC: &str = "pkexec";

fn on_off(b: bool) -> &'static str {
    if b {
        "on"
    } else {
        "off"
    }
}

/// The argument list of the one privileged call (`pkexec /bin/sh -c
/// <script> sh <name> ...`). The name must be valid and one of `known`
/// (the CAN interfaces of this PC).
pub fn pkexec_argv(name: &str, plan: &Plan, known: &[String]) -> Result<Vec<String>, String> {
    if !valid_ifname(name) {
        return Err(format!("'{name}' is not a valid interface name"));
    }
    if !known.iter().any(|k| k == name) {
        return Err(format!("{name} is not a CAN interface of this PC"));
    }
    let mut v: Vec<String> = [PKEXEC, "/bin/sh", "-c"].iter().map(|s| s.to_string()).collect();
    match plan {
        Plan::Nothing => return Err(format!("{name}: nothing to change")),
        Plan::BringUp => v.extend([UP_SCRIPT.to_string(), "sh".to_string(), name.to_string()]),
        Plan::Configure { bitrate, listen_only } => {
            v.extend([SETUP_SCRIPT.to_string(), "sh".to_string(), name.to_string(), bitrate.to_string(), on_off(*listen_only).to_string()])
        }
    }
    Ok(v)
}

/// The command that the user can run instead (with sudo).
pub fn manual_command(name: &str, plan: &Plan) -> String {
    match plan {
        Plan::Nothing => String::new(),
        Plan::BringUp => format!("sudo ip link set up {name}"),
        Plan::Configure { bitrate, listen_only } => format!(
            "sudo ip link set {name} down && sudo ip link set {name} type can bitrate {bitrate} listen-only {} && sudo ip link set {name} up",
            on_off(*listen_only)
        ),
    }
}

/// What the change does, for the progress text.
fn plan_text(name: &str, plan: &Plan) -> String {
    match plan {
        Plan::Nothing => format!("{name}: no change"),
        Plan::BringUp => format!("bring {name} up"),
        Plan::Configure { bitrate, listen_only } => format!("set {name} to {}, listen-only {}", rate_text(*bitrate), on_off(*listen_only)),
    }
}

/// Why the interface does not match (for the error text when the app may
/// not change it).
fn mismatch_text(name: &str, state: Option<&IfState>, plan: &Plan) -> String {
    let Some(s) = state else { return format!("{name}: state unknown") };
    match plan {
        Plan::Configure { bitrate, listen_only } if s.up => {
            if s.bitrate != Some(*bitrate) {
                let cur = s.bitrate.map(rate_text).unwrap_or_else(|| "no bit rate".to_string());
                format!("{name} runs at {cur} and the Connect bar asks for {}", rate_text(*bitrate))
            } else {
                format!("{name} has listen-only {} and the Connect bar asks for listen-only {}", on_off(s.listen_only), on_off(*listen_only))
            }
        }
        _ => format!("{name} is down"),
    }
}

/// The result of a program run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunResult {
    /// The exit code (`None`: ended by a signal).
    pub code: Option<i32>,
    pub stderr: String,
}

/// The outcome of the privileged call as a clear text.
pub fn outcome(name: &str, plan: &Plan, r: &std::io::Result<RunResult>) -> Result<(), String> {
    let manual = manual_command(name, plan);
    match r {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(format!("pkexec is not installed, so {name} was not changed. Run: {manual}")),
        Err(e) => Err(format!("pkexec could not start ({e}), so {name} was not changed. Run: {manual}")),
        Ok(RunResult { code: Some(0), .. }) => Ok(()),
        Ok(RunResult { code: Some(126 | 127), .. }) => Err(format!("not authorised: the interface was not changed. Run: {manual}")),
        Ok(RunResult { code, stderr }) => {
            let line = stderr.lines().map(str::trim).find(|l| !l.is_empty());
            let why = match (line, code) {
                (Some(l), _) => l.to_string(),
                (None, Some(c)) => format!("exit code {c}"),
                (None, None) => "ended by a signal".to_string(),
            };
            Err(format!("{name}: ip failed: {why}"))
        }
    }
}

/// What still differs after the change (`None`: it matches).
pub fn differences(name: &str, state: Option<&IfState>, plan: &Plan) -> Option<String> {
    let Some(s) = state else { return Some(format!("the state of {name} could not be read again")) };
    let mut v = Vec::new();
    if !s.up {
        v.push("it is down".to_string());
    }
    if let Plan::Configure { bitrate, listen_only } = plan {
        if s.bitrate != Some(*bitrate) {
            v.push(format!("the bit rate is {}, not {}", s.bitrate.map(rate_text).unwrap_or_else(|| "unknown".to_string()), rate_text(*bitrate)));
        }
        if s.listen_only != *listen_only {
            v.push(format!("listen-only is {}, not {}", on_off(s.listen_only), on_off(*listen_only)));
        }
    }
    if v.is_empty() {
        None
    } else {
        Some(format!("{name} was changed, but {}", v.join(", ")))
    }
}

/// The system calls of `prepare`: replaced by a fake in the tests, so no
/// test runs `pkexec` or changes an interface.
pub trait IfControl: Send {
    /// The names of the CAN interfaces of this PC.
    fn interfaces(&mut self) -> Vec<String>;
    /// The state of one interface (`read_state`).
    fn read(&mut self, name: &str) -> Option<IfState>;
    /// Run the privileged program (`argv[0]` is `pkexec`).
    fn run(&mut self, argv: &[String]) -> std::io::Result<RunResult>;
}

/// The real system: sysfs, `ip`, `pkexec`.
pub struct SystemControl;

impl IfControl for SystemControl {
    fn interfaces(&mut self) -> Vec<String> {
        list_interfaces(Path::new(SYS_NET)).into_iter().map(|c| c.name).collect()
    }

    fn read(&mut self, name: &str) -> Option<IfState> {
        read_state(name)
    }

    fn run(&mut self, argv: &[String]) -> std::io::Result<RunResult> {
        let (prog, args) = argv.split_first().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "no program"))?;
        let out = Command::new(prog).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).output()?;
        Ok(RunResult { code: out.status.code(), stderr: String::from_utf8_lossy(&out.stderr).into_owned() })
    }
}

/// Make the interface `name` match the Connect bar before it is opened.
/// Reads the state (no root); when it differs and `allow` is set, changes
/// it with one privileged call (the password dialog; `progress` gets a
/// text first, since the call waits for the user), then reads it again
/// and checks it. Without `allow` a difference is an error with the
/// manual command. Returns the state to open with (`None`: unknown; the
/// interface is opened as it is).
pub fn prepare(
    ctl: &mut dyn IfControl,
    name: &str,
    chosen: Bitrate,
    keep_unlisted: bool,
    listen_only: bool,
    allow: bool,
    progress: &mut dyn FnMut(String),
) -> Result<Option<IfState>, String> {
    let state = ctl.read(name);
    let want = wanted_bitrate(state.as_ref(), chosen, keep_unlisted);
    let p = plan(state.as_ref(), want, listen_only);
    if p == Plan::Nothing {
        return Ok(state);
    }
    if !allow {
        return Err(format!(
            "{}. CANoxide does not set up the interface (Settings > Connection); run: {}",
            mismatch_text(name, state.as_ref(), &p),
            manual_command(name, &p)
        ));
    }
    let argv = pkexec_argv(name, &p, &ctl.interfaces())?;
    progress(format!("Waiting for the password dialog: {}...", plan_text(name, &p)));
    let r = ctl.run(&argv);
    outcome(name, &p, &r)?;
    let after = ctl.read(name);
    if let Some(d) = differences(name, after.as_ref(), &p) {
        return Err(d);
    }
    Ok(after)
}

// ---------------------------------------------------------- conversion

/// A frame read from the socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rx {
    Frame(CanFrame),
    /// An error frame: the error class (`can_id` without flags) and the data.
    Error { class: u32, data: [u8; 8] },
}

/// A frame of this program as a `struct can_frame`. The frame is checked
/// first (ID range, DLC 0 to 8). An RTR frame carries no data bytes.
pub fn to_raw(f: &CanFrame) -> Result<libc::can_frame, CanError> {
    f.validate()?;
    let mut r = libc::can_frame::default();
    let mut id = if f.extended { (f.id & libc::CAN_EFF_MASK) | libc::CAN_EFF_FLAG } else { f.id & libc::CAN_SFF_MASK };
    if f.rtr {
        id |= libc::CAN_RTR_FLAG;
    }
    r.can_id = id;
    r.can_dlc = f.dlc;
    if !f.rtr {
        let n = f.dlc as usize;
        r.data[..n].copy_from_slice(&f.data[..n]);
    }
    Ok(r)
}

/// A `struct can_frame` from the socket. The time stamp is left at 0 (the
/// bus thread sets it). A DLC above 8 is cut to 8; bytes beyond the DLC
/// and the data of an RTR frame are 0.
pub fn from_raw(r: &libc::can_frame) -> Rx {
    if r.can_id & libc::CAN_ERR_FLAG != 0 {
        return Rx::Error { class: r.can_id & libc::CAN_ERR_MASK, data: r.data };
    }
    let extended = r.can_id & libc::CAN_EFF_FLAG != 0;
    let rtr = r.can_id & libc::CAN_RTR_FLAG != 0;
    let id = if extended { r.can_id & libc::CAN_EFF_MASK } else { r.can_id & libc::CAN_SFF_MASK };
    let dlc = r.can_dlc.min(8);
    let mut data = [0u8; 8];
    if !rtr {
        let n = dlc as usize;
        data[..n].copy_from_slice(&r.data[..n]);
    }
    Rx::Frame(CanFrame { id, extended, rtr, dlc, data, timestamp_us: 0, dir: Dir::Rx })
}

// ---------------------------------------------------------- bus state

/// The controller state from the error frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    #[default]
    Ok,
    Warning,
    Passive,
    BusOff,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BusState {
    pub level: Level,
    /// A controller buffer overflowed (frames lost).
    pub lost: bool,
}

impl BusState {
    /// Take one error frame into account.
    pub fn apply(&mut self, class: u32, data: &[u8; 8]) {
        if class & libc::CAN_ERR_CRTL != 0 {
            let c = data[1] as libc::c_int;
            if c & (libc::CAN_ERR_CRTL_RX_OVERFLOW | libc::CAN_ERR_CRTL_TX_OVERFLOW) != 0 {
                self.lost = true;
            }
            if c & (libc::CAN_ERR_CRTL_RX_PASSIVE | libc::CAN_ERR_CRTL_TX_PASSIVE) != 0 {
                self.level = Level::Passive;
            } else if c & (libc::CAN_ERR_CRTL_RX_WARNING | libc::CAN_ERR_CRTL_TX_WARNING) != 0 {
                self.level = Level::Warning;
            } else if c & libc::CAN_ERR_CRTL_ACTIVE != 0 {
                self.level = Level::Ok;
            }
        }
        if class & libc::CAN_ERR_BUSOFF != 0 {
            self.level = Level::BusOff;
        }
        if class & libc::CAN_ERR_RESTARTED != 0 {
            self.level = Level::Ok;
        }
    }

    /// The words of the other backends: "OK", "Error warning", "Error
    /// passive", "Bus off", with ", frames lost".
    pub fn text(&self) -> String {
        let s = match self.level {
            Level::Ok => "OK",
            Level::Warning => "Error warning",
            Level::Passive => "Error passive",
            Level::BusOff => "Bus off",
        };
        if self.lost {
            format!("{s}, frames lost")
        } else {
            s.to_string()
        }
    }
}

// ---------------------------------------------------------- the adapter

fn errno() -> std::io::Error {
    std::io::Error::last_os_error()
}

pub struct SocketCanAdapter {
    /// The sysfs folder of the interfaces (`SYS_NET`; a temp folder in a test).
    sys: PathBuf,
    fd: Option<OwnedFd>,
    name: String,
    bitrate: Bitrate,
    listen_only: bool,
    state: BusState,
}

impl Default for SocketCanAdapter {
    fn default() -> Self {
        SocketCanAdapter::new()
    }
}

impl SocketCanAdapter {
    pub fn new() -> SocketCanAdapter {
        SocketCanAdapter::with_sys_dir(PathBuf::from(SYS_NET))
    }

    /// An adapter that reads the interfaces from `dir` instead of sysfs.
    pub fn with_sys_dir(dir: PathBuf) -> SocketCanAdapter {
        SocketCanAdapter { sys: dir, fd: None, name: String::new(), bitrate: Bitrate::K250, listen_only: false, state: BusState::default() }
    }

    /// The name of the interface with this index (from sysfs).
    fn name_of(&self, index: u32) -> Option<String> {
        let rd = std::fs::read_dir(&self.sys).ok()?;
        rd.filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .find(|n| interface_in(&self.sys, n).is_some_and(|(i, _, _)| i == index))
    }

    fn is_up(&self) -> bool {
        interface_in(&self.sys, &self.name).is_some_and(|(_, _, up)| up)
    }

    fn raw_fd(&self) -> Result<libc::c_int, CanError> {
        self.fd.as_ref().map(|f| f.as_raw_fd()).ok_or_else(|| CanError::new("channel not open"))
    }

    /// Create the socket, set the error filter and bind it to the interface.
    fn open_socket(index: u32) -> std::io::Result<OwnedFd> {
        // SAFETY: socket() takes no pointers; a result >= 0 is a new file
        // descriptor that only this OwnedFd owns (closed on drop).
        let fd = unsafe { libc::socket(libc::PF_CAN, libc::SOCK_RAW | libc::SOCK_CLOEXEC, libc::CAN_RAW) };
        if fd < 0 {
            return Err(errno());
        }
        // SAFETY: fd is a valid descriptor returned above and owned by no one else.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let mask: libc::can_err_mask_t = ERR_FILTER;
        // SAFETY: the option value points to a live u32 and the length is its size.
        let r = unsafe {
            libc::setsockopt(
                fd.as_raw_fd(),
                libc::SOL_CAN_RAW,
                libc::CAN_RAW_ERR_FILTER,
                &mask as *const libc::can_err_mask_t as *const libc::c_void,
                std::mem::size_of::<libc::can_err_mask_t>() as libc::socklen_t,
            )
        };
        if r < 0 {
            return Err(errno());
        }
        let addr = libc::sockaddr_can { can_family: libc::AF_CAN as libc::sa_family_t, can_ifindex: index as libc::c_int, ..Default::default() };
        // SAFETY: addr is a live sockaddr_can and the length is its size.
        let r = unsafe {
            libc::bind(fd.as_raw_fd(), &addr as *const libc::sockaddr_can as *const libc::sockaddr, std::mem::size_of::<libc::sockaddr_can>() as libc::socklen_t)
        };
        if r < 0 {
            return Err(errno());
        }
        Ok(fd)
    }

    /// Read one frame without waiting. `Ok(None)`: nothing to read.
    fn read_one(&mut self, fd: libc::c_int) -> Result<Option<Rx>, CanError> {
        loop {
            let mut r = libc::can_frame::default();
            // SAFETY: the buffer is a live can_frame of CAN_MTU bytes.
            let n = unsafe { libc::recv(fd, &mut r as *mut libc::can_frame as *mut libc::c_void, CAN_MTU, libc::MSG_DONTWAIT) };
            if n < 0 {
                let e = errno();
                return match e.raw_os_error() {
                    Some(libc::EINTR) => continue,
                    Some(libc::EAGAIN) => Ok(None),
                    Some(libc::ENETDOWN) => Err(CanError::new(down_text(&self.name, self.bitrate))),
                    _ => Err(CanError::new(format!("{}: receive failed: {e}", self.name))),
                };
            }
            if n as usize != CAN_MTU {
                // Not a classic frame (CAN FD is not enabled): skip it.
                continue;
            }
            return Ok(Some(from_raw(&r)));
        }
    }
}

impl CanAdapter for SocketCanAdapter {
    fn name(&self) -> String {
        if self.name.is_empty() {
            "SocketCAN".to_string()
        } else {
            format!("SocketCAN {}", self.name)
        }
    }

    fn list_channels(&mut self) -> Result<Vec<ChannelInfo>, CanError> {
        Ok(list_interfaces(&self.sys))
    }

    fn open(&mut self, channel: u32, bitrate: Bitrate, listen_only: bool) -> Result<(), CanError> {
        self.close();
        let Some(name) = self.name_of(channel) else {
            return Err(CanError::new(format!("no network interface with index {channel} (ip -brief link lists the interfaces)")));
        };
        let (index, can, up) = interface_in(&self.sys, &name).ok_or_else(|| CanError::new(missing_text(&name)))?;
        if !can {
            return Err(CanError::new(format!("{name} is not a CAN interface")));
        }
        if !up {
            return Err(CanError::new(down_text(&name, bitrate)));
        }
        let fd = Self::open_socket(index).map_err(|e| match e.raw_os_error() {
            Some(libc::ENODEV) | Some(libc::ENXIO) => CanError::new(missing_text(&name)),
            Some(libc::ENETDOWN) => CanError::new(down_text(&name, bitrate)),
            _ => CanError::new(format!("{name}: {e}")),
        })?;
        self.fd = Some(fd);
        self.name = name;
        self.bitrate = bitrate;
        self.listen_only = listen_only;
        self.state = BusState::default();
        Ok(())
    }

    fn close(&mut self) {
        self.fd = None;
    }

    fn send(&mut self, frame: &CanFrame) -> Result<(), CanError> {
        let fd = self.raw_fd()?;
        if self.listen_only {
            return Err(CanError::new("listen-only mode: sending is disabled"));
        }
        let r = to_raw(frame)?;
        loop {
            // SAFETY: the buffer is a live can_frame of CAN_MTU bytes.
            let n = unsafe { libc::send(fd, &r as *const libc::can_frame as *const libc::c_void, CAN_MTU, libc::MSG_DONTWAIT) };
            if n == CAN_MTU as isize {
                return Ok(());
            }
            if n >= 0 {
                return Err(CanError::new(format!("{}: frame sent only in part ({n} bytes)", self.name)));
            }
            let e = errno();
            return match e.raw_os_error() {
                Some(libc::EINTR) => continue,
                Some(libc::ENOBUFS) | Some(libc::EAGAIN) => Err(CanError::new(format!(
                    "{}: the transmit queue is full (no other node acknowledges, the bus is off or too busy); frame not sent",
                    self.name
                ))),
                Some(libc::ENETDOWN) => Err(CanError::new(down_text(&self.name, self.bitrate))),
                _ => Err(CanError::new(format!("{}: send failed: {e}", self.name))),
            };
        }
    }

    fn receive(&mut self, timeout: Duration) -> Result<Option<CanFrame>, CanError> {
        let fd = self.raw_fd()?;
        let end = Instant::now() + timeout;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let ms = left.as_micros().div_ceil(1000).min(i32::MAX as u128) as libc::c_int;
            let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            // SAFETY: p is one live pollfd and the count is 1.
            let r = unsafe { libc::poll(&mut p, 1, ms) };
            if r < 0 {
                let e = errno();
                if e.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                return Err(CanError::new(format!("{}: poll failed: {e}", self.name)));
            }
            if r == 0 {
                return Ok(None);
            }
            if p.revents & libc::POLLNVAL != 0 {
                return Err(CanError::new(format!("{}: the socket is not valid", self.name)));
            }
            match self.read_one(fd)? {
                Some(Rx::Frame(f)) => return Ok(Some(f)),
                Some(Rx::Error { class, data }) => {
                    self.state.apply(class, &data);
                    if Instant::now() >= end {
                        return Ok(None);
                    }
                }
                // Ready but nothing to read: return, do not spin.
                None => return Ok(None),
            }
        }
    }

    fn status(&mut self) -> String {
        if self.fd.is_none() {
            return "closed".to_string();
        }
        if !self.is_up() {
            return format!("{} is down", self.name);
        }
        self.state.text()
    }
}


/// A fake `IfControl` for the tests (no process, no interface change).
#[cfg(test)]
pub(crate) mod fake {
    use super::*;

    /// A fake system: the states it reports (one per read, the last one
    /// repeats), the exit code of the privileged call, and a log of calls.
    pub(crate) struct FakeControl {
        pub states: Vec<Option<IfState>>,
        pub code: std::io::Result<i32>,
        pub log: std::sync::Arc<std::sync::Mutex<FakeLog>>,
    }

    #[derive(Default, Debug)]
    pub(crate) struct FakeLog {
        pub reads: usize,
        pub runs: Vec<Vec<String>>,
    }

    impl IfControl for FakeControl {
        fn interfaces(&mut self) -> Vec<String> {
            self.states.iter().flatten().map(|s| s.name.clone()).collect()
        }

        fn read(&mut self, _name: &str) -> Option<IfState> {
            let mut l = self.log.lock().unwrap();
            let s = self.states.get(l.reads).or(self.states.last()).cloned().flatten();
            l.reads += 1;
            s
        }

        fn run(&mut self, argv: &[String]) -> std::io::Result<RunResult> {
            self.log.lock().unwrap().runs.push(argv.to_vec());
            match &self.code {
                Ok(c) => Ok(RunResult { code: Some(*c), stderr: String::new() }),
                Err(e) => Err(std::io::Error::from(e.kind())),
            }
        }
    }

    pub(crate) fn fake(states: Vec<Option<IfState>>, code: std::io::Result<i32>) -> (FakeControl, std::sync::Arc<std::sync::Mutex<FakeLog>>) {
        let log = std::sync::Arc::new(std::sync::Mutex::new(FakeLog::default()));
        (FakeControl { states, code, log: log.clone() }, log)
    }
}

#[cfg(test)]
mod tests {
    use super::fake::fake;
    use super::*;

    fn raw(id: u32, dlc: u8, data: &[u8]) -> libc::can_frame {
        let mut r = libc::can_frame::default();
        r.can_id = id;
        r.can_dlc = dlc;
        r.data[..data.len()].copy_from_slice(data);
        r
    }

    #[test]
    fn frame_to_raw_and_back() {
        for dlc in 0..=8u8 {
            let bytes: Vec<u8> = (1..=dlc).collect();
            let f = CanFrame::new(0x123, &bytes);
            let r = to_raw(&f).unwrap();
            assert_eq!(r.can_id, 0x123);
            assert_eq!(r.can_dlc, dlc);
            assert_eq!(&r.data[..dlc as usize], &bytes[..]);
            assert!(r.data[dlc as usize..].iter().all(|b| *b == 0));
            let mut back = f;
            back.dir = Dir::Rx;
            assert_eq!(from_raw(&r), Rx::Frame(back), "DLC {dlc}");
        }
        // 11 bit: the largest ID; no flag bits.
        let r = to_raw(&CanFrame::new(0x7FF, &[1])).unwrap();
        assert_eq!(r.can_id, 0x7FF);
        // 29 bit: CAN_EFF_FLAG.
        let mut f = CanFrame::new(0x18FE_F100, &[0xAA, 0xBB]);
        f.extended = true;
        let r = to_raw(&f).unwrap();
        assert_eq!(r.can_id, 0x18FE_F100 | libc::CAN_EFF_FLAG);
        let mut want = f;
        want.dir = Dir::Rx;
        assert_eq!(from_raw(&r), Rx::Frame(want));
        // An extended frame with a small ID stays extended.
        let mut f = CanFrame::new(0x123, &[]);
        f.extended = true;
        assert_eq!(to_raw(&f).unwrap().can_id, 0x123 | libc::CAN_EFF_FLAG);
        // RTR: the flag and the DLC, no data.
        let mut f = CanFrame::new(0x701, &[]);
        f.rtr = true;
        f.dlc = 1;
        f.data[0] = 0x55;
        let r = to_raw(&f).unwrap();
        assert_eq!((r.can_id, r.can_dlc, r.data), (0x701 | libc::CAN_RTR_FLAG, 1, [0; 8]));
        let Rx::Frame(b) = from_raw(&r) else { panic!("not a frame") };
        assert!(b.rtr && !b.extended && b.id == 0x701 && b.dlc == 1 && b.payload().is_empty());
        // Extended RTR.
        let mut f = CanFrame::new(0x1234_5678, &[]);
        f.extended = true;
        f.rtr = true;
        assert_eq!(to_raw(&f).unwrap().can_id, 0x1234_5678 | libc::CAN_EFF_FLAG | libc::CAN_RTR_FLAG);
    }

    #[test]
    fn frame_checks_and_raw_edges() {
        // Out of range and DLC above 8 are refused before the socket.
        assert!(to_raw(&CanFrame::new(0x800, &[])).is_err());
        let mut f = CanFrame::new(0x1, &[]);
        f.dlc = 9;
        assert!(to_raw(&f).is_err());
        let mut f = CanFrame::new(0x2000_0000, &[]);
        f.extended = true;
        assert!(to_raw(&f).is_err());
        // From the socket: a DLC above 8 is cut, an RTR frame has no data,
        // bytes beyond the DLC are 0.
        let Rx::Frame(f) = from_raw(&raw(0x10, 12, &[1, 2, 3, 4, 5, 6, 7, 8])) else { panic!() };
        assert_eq!((f.dlc, f.data), (8, [1, 2, 3, 4, 5, 6, 7, 8]));
        let Rx::Frame(f) = from_raw(&raw(0x10 | libc::CAN_RTR_FLAG, 4, &[9, 9, 9, 9])) else { panic!() };
        assert!(f.rtr && f.dlc == 4 && f.data == [0; 8]);
        let Rx::Frame(f) = from_raw(&raw(0x10, 2, &[1, 2, 3, 4])) else { panic!() };
        assert_eq!(f.data, [1, 2, 0, 0, 0, 0, 0, 0]);
        // An 11 bit ID from the socket is masked to 11 bits.
        let Rx::Frame(f) = from_raw(&raw(0x7FF, 0, &[])) else { panic!() };
        assert!(!f.extended && f.id == 0x7FF && f.dir == Dir::Rx);
        // An error frame is never a data frame.
        let r = raw(libc::CAN_ERR_FLAG | libc::CAN_ERR_BUSOFF, 8, &[0; 8]);
        assert_eq!(from_raw(&r), Rx::Error { class: libc::CAN_ERR_BUSOFF, data: [0; 8] });
    }

    #[test]
    fn error_frames_to_status() {
        let crtl = |c: libc::c_int| {
            let mut d = [0u8; 8];
            d[1] = c as u8;
            d
        };
        let mut s = BusState::default();
        assert_eq!(s.text(), "OK");
        s.apply(libc::CAN_ERR_CRTL, &crtl(libc::CAN_ERR_CRTL_RX_WARNING));
        assert_eq!(s.text(), "Error warning");
        s.apply(libc::CAN_ERR_CRTL, &crtl(libc::CAN_ERR_CRTL_TX_WARNING));
        assert_eq!(s.text(), "Error warning");
        s.apply(libc::CAN_ERR_CRTL, &crtl(libc::CAN_ERR_CRTL_TX_PASSIVE));
        assert_eq!(s.text(), "Error passive");
        s.apply(libc::CAN_ERR_CRTL, &crtl(libc::CAN_ERR_CRTL_RX_PASSIVE | libc::CAN_ERR_CRTL_RX_WARNING));
        assert_eq!(s.text(), "Error passive");
        s.apply(libc::CAN_ERR_BUSOFF, &[0; 8]);
        assert_eq!(s.text(), "Bus off");
        s.apply(libc::CAN_ERR_RESTARTED, &[0; 8]);
        assert_eq!(s.text(), "OK");
        s.apply(libc::CAN_ERR_CRTL, &crtl(libc::CAN_ERR_CRTL_TX_PASSIVE));
        s.apply(libc::CAN_ERR_CRTL, &crtl(libc::CAN_ERR_CRTL_ACTIVE));
        assert_eq!(s.text(), "OK");
        // Unspecified controller problem: no change.
        s.apply(libc::CAN_ERR_CRTL, &crtl(libc::CAN_ERR_CRTL_UNSPEC));
        assert_eq!(s.text(), "OK");
        s.apply(libc::CAN_ERR_CRTL, &crtl(libc::CAN_ERR_CRTL_RX_OVERFLOW));
        assert_eq!(s.text(), "OK, frames lost");
        s.apply(libc::CAN_ERR_CRTL | libc::CAN_ERR_BUSOFF, &crtl(libc::CAN_ERR_CRTL_TX_PASSIVE));
        assert_eq!(s.text(), "Bus off, frames lost");
        // The filter of the socket asks for exactly these classes.
        assert_eq!(ERR_FILTER, libc::CAN_ERR_CRTL | libc::CAN_ERR_BUSOFF | libc::CAN_ERR_RESTARTED);
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> TempDir {
            let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
            let p = std::env::temp_dir().join(format!("canoxide_socketcan_{name}_{}_{nanos}", std::process::id()));
            std::fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }

        fn iface(&self, name: &str, index: u32, kind: u16, flags: &str) {
            let d = self.0.join(name);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("ifindex"), format!("{index}\n")).unwrap();
            std::fs::write(d.join("type"), format!("{kind}\n")).unwrap();
            std::fs::write(d.join("flags"), format!("{flags}\n")).unwrap();
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The interface list of a sysfs folder: a CAN interface up, one down,
    /// a non-CAN interface; the index and the up bit.
    #[test]
    fn interface_list_from_folder() {
        let t = TempDir::new("list");
        t.iface("vcan0", 7, 280, "0xc1");
        t.iface("can1", 5, 280, "0x80");
        t.iface("lo", 1, 772, "0x9");
        t.iface("eth0", 2, 1, "0x1003");
        std::fs::create_dir_all(t.0.join("broken")).unwrap();
        let v = list_interfaces(&t.0);
        assert_eq!(
            v,
            vec![ChannelInfo { handle: 5, name: "can1".into(), available: false }, ChannelInfo { handle: 7, name: "vcan0".into(), available: true }]
        );
        assert!(list_interfaces(&t.0.join("missing")).is_empty());
        let mut a = SocketCanAdapter::with_sys_dir(t.0.clone());
        assert_eq!(a.list_channels().unwrap(), v);
        // Name to index, with the clear errors.
        assert_eq!(index_in(&t.0, "vcan0"), Ok(7));
        assert_eq!(index_in(&t.0, " can1 "), Ok(5));
        assert_eq!(index_in(&t.0, "can9").unwrap_err().0, "no CAN interface can9 (ip -brief link lists the interfaces)");
        assert_eq!(index_in(&t.0, "eth0").unwrap_err().0, "eth0 is not a CAN interface");
        assert!(index_in(&t.0, "../x").is_err() && index_in(&t.0, "").is_err() && index_in(&t.0, "..").is_err());
        // Open: a down interface names the fix (bit rate of the argument),
        // a missing index and a non-CAN interface fail clearly. Nothing is
        // opened in these cases.
        assert_eq!(a.open(5, Bitrate::K500, false).unwrap_err().0, "can1 is down: sudo ip link set can1 up type can bitrate 500000");
        assert!(a.open(99, Bitrate::K250, false).unwrap_err().0.contains("no network interface with index 99"));
        assert_eq!(a.open(2, Bitrate::K250, false).unwrap_err().0, "eth0 is not a CAN interface");
        assert_eq!(a.status(), "closed");
        assert!(a.send(&CanFrame::new(1, &[])).is_err());
        assert!(a.receive(Duration::ZERO).is_err());
    }

    #[test]
    fn flag_parsing_and_texts() {
        assert_eq!(parse_flags("0x1c1"), Some(0x1c1));
        assert_eq!(parse_flags("0X80\n"), Some(0x80));
        assert_eq!(parse_flags("zz"), None);
        assert_eq!(down_text("can0", Bitrate::K250), "can0 is down: sudo ip link set can0 up type can bitrate 250000");
        assert_eq!(down_text("vcan0", Bitrate::K250), "vcan0 is down: sudo ip link set up vcan0");
        assert_eq!(up_command("can1", Bitrate::M1), "sudo ip link set can1 up type can bitrate 1000000");
        assert!(missing_text("can0").starts_with("no CAN interface can0"));
        assert_eq!(SocketCanAdapter::new().name(), "SocketCAN");
    }

    // ------------------------------------------- interface state and setup

    /// Synthetic `ip -details -json link show dev` answers.
    const IP_CAN_UP_LO: &str = r#"[{"ifindex":9,"ifname":"can7","flags":["NOARP","UP","LOWER_UP","ECHO"],"mtu":16,"link_type":"can","linkinfo":{"info_kind":"can","info_data":{"ctrlmode":["LISTEN-ONLY"],"ctrlmode_supported":["LOOPBACK","LISTEN-ONLY"],"state":"ERROR-ACTIVE","restart_ms":100,"bittiming":{"bitrate":500000,"sample_point":"0.875"},"clock":8000000}}}]"#;
    const IP_CAN_DOWN: &str = r#"[{"ifindex":10,"ifname":"can8","flags":["NOARP","ECHO"],"mtu":16,"link_type":"can","linkinfo":{"info_kind":"can","info_data":{"ctrlmode_supported":["LISTEN-ONLY"],"state":"STOPPED","restart_ms":0,"clock":8000000}}}]"#;
    const IP_VCAN: &str = r#"[{"ifindex":11,"ifname":"vcan9","flags":["NOARP","UP","LOWER_UP"],"mtu":72,"link_type":"can","linkinfo":{"info_kind":"vcan"}}]"#;
    const IP_ETH: &str = r#"[{"ifindex":2,"ifname":"eth9","flags":["BROADCAST","MULTICAST","UP"],"mtu":1500,"link_type":"ether"}]"#;

    fn st(name: &str, kind: &str, up: bool, bitrate: Option<u32>, listen_only: bool) -> IfState {
        IfState { name: name.into(), up, kind: kind.into(), bitrate, listen_only, controller: None }
    }

    #[test]
    fn ip_json_parsing() {
        let s = parse_link_json(IP_CAN_UP_LO).unwrap();
        assert_eq!(
            s,
            IfState { name: "can7".into(), up: true, kind: "can".into(), bitrate: Some(500_000), listen_only: true, controller: Some("ERROR-ACTIVE".into()) }
        );
        assert!(s.is_can() && !s.is_vcan());
        let s = parse_link_json(IP_CAN_DOWN).unwrap();
        assert_eq!((s.up, s.kind.as_str(), s.bitrate, s.listen_only, s.controller.as_deref()), (false, "can", None, false, Some("STOPPED")));
        let s = parse_link_json(IP_VCAN).unwrap();
        assert_eq!(s, st("vcan9", "vcan", true, None, false));
        let s = parse_link_json(IP_ETH).unwrap();
        assert_eq!(s, st("eth9", "", true, None, false));
        for bad in ["", "[", "{}", "[]", "[{}]", "not json", r#"[{"ifname":5}]"#] {
            assert_eq!(parse_link_json(bad), None, "{bad}");
        }
    }

    #[test]
    fn rate_texts() {
        assert_eq!(rate_text(500_000), "500 kbit/s");
        assert_eq!(rate_text(1_000_000), "1 Mbit/s");
        assert_eq!(rate_text(83_333), "83.333 kbit/s");
        assert_eq!(listed_rate(250_000), Some(Bitrate::K250));
        assert_eq!(listed_rate(83_333), None);
        assert_eq!(listed_rate(100_000), None);
    }

    #[test]
    fn plan_branches() {
        let can = |up, br, lo| st("can0", "can", up, br, lo);
        // can: matches.
        assert_eq!(plan(Some(&can(true, Some(500_000), false)), Some(500_000), false), Plan::Nothing);
        assert_eq!(plan(Some(&can(true, Some(500_000), true)), Some(500_000), true), Plan::Nothing);
        // can: down, bit rate differs, bit rate unknown, listen-only differs.
        let cfg = |b, lo| Plan::Configure { bitrate: b, listen_only: lo };
        assert_eq!(plan(Some(&can(false, Some(500_000), false)), Some(500_000), false), cfg(500_000, false));
        assert_eq!(plan(Some(&can(true, Some(250_000), false)), Some(500_000), false), cfg(500_000, false));
        assert_eq!(plan(Some(&can(true, None, false)), Some(500_000), false), cfg(500_000, false));
        assert_eq!(plan(Some(&can(true, Some(500_000), false)), Some(500_000), true), cfg(500_000, true));
        assert_eq!(plan(Some(&can(true, Some(500_000), true)), Some(500_000), false), cfg(500_000, false));
        // can: keep the bit rate of the interface (None).
        assert_eq!(plan(Some(&can(true, Some(83_333), false)), None, false), Plan::Nothing);
        assert_eq!(plan(Some(&can(true, Some(83_333), false)), None, true), cfg(83_333, true));
        assert_eq!(plan(Some(&can(false, Some(83_333), false)), None, false), cfg(83_333, false));
        assert_eq!(plan(Some(&can(false, None, false)), None, false), Plan::Nothing);
        // vcan: only up.
        assert_eq!(plan(Some(&st("vcan0", "vcan", true, None, false)), Some(500_000), true), Plan::Nothing);
        assert_eq!(plan(Some(&st("vcan0", "vcan", false, None, false)), Some(500_000), true), Plan::BringUp);
        // Another kind, unknown: nothing.
        assert_eq!(plan(Some(&st("slcan0", "slcan", false, None, false)), Some(500_000), false), Plan::Nothing);
        assert_eq!(plan(None, Some(500_000), false), Plan::Nothing);
        // The wanted bit rate: an unlisted rate is kept only while the box
        // is untouched.
        let odd = can(true, Some(83_333), false);
        assert_eq!(wanted_bitrate(Some(&odd), Bitrate::K250, true), None);
        assert_eq!(wanted_bitrate(Some(&odd), Bitrate::K250, false), Some(250_000));
        assert_eq!(wanted_bitrate(Some(&can(true, Some(500_000), false)), Bitrate::K250, true), Some(250_000));
        assert_eq!(wanted_bitrate(None, Bitrate::K125, true), Some(125_000));
    }

    #[test]
    fn pkexec_arguments() {
        let known: Vec<String> = ["can0", "vcan0"].iter().map(|s| s.to_string()).collect();
        let cfg = Plan::Configure { bitrate: 500_000, listen_only: true };
        assert_eq!(
            pkexec_argv("can0", &cfg, &known).unwrap(),
            vec![
                "pkexec",
                "/bin/sh",
                "-c",
                r#"ip link set "$1" down && ip link set "$1" type can bitrate "$2" listen-only "$3" && ip link set "$1" up"#,
                "sh",
                "can0",
                "500000",
                "on"
            ]
        );
        let off = Plan::Configure { bitrate: 125_000, listen_only: false };
        assert_eq!(pkexec_argv("can0", &off, &known).unwrap()[5..], ["can0", "125000", "off"]);
        assert_eq!(pkexec_argv("vcan0", &Plan::BringUp, &known).unwrap(), vec!["pkexec", "/bin/sh", "-c", r#"ip link set "$1" up"#, "sh", "vcan0"]);
        // The script is a constant: the name never appears in it.
        assert!(!SETUP_SCRIPT.contains("can0") && !UP_SCRIPT.contains("vcan0"));
        // Name checks (the kernel rule, then the interface list).
        for bad in ["a b", "x/y", "abcdefghijklmnop", "", "can0;reboot", "can0:1", ".", "..", "tab\there"] {
            assert!(pkexec_argv(bad, &cfg, &known).is_err(), "{bad:?} accepted");
        }
        assert_eq!(pkexec_argv("can0;reboot", &cfg, &known).unwrap_err(), "can0;reboot is not a CAN interface of this PC");
        assert_eq!(pkexec_argv("a b", &cfg, &known).unwrap_err(), "'a b' is not a valid interface name");
        assert!(valid_ifname("abcdefghijklmno") && !valid_ifname("abcdefghijklmnop"));
        assert_eq!(pkexec_argv("can9", &cfg, &known).unwrap_err(), "can9 is not a CAN interface of this PC");
        assert!(pkexec_argv("can0", &Plan::Nothing, &known).is_err());
        // The manual commands.
        assert_eq!(
            manual_command("can0", &cfg),
            "sudo ip link set can0 down && sudo ip link set can0 type can bitrate 500000 listen-only on && sudo ip link set can0 up"
        );
        assert_eq!(manual_command("vcan0", &Plan::BringUp), "sudo ip link set up vcan0");
    }

    #[test]
    fn pkexec_outcomes() {
        let p = Plan::Configure { bitrate: 250_000, listen_only: false };
        let r = |code: Option<i32>, err: &str| Ok(RunResult { code, stderr: err.to_string() });
        assert_eq!(outcome("can0", &p, &r(Some(0), "")), Ok(()));
        for c in [126, 127] {
            let e = outcome("can0", &p, &r(Some(c), "Error executing command as another user: Not authorized")).unwrap_err();
            assert!(e.starts_with("not authorised: the interface was not changed. Run: sudo ip link set can0 down"), "{e}");
        }
        let e = outcome("can0", &p, &r(Some(2), "\nRTNETLINK answers: Device or resource busy\nmore\n")).unwrap_err();
        assert_eq!(e, "can0: ip failed: RTNETLINK answers: Device or resource busy");
        assert_eq!(outcome("can0", &p, &r(Some(1), "")).unwrap_err(), "can0: ip failed: exit code 1");
        assert_eq!(outcome("can0", &p, &r(None, "")).unwrap_err(), "can0: ip failed: ended by a signal");
        let e = outcome("can0", &p, &Err(std::io::Error::from(std::io::ErrorKind::NotFound))).unwrap_err();
        assert!(e.starts_with("pkexec is not installed, so can0 was not changed. Run: sudo ip link set can0 down"), "{e}");
        // The check after the change.
        assert_eq!(differences("can0", Some(&st("can0", "can", true, Some(250_000), false)), &p), None);
        assert_eq!(
            differences("can0", Some(&st("can0", "can", false, Some(500_000), true)), &p).unwrap(),
            "can0 was changed, but it is down, the bit rate is 500 kbit/s, not 250 kbit/s, listen-only is on, not off"
        );
        assert_eq!(differences("can0", None, &p).unwrap(), "the state of can0 could not be read again");
        assert_eq!(differences("vcan0", Some(&st("vcan0", "vcan", true, None, false)), &Plan::BringUp), None);
    }

    #[test]
    fn prepare_with_fake_system() {
        let at = |br, lo| Some(st("can0", "can", true, Some(br), lo));
        let mut texts = Vec::new();
        // Match: one read, no call.
        let (mut f, log) = fake(vec![at(500_000, false)], Ok(0));
        let r = prepare(&mut f, "can0", Bitrate::K500, true, false, true, &mut |t| texts.push(t));
        assert_eq!(r, Ok(at(500_000, false)));
        assert_eq!({ let l = log.lock().unwrap(); (l.reads, l.runs.len()) }, (1, 0));
        assert!(texts.is_empty());
        // Mismatch: one call with the argv, then a second read.
        let (mut f, log) = fake(vec![at(250_000, false), at(500_000, true)], Ok(0));
        let r = prepare(&mut f, "can0", Bitrate::K500, true, true, true, &mut |t| texts.push(t));
        assert_eq!(r, Ok(at(500_000, true)));
        let l = log.lock().unwrap();
        assert_eq!(l.reads, 2);
        assert_eq!(l.runs, vec![pkexec_argv("can0", &Plan::Configure { bitrate: 500_000, listen_only: true }, &["can0".to_string()]).unwrap()]);
        drop(l);
        assert_eq!(texts, ["Waiting for the password dialog: set can0 to 500 kbit/s, listen-only on..."]);
        // Cancelled in the dialog: the error text, no second read.
        let (mut f, log) = fake(vec![at(250_000, false)], Ok(126));
        let e = prepare(&mut f, "can0", Bitrate::K500, true, false, true, &mut |_| {}).unwrap_err();
        assert!(e.starts_with("not authorised: the interface was not changed. Run: sudo ip link set can0 down"), "{e}");
        assert_eq!({ let l = log.lock().unwrap(); (l.reads, l.runs.len()) }, (1, 1));
        // Changed, but the second read differs.
        let (mut f, _) = fake(vec![at(250_000, false), at(250_000, false)], Ok(0));
        let e = prepare(&mut f, "can0", Bitrate::K500, true, false, true, &mut |_| {}).unwrap_err();
        assert_eq!(e, "can0 was changed, but the bit rate is 250 kbit/s, not 500 kbit/s");
        // Not allowed (setting off): an error with the manual command, no call.
        let (mut f, log) = fake(vec![at(250_000, false)], Ok(0));
        let e = prepare(&mut f, "can0", Bitrate::K500, true, false, false, &mut |_| {}).unwrap_err();
        assert_eq!(
            e,
            "can0 runs at 250 kbit/s and the Connect bar asks for 500 kbit/s. CANoxide does not set up the interface (Settings > Connection); run: sudo ip link set can0 down && sudo ip link set can0 type can bitrate 500000 listen-only off && sudo ip link set can0 up"
        );
        assert!(log.lock().unwrap().runs.is_empty());
        // An unlisted bit rate with an untouched box: no call.
        let (mut f, log) = fake(vec![at(83_333, false)], Ok(0));
        assert_eq!(prepare(&mut f, "can0", Bitrate::K250, true, false, true, &mut |_| {}), Ok(at(83_333, false)));
        assert!(log.lock().unwrap().runs.is_empty());
        // Unknown state (no ip): opened as it is.
        let (mut f, log) = fake(vec![None], Ok(0));
        assert_eq!(prepare(&mut f, "can0", Bitrate::K250, false, false, true, &mut |_| {}), Ok(None));
        assert!(log.lock().unwrap().runs.is_empty());
        // vcan down: brought up.
        let (mut f, log) = fake(vec![Some(st("vcan0", "vcan", false, None, false)), Some(st("vcan0", "vcan", true, None, false))], Ok(0));
        assert!(prepare(&mut f, "vcan0", Bitrate::K250, true, false, true, &mut |_| {}).is_ok());
        assert_eq!(log.lock().unwrap().runs, vec![vec!["pkexec", "/bin/sh", "-c", UP_SCRIPT, "sh", "vcan0"]]);
        // pkexec missing.
        let (mut f, _) = fake(vec![at(250_000, false)], Err(std::io::Error::from(std::io::ErrorKind::NotFound)));
        let e = prepare(&mut f, "can0", Bitrate::K500, true, false, true, &mut |_| {}).unwrap_err();
        assert!(e.starts_with("pkexec is not installed"), "{e}");
    }

    /// The state read of a vcan interface (only `ip`, no root).
    #[test]
    #[ignore]
    fn socketcan_vcan_state_read() {
        let Some(n) = vcan() else { return };
        let s = read_state(&n).expect("ip gave no state");
        assert_eq!((s.name.as_str(), s.kind.as_str(), s.up, s.bitrate), (n.as_str(), "vcan", true, None));
        assert_eq!(read_state("vcan_missing9"), None);
        assert_eq!(read_state("a b"), None);
    }

    // ------------------------------------------------ on a vcan interface
    //
    // Run with CANOXIDE_VCAN=vcan0 cargo test socketcan_vcan_ -- --ignored.
    // Only a vcan* interface is opened.

    fn vcan() -> Option<String> {
        match std::env::var("CANOXIDE_VCAN") {
            Ok(n) if !n.trim().is_empty() => {
                let n = n.trim().to_string();
                assert!(n.starts_with("vcan"), "CANOXIDE_VCAN={n}: only a vcan interface may be used by the tests");
                Some(n)
            }
            _ => {
                eprintln!("skipped: set CANOXIDE_VCAN to a vcan interface (CANOXIDE_VCAN=vcan0) to run this test");
                None
            }
        }
    }

    fn open_vcan(name: &str, listen_only: bool) -> SocketCanAdapter {
        let idx = interface_index(name).unwrap();
        let mut a = SocketCanAdapter::new();
        a.open(idx, Bitrate::K250, listen_only).unwrap_or_else(|e| panic!("open {name}: {e}"));
        a
    }

    /// Receive until a frame with this ID comes or the time is over (other
    /// traffic on the interface is skipped).
    fn wait_for(a: &mut SocketCanAdapter, id: u32, d: Duration) -> Option<CanFrame> {
        let end = Instant::now() + d;
        while Instant::now() < end {
            if let Some(f) = a.receive(end.saturating_duration_since(Instant::now())).unwrap() {
                if f.id == id {
                    return Some(f);
                }
            }
        }
        None
    }

    #[test]
    #[ignore]
    fn socketcan_vcan_open_and_list() {
        let Some(n) = vcan() else { return };
        let a = open_vcan(&n, false);
        assert_eq!(a.name(), format!("SocketCAN {n}"));
        let mut a = a;
        assert_eq!(a.status(), "OK");
        let list = a.list_channels().unwrap();
        assert!(list.iter().any(|c| c.name == n && c.available), "{list:?}");
        a.close();
        assert_eq!(a.status(), "closed");
    }

    #[test]
    #[ignore]
    fn socketcan_vcan_send_and_receive() {
        let Some(n) = vcan() else { return };
        let mut a = open_vcan(&n, false);
        let mut b = open_vcan(&n, false);
        let mut frames = vec![CanFrame::new(0x5A1, &[0xDE, 0xAD, 0xBE, 0xEF]), CanFrame::new(0x5A2, &[])];
        let mut ext = CanFrame::new(0x1ABC_DE01, &[1, 2, 3, 4, 5, 6, 7, 8]);
        ext.extended = true;
        frames.push(ext);
        let mut rtr = CanFrame::new(0x5A3, &[]);
        rtr.rtr = true;
        rtr.dlc = 2;
        frames.push(rtr);
        for f in frames {
            a.send(&f).unwrap();
            let got = wait_for(&mut b, f.id, Duration::from_secs(2)).unwrap_or_else(|| panic!("0x{:X} not received", f.id));
            assert_eq!((got.id, got.extended, got.rtr, got.dlc, got.payload()), (f.id, f.extended, f.rtr, f.dlc, f.payload()));
            assert_eq!(got.dir, Dir::Rx);
        }
        // And the other way.
        b.send(&CanFrame::new(0x5A4, &[7])).unwrap();
        assert!(wait_for(&mut a, 0x5A4, Duration::from_secs(2)).is_some());
    }

    #[test]
    #[ignore]
    fn socketcan_vcan_sender_does_not_receive_own_frame() {
        let Some(n) = vcan() else { return };
        let mut a = open_vcan(&n, false);
        let mut b = open_vcan(&n, false);
        a.send(&CanFrame::new(0x5B1, &[1])).unwrap();
        assert!(wait_for(&mut b, 0x5B1, Duration::from_secs(2)).is_some(), "the other socket gets it");
        assert!(wait_for(&mut a, 0x5B1, Duration::from_millis(300)).is_none(), "the sender got its own frame back");
    }

    #[test]
    #[ignore]
    fn socketcan_vcan_timeout_without_traffic() {
        let Some(n) = vcan() else { return };
        let mut a = open_vcan(&n, false);
        // Only frames of other programs could come; time a receive that
        // gets none (retry while the interface is busy: the other vcan tests
        // run in parallel and send on the same interface).
        let mut timed = None;
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            let t = Instant::now();
            if a.receive(Duration::from_millis(200)).unwrap().is_none() {
                timed = Some(t.elapsed());
                break;
            }
        }
        let el = timed.expect("vcan interface never quiet for 200 ms");
        assert!(el >= Duration::from_millis(190) && el < Duration::from_millis(400), "{el:?}");
        let t = Instant::now();
        let _ = a.receive(Duration::ZERO).unwrap();
        assert!(t.elapsed() < Duration::from_millis(50));
    }

    #[test]
    #[ignore]
    fn socketcan_vcan_listen_only_refuses_send() {
        let Some(n) = vcan() else { return };
        let mut a = open_vcan(&n, true);
        let mut b = open_vcan(&n, false);
        let e = a.send(&CanFrame::new(0x5C1, &[1])).unwrap_err();
        assert!(e.0.contains("listen-only"), "{e}");
        assert!(wait_for(&mut b, 0x5C1, Duration::from_millis(300)).is_none(), "a listen-only send reached the bus");
        // It still receives.
        b.send(&CanFrame::new(0x5C2, &[2])).unwrap();
        assert!(wait_for(&mut a, 0x5C2, Duration::from_secs(2)).is_some());
    }

    #[test]
    #[ignore]
    fn socketcan_vcan_missing_interface() {
        let Some(_) = vcan() else { return };
        let e = interface_index("vcan_missing9").unwrap_err();
        assert_eq!(e.0, "no CAN interface vcan_missing9 (ip -brief link lists the interfaces)");
        let mut a = SocketCanAdapter::new();
        let e = a.open(u32::MAX - 7, Bitrate::K250, false).unwrap_err();
        assert!(e.0.contains("no network interface with index"), "{e}");
        // lo exists but is not CAN; it is not opened.
        assert_eq!(interface_index("lo").unwrap_err().0, "lo is not a CAN interface");
    }

    /// An SDO upload of a CLI session over vcan against the built-in
    /// simulated node, which answers through a second socket.
    #[test]
    #[ignore]
    fn socketcan_vcan_sdo_upload_against_simulator() {
        use crate::can::sim::SimNode;
        use crate::canopen::sdo::{SdoRequest, StartOptions};
        use crate::session::Session;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        let Some(n) = vcan() else { return };
        // A node-ID that no other test uses.
        let node_id = 0x55;
        let want = SimNode::builtin(node_id).read(0x1018, 1).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let mut b = open_vcan(&n, false);
        let s2 = stop.clone();
        let sim = std::thread::spawn(move || {
            let mut node = SimNode::builtin(node_id);
            let mut out = Vec::new();
            while !s2.load(Ordering::SeqCst) {
                if let Some(f) = b.receive(Duration::from_millis(20)).unwrap() {
                    node.handle_frame(&f, &mut out);
                    for r in out.drain(..) {
                        b.send(&r).unwrap();
                    }
                }
            }
        });
        let idx = interface_index(&n).unwrap();
        let mut s = Session::open(Box::new(SocketCanAdapter::new()), idx, Bitrate::K250, false).unwrap();
        let r = s.sdo(node_id, SdoRequest::Upload { index: 0x1018, sub: 1 }, StartOptions::default());
        stop.store(true, Ordering::SeqCst);
        sim.join().unwrap();
        let out = r.unwrap_or_else(|e| panic!("session: {e:?}"));
        assert_eq!(out.result.unwrap(), want);
    }
}
