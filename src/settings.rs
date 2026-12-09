//! `settings.json` in the portable data folder.

use crate::canopen::types::DisplayMode;
use crate::library::{write_atomic, LibError, SETTINGS_FILE};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AdapterKind {
    #[default]
    Simulator,
    Peak,
    /// A log file played back (never transmits).
    Replay,
    /// ifm CANfox through the Sontheim MT-API.
    Canfox,
    /// Kvaser through CANlib.
    Kvaser,
    /// SLCAN (Lawicel ASCII) on a COM port.
    SlcanSerial,
    /// SLCAN (Lawicel ASCII) over TCP.
    SlcanTcp,
    /// A SocketCAN interface (`can0`, `vcan0`). Linux only; a settings file
    /// of Linux read on another system loads as the simulator
    /// (`adapter_or_simulator`).
    #[cfg(target_os = "linux")]
    SocketCan,
}

/// The `adapter` field of a settings file: a kind name that this build does
/// not know (a file of the other system, a later version) loads as the
/// simulator, and the other settings are kept.
fn adapter_or_simulator<'de, D: serde::Deserializer<'de>>(d: D) -> Result<AdapterKind, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(AdapterKind::deserialize(v).unwrap_or_default())
}

impl AdapterKind {
    /// In the order of the adapter picker.
    #[cfg(not(target_os = "linux"))]
    pub const ALL: [AdapterKind; 7] = [
        AdapterKind::Simulator,
        AdapterKind::Peak,
        AdapterKind::Canfox,
        AdapterKind::Kvaser,
        AdapterKind::SlcanSerial,
        AdapterKind::SlcanTcp,
        AdapterKind::Replay,
    ];

    /// Linux: PEAK, CANfox and Kvaser need their Windows driver DLLs and
    /// SLCAN (serial) a COM port, so the picker does not offer them.
    #[cfg(target_os = "linux")]
    pub const ALL: [AdapterKind; 4] = [AdapterKind::Simulator, AdapterKind::SocketCan, AdapterKind::SlcanTcp, AdapterKind::Replay];

    /// The kind is offered on this system (it is in `ALL`).
    pub fn is_available(self) -> bool {
        Self::ALL.contains(&self)
    }

    pub fn label(self) -> &'static str {
        match self {
            AdapterKind::Simulator => "Simulator",
            AdapterKind::Peak => "PEAK PCAN",
            AdapterKind::Replay => "Log file (replay)",
            AdapterKind::Canfox => "CANfox",
            AdapterKind::Kvaser => "Kvaser",
            AdapterKind::SlcanSerial => "SLCAN (serial)",
            AdapterKind::SlcanTcp => "SLCAN (TCP)",
            #[cfg(target_os = "linux")]
            AdapterKind::SocketCan => "SocketCAN",
        }
    }
}

/// Colour theme of the GUI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Theme {
    /// Follow the Windows setting.
    #[default]
    System,
    Dark,
    Light,
}

/// How the trace shows time stamps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TimestampFormat {
    /// Seconds since the connection was opened.
    #[default]
    Relative,
    /// Time since the previous row, in ms.
    Delta,
    /// Local wall-clock time of day.
    WallClock,
}

/// The trace view shown first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DataView {
    /// One row per frame, oldest first.
    #[default]
    Chronological,
    /// One row per COB-ID.
    Fixed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedFrame {
    pub name: String,
    pub id: u32,
    pub extended: bool,
    pub rtr: bool,
    pub dlc: u8,
    pub data: String,
    pub period_ms: u32,
}

impl Default for SavedFrame {
    fn default() -> Self {
        SavedFrame { name: String::new(), id: 0x123, extended: false, rtr: false, dlc: 8, data: String::new(), period_ms: 100 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub sdo_timeout_ms: u64,
    pub scan_timeout_ms: u64,
    pub trace_capacity: usize,
    #[serde(deserialize_with = "adapter_or_simulator")]
    pub adapter: AdapterKind,
    pub channel: u32,
    pub bitrate_kbit: u32,
    pub listen_only: bool,
    pub value_display: DisplayMode,
    pub trace_display: DisplayMode,
    pub window_width: f32,
    pub window_height: f32,
    /// The window was maximised at the last close; width, height and position
    /// are then those of the window before it was maximised.
    pub window_maximized: bool,
    pub window_pos: Option<[f32; 2]>,
    pub active_device: Option<String>,
    pub saved_frames: Vec<SavedFrame>,
    // ---- v0.2 ----
    pub theme: Theme,
    /// GUI zoom factor, 0.5..3.0.
    pub ui_scale: f32,
    /// SDO block transfer: block size the client offers, 1..127.
    pub sdo_block_size: u8,
    /// Node-ID range of the scan.
    pub scan_first: u8,
    pub scan_last: u8,
    /// Points per signal ring buffer.
    pub signal_capacity: usize,
    pub timestamp_format: TimestampFormat,
    pub default_data_view: DataView,
    /// Consecutive missing PDOs that end the PDO read of one direction.
    pub pdo_scan_stop: u16,
    /// Ask before an SDO write (object dictionary, manual SDO, from file).
    pub confirm_before_write: bool,
    /// LSS answer timeout.
    pub lss_timeout_ms: u64,
    // ---- v0.2 UI ----
    /// Body text size offset in points, -2..4 (body 14 + offset).
    pub font_offset: i8,
    pub row_density: RowDensity,
    /// Alternate row background in tables.
    pub zebra: bool,
    /// Chips and pills outlined instead of filled.
    pub reduce_colour: bool,
    /// Connect with the saved adapter when the app starts (opens the
    /// channel only; nothing is sent).
    pub connect_on_start: bool,
    /// Transfer mode of the object dictionary view.
    pub sdo_transfer_mode: crate::canopen::sdo::TransferMode,
    /// Default switch delay of "Activate bit rate".
    pub lss_switch_delay_ms: u16,
    /// Trace time stamps in microseconds (false: milliseconds).
    pub timestamp_us: bool,
    pub trace_colour: TraceColour,
    /// New trace tabs start with auto-scroll on.
    pub trace_autoscroll: bool,
    /// Graph time window in seconds.
    pub graph_window_s: f32,
    pub graph_line_width: f32,
    pub graph_cursor_readout: bool,
    /// The Graph draws the events of the event log as markers.
    pub graph_events: bool,
    /// Ask before NMT to all nodes and "set heartbeat of all nodes".
    pub confirm_nmt_all: bool,
    /// Ask before a PDO apply / enable / disable.
    pub confirm_pdo_apply: bool,
    /// Ask before an LSS node-ID or bit rate change or Activate bit rate.
    pub confirm_lss: bool,
    /// Ask before a DCF restore (not before a dry run).
    pub confirm_dcf_restore: bool,
    // ---- v0.3 ----
    /// Messages view: seconds over which the change tint of a data byte
    /// fades, 0.2..10.
    pub msg_fade_s: f32,
    /// Messages view: no tint on a byte that changes in nearly every frame
    /// (for example a counter).
    pub msg_mute_noisy: bool,
    /// Messages view: data bytes in decimal (off: hex).
    pub msg_decimal: bool,
    /// The log file of the replay adapter.
    pub replay_file: String,
    /// Seconds shown by the sparkline of a signal value, 1..120.
    pub sparkline_s: f32,
    /// The net number of the CANfox adapter (`channel` is the PCAN channel).
    pub canfox_net: u32,
    /// The COM port of the SLCAN (serial) adapter, for example `COM5`.
    pub slcan_port: String,
    /// `host:port` of the SLCAN (TCP) adapter.
    pub slcan_tcp: String,
    /// The channel number of the Kvaser adapter.
    pub kvaser_channel: u32,
    /// The interface name of the SocketCAN adapter (Linux), for example
    /// `can0`; the name, not the index (the index can change at a reboot).
    #[cfg(target_os = "linux")]
    pub socketcan_if: String,
    /// Connect sets the bit rate and the listen-only mode of a SocketCAN
    /// interface and brings it up (the password dialog, `pkexec`). Off:
    /// never; a difference is an error with the manual command (Linux).
    #[cfg(target_os = "linux")]
    pub socketcan_setup: bool,
    // ---- 0.5 + ----
    /// Messages view: where the bit view of the selected row is shown.
    pub msg_detail_pos: DetailPos,
    /// The simulator also sends extended-ID demo frames (a J1939 node).
    pub sim_extended_demo: bool,
    /// How extended (29-bit) IDs are decoded.
    pub ext_protocol: ExtProtocol,
    // ---- update notice ----
    /// Ask GitHub for the newest release at start, at most once a day
    /// (Help > Check for updates... works whatever this is).
    pub update_check: bool,
    /// The last successful update check, UTC seconds since 1970-01-01.
    pub update_last_check: Option<u64>,
    /// The version (`x.y.z`) of "Skip this version"; empty: none.
    pub update_skip_version: String,
    // ---- automatic transmit (all off by default) ----
    /// Produce the master heartbeat (0x700 + `master_hb_node`) while
    /// connected (not in listen-only mode, not in a log replay).
    pub master_hb_enabled: bool,
    /// Node-ID of the master heartbeat, 1..127.
    pub master_hb_node: u8,
    /// Period of the master heartbeat, 10..60000 ms.
    pub master_hb_period_ms: u32,
    /// State byte of the master heartbeat: 0x05 Operational, 0x7F
    /// Pre-operational, 0x04 Stopped.
    pub master_hb_state: u8,
    /// Nodes that get NMT Start after their boot-up or pre-operational
    /// heartbeat ("Auto start").
    pub auto_start_nodes: Vec<u8>,
    // ---- one window per data folder ----
    /// A second start of the GUI with this data folder opens a second
    /// window (off: it brings the first window to the front and exits).
    pub allow_multi_instance: bool,
}

/// How extended (29-bit) IDs are decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ExtProtocol {
    /// SAE J1939 (PGN, source address, transport protocol).
    #[default]
    J1939,
    /// Raw frames, no decode.
    Raw,
}

impl ExtProtocol {
    pub const ALL: [ExtProtocol; 2] = [ExtProtocol::J1939, ExtProtocol::Raw];

    pub fn label(self) -> &'static str {
        match self {
            ExtProtocol::J1939 => "J1939",
            ExtProtocol::Raw => "Raw frames",
        }
    }
}

/// Where the bit view (the detail of the selected row) of the Messages view
/// is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DetailPos {
    /// Under the table.
    #[default]
    Bottom,
    Left,
    Right,
    Top,
}

impl DetailPos {
    pub const ALL: [DetailPos; 4] = [DetailPos::Bottom, DetailPos::Left, DetailPos::Right, DetailPos::Top];

    pub fn label(self) -> &'static str {
        match self {
            DetailPos::Bottom => "Bottom",
            DetailPos::Left => "Left",
            DetailPos::Right => "Right",
            DetailPos::Top => "Top",
        }
    }
}

/// Table row height.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RowDensity {
    /// 22 px rows.
    #[default]
    Compact,
    /// 28 px rows.
    Comfortable,
}

impl RowDensity {
    pub fn row_height(self) -> f32 {
        match self {
            RowDensity::Compact => 22.0,
            RowDensity::Comfortable => 28.0,
        }
    }
}

/// How the trace colours message types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TraceColour {
    Off,
    #[default]
    Chips,
    ChipsAndTint,
}

impl TraceColour {
    pub const ALL: [TraceColour; 3] = [TraceColour::Off, TraceColour::Chips, TraceColour::ChipsAndTint];
    pub fn label(self) -> &'static str {
        match self {
            TraceColour::Off => "Off",
            TraceColour::Chips => "Chips",
            TraceColour::ChipsAndTint => "Chips + row tint",
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            sdo_timeout_ms: 1000,
            scan_timeout_ms: 100,
            trace_capacity: 500_000,
            adapter: AdapterKind::Simulator,
            channel: 0x51,
            bitrate_kbit: 250,
            listen_only: false,
            value_display: DisplayMode::Hex,
            trace_display: DisplayMode::Hex,
            window_width: 1280.0,
            window_height: 800.0,
            window_maximized: false,
            window_pos: None,
            active_device: None,
            saved_frames: Vec::new(),
            theme: Theme::System,
            ui_scale: 1.0,
            sdo_block_size: 127,
            scan_first: 1,
            scan_last: 127,
            signal_capacity: crate::signals::DEFAULT_SIGNAL_CAPACITY,
            timestamp_format: TimestampFormat::Relative,
            default_data_view: DataView::Chronological,
            pdo_scan_stop: crate::canopen::pdo::DEFAULT_PDO_SCAN_STOP,
            confirm_before_write: true,
            lss_timeout_ms: crate::canopen::lss::DEFAULT_LSS_TIMEOUT_MS,
            font_offset: 0,
            row_density: RowDensity::Compact,
            zebra: true,
            reduce_colour: false,
            connect_on_start: false,
            sdo_transfer_mode: crate::canopen::sdo::TransferMode::Auto,
            lss_switch_delay_ms: 100,
            timestamp_us: true,
            trace_colour: TraceColour::Chips,
            trace_autoscroll: true,
            graph_window_s: 10.0,
            graph_line_width: 1.5,
            graph_cursor_readout: true,
            graph_events: false,
            confirm_nmt_all: true,
            confirm_pdo_apply: true,
            confirm_lss: true,
            confirm_dcf_restore: true,
            msg_fade_s: 2.0,
            msg_mute_noisy: false,
            msg_decimal: false,
            replay_file: String::new(),
            sparkline_s: 10.0,
            canfox_net: crate::can::sontheim::CANFOX_NET,
            slcan_port: String::new(),
            slcan_tcp: String::new(),
            kvaser_channel: 0,
            #[cfg(target_os = "linux")]
            socketcan_if: "can0".to_string(),
            #[cfg(target_os = "linux")]
            socketcan_setup: true,
            msg_detail_pos: DetailPos::Bottom,
            sim_extended_demo: false,
            ext_protocol: ExtProtocol::J1939,
            update_check: true,
            update_last_check: None,
            update_skip_version: String::new(),
            master_hb_enabled: false,
            master_hb_node: 1,
            master_hb_period_ms: 500,
            master_hb_state: 0x05,
            auto_start_nodes: Vec::new(),
            allow_multi_instance: false,
        }
    }
}

impl Settings {
    /// Load; a missing file gives the defaults, a broken one an error text
    /// together with the defaults.
    pub fn load(dir: &Path) -> (Settings, Option<String>) {
        let p = dir.join(SETTINGS_FILE);
        match std::fs::read_to_string(&p) {
            Err(_) => (Settings::default(), None),
            Ok(t) => match serde_json::from_str::<Settings>(&t) {
                Ok(mut s) => {
                    s.sanitize();
                    (s, None)
                }
                Err(e) => (Settings::default(), Some(format!("{} not read ({e}); defaults used", p.display()))),
            },
        }
    }

    pub fn save(&self, dir: &Path) -> Result<(), LibError> {
        let t = serde_json::to_string_pretty(self).map_err(|e| LibError(e.to_string()))?;
        write_atomic(&dir.join(SETTINGS_FILE), t.as_bytes())
    }

    pub fn sanitize(&mut self) {
        self.sdo_timeout_ms = self.sdo_timeout_ms.clamp(10, 60_000);
        self.scan_timeout_ms = self.scan_timeout_ms.clamp(10, 5_000);
        self.trace_capacity = self.trace_capacity.clamp(1_000, 5_000_000);
        if !(400.0..=10_000.0).contains(&self.window_width) {
            self.window_width = 1280.0;
        }
        if !(300.0..=10_000.0).contains(&self.window_height) {
            self.window_height = 800.0;
        }
        if !(0.5..=3.0).contains(&self.ui_scale) {
            self.ui_scale = 1.0;
        }
        self.sdo_block_size = self.sdo_block_size.clamp(1, 127);
        self.scan_first = self.scan_first.clamp(1, 127);
        self.scan_last = self.scan_last.clamp(self.scan_first, 127);
        self.signal_capacity = self.signal_capacity.clamp(100, 1_000_000);
        self.pdo_scan_stop = self.pdo_scan_stop.clamp(1, crate::canopen::pdo::MAX_PDOS);
        self.lss_timeout_ms = self.lss_timeout_ms.clamp(10, 5_000);
        self.font_offset = self.font_offset.clamp(-2, 4);
        if !(1.0..=3600.0).contains(&self.graph_window_s) {
            self.graph_window_s = 10.0;
        }
        if !(0.5..=5.0).contains(&self.graph_line_width) {
            self.graph_line_width = 1.5;
        }
        if !(0.2..=10.0).contains(&self.msg_fade_s) {
            self.msg_fade_s = 2.0;
        }
        if !(1.0..=120.0).contains(&self.sparkline_s) {
            self.sparkline_s = 10.0;
        }
        // A file of the other system can name a kind this one does not offer.
        if !self.adapter.is_available() {
            self.adapter = AdapterKind::Simulator;
        }
        self.master_hb_node = self.master_hb_node.clamp(1, 127);
        self.master_hb_period_ms = self.master_hb_period_ms.clamp(10, 60_000);
        if !crate::autotx::MASTER_HB_STATES.iter().any(|s| s.0 == self.master_hb_state) {
            self.master_hb_state = 0x05;
        }
        self.auto_start_nodes.retain(|n| (1..=127).contains(n));
        self.auto_start_nodes.sort_unstable();
        self.auto_start_nodes.dedup();
    }

    /// The master heartbeat to produce (`None`: off).
    pub fn master_heartbeat(&self) -> Option<crate::autotx::MasterHeartbeat> {
        self.master_hb_enabled.then(|| crate::autotx::MasterHeartbeat::new(self.master_hb_node, self.master_hb_period_ms, self.master_hb_state))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("canoxide_settings_{name}_{}_{nanos}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn bit_view_position_saved_and_old_file() {
        let dir = temp("pos");
        for pos in DetailPos::ALL {
            let s = Settings { msg_detail_pos: pos, ..Settings::default() };
            s.save(&dir).unwrap();
            let (back, err) = Settings::load(&dir);
            assert!(err.is_none(), "{err:?}");
            assert_eq!(back.msg_detail_pos, pos);
        }
        // A file of an older version (no field): Bottom.
        std::fs::write(dir.join(SETTINGS_FILE), r#"{"msg_decimal": true}"#).unwrap();
        let (old, err) = Settings::load(&dir);
        assert!(err.is_none(), "{err:?}");
        assert!(old.msg_decimal);
        assert_eq!(old.msg_detail_pos, DetailPos::Bottom);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extended_demo_saved_and_old_file() {
        let dir = temp("extdemo");
        assert!(!Settings::default().sim_extended_demo);
        Settings { sim_extended_demo: true, ..Settings::default() }.save(&dir).unwrap();
        let (back, err) = Settings::load(&dir);
        assert!(err.is_none(), "{err:?}");
        assert!(back.sim_extended_demo);
        // A 0.5.2 file has no field: off.
        std::fs::write(dir.join(SETTINGS_FILE), r#"{"msg_detail_pos": "Right"}"#).unwrap();
        let (old, err) = Settings::load(&dir);
        assert!(err.is_none(), "{err:?}");
        assert!(!old.sim_extended_demo);
        assert_eq!(old.msg_detail_pos, DetailPos::Right);
        // A saved frame of an old file without "extended" is standard.
        let f: SavedFrame = serde_json::from_str(r#"{"name": "a", "id": 291, "dlc": 1, "data": "01", "period_ms": 100}"#).unwrap();
        assert!(!f.extended);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ext_protocol_saved_and_old_file() {
        let dir = temp("extproto");
        assert_eq!(Settings::default().ext_protocol, ExtProtocol::J1939);
        Settings { ext_protocol: ExtProtocol::Raw, ..Settings::default() }.save(&dir).unwrap();
        let (back, err) = Settings::load(&dir);
        assert!(err.is_none(), "{err:?}");
        assert_eq!(back.ext_protocol, ExtProtocol::Raw);
        // A file without the field: J1939.
        std::fs::write(dir.join(SETTINGS_FILE), r#"{"sim_extended_demo": true}"#).unwrap();
        let (old, err) = Settings::load(&dir);
        assert!(err.is_none(), "{err:?}");
        assert!(old.sim_extended_demo);
        assert_eq!(old.ext_protocol, ExtProtocol::J1939);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A settings file of the other system names a kind this one does not
    /// offer: it loads, the kind falls back to the simulator and the other
    /// settings stay.
    #[test]
    fn adapter_kind_not_on_this_system_falls_back() {
        let dir = temp("kind");
        for kind in [AdapterKind::Peak, AdapterKind::Canfox, AdapterKind::Kvaser, AdapterKind::SlcanSerial, AdapterKind::SlcanTcp, AdapterKind::Replay] {
            let s = Settings { adapter: kind, msg_decimal: true, sdo_timeout_ms: 750, slcan_tcp: "192.0.2.1:2001".into(), ..Settings::default() };
            s.save(&dir).unwrap();
            let (back, err) = Settings::load(&dir);
            assert!(err.is_none(), "{err:?}");
            let want = if kind.is_available() { kind } else { AdapterKind::Simulator };
            assert_eq!(back.adapter, want, "{kind:?}");
            assert!(back.msg_decimal && back.sdo_timeout_ms == 750 && back.slcan_tcp == "192.0.2.1:2001", "{kind:?}: other settings kept");
        }
        // Every kind in the picker is kept.
        assert!(AdapterKind::ALL.iter().all(|k| k.is_available()));
        assert!(AdapterKind::Simulator.is_available() && AdapterKind::SlcanTcp.is_available() && AdapterKind::Replay.is_available());
        #[cfg(target_os = "linux")]
        for kind in [AdapterKind::Peak, AdapterKind::Canfox, AdapterKind::Kvaser, AdapterKind::SlcanSerial] {
            assert!(!kind.is_available(), "{kind:?} is not offered on Linux");
        }
        #[cfg(not(target_os = "linux"))]
        assert_eq!(AdapterKind::ALL.len(), 7);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A kind name that this build does not know (the SocketCAN kind of a
    /// Linux file on another system, a made-up kind, not a string) loads as
    /// the simulator; the other settings are kept and no error is reported.
    #[test]
    fn unknown_adapter_kind_loads_as_simulator() {
        let dir = temp("unknown_kind");
        let file = |kind: &str| format!(r#"{{"adapter": {kind}, "msg_decimal": true, "sdo_timeout_ms": 750, "socketcan_if": "vcan3", "slcan_tcp": "192.0.2.1:2001"}}"#);
        #[cfg(target_os = "linux")]
        let socketcan = AdapterKind::SocketCan;
        #[cfg(not(target_os = "linux"))]
        let socketcan = AdapterKind::Simulator;
        for (kind, want) in [("\"SocketCan\"", socketcan), ("\"FluxCapacitor\"", AdapterKind::Simulator), ("42", AdapterKind::Simulator), ("null", AdapterKind::Simulator), ("\"SlcanTcp\"", AdapterKind::SlcanTcp)] {
            std::fs::write(dir.join(SETTINGS_FILE), file(kind)).unwrap();
            let (s, err) = Settings::load(&dir);
            assert!(err.is_none(), "{kind}: {err:?}");
            assert_eq!(s.adapter, want, "{kind}");
            assert!(s.msg_decimal && s.sdo_timeout_ms == 750 && s.slcan_tcp == "192.0.2.1:2001", "{kind}: other settings kept");
            #[cfg(target_os = "linux")]
            assert_eq!(s.socketcan_if, "vcan3", "{kind}");
        }
        // No adapter field: the simulator (Linux: no socketcan_if field: can0).
        std::fs::write(dir.join(SETTINGS_FILE), r#"{"msg_decimal": true}"#).unwrap();
        let (s, err) = Settings::load(&dir);
        assert!(err.is_none() && s.adapter == AdapterKind::Simulator && s.msg_decimal);
        #[cfg(target_os = "linux")]
        assert_eq!(s.socketcan_if, "can0");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Linux: the SocketCAN kind is offered and saved with its interface name.
    #[cfg(target_os = "linux")]
    #[test]
    fn socketcan_kind_saved() {
        let dir = temp("socketcan");
        assert!(AdapterKind::SocketCan.is_available());
        assert_eq!(AdapterKind::SocketCan.label(), "SocketCAN");
        Settings { adapter: AdapterKind::SocketCan, socketcan_if: "vcan0".into(), ..Settings::default() }.save(&dir).unwrap();
        let t = std::fs::read_to_string(dir.join(SETTINGS_FILE)).unwrap();
        assert!(t.contains("\"adapter\": \"SocketCan\"") && t.contains("\"socketcan_if\": \"vcan0\""), "{t}");
        let (s, err) = Settings::load(&dir);
        assert!(err.is_none());
        assert_eq!((s.adapter, s.socketcan_if.as_str()), (AdapterKind::SocketCan, "vcan0"));
        // The interface setup through the password dialog: on by default,
        // saved when off, on for a file without the field.
        assert!(Settings::default().socketcan_setup && s.socketcan_setup);
        Settings { socketcan_setup: false, ..Settings::default() }.save(&dir).unwrap();
        assert!(std::fs::read_to_string(dir.join(SETTINGS_FILE)).unwrap().contains("\"socketcan_setup\": false"));
        assert!(!Settings::load(&dir).0.socketcan_setup);
        std::fs::write(dir.join(SETTINGS_FILE), r#"{"adapter": "SocketCan"}"#).unwrap();
        assert!(Settings::load(&dir).0.socketcan_setup);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_fields_saved_and_old_file() {
        let dir = temp("update");
        let d = Settings::default();
        assert!(d.update_check && d.update_last_check.is_none() && d.update_skip_version.is_empty());
        Settings { update_check: false, update_last_check: Some(1_800_000_000), update_skip_version: "0.6.0".into(), ..Settings::default() }.save(&dir).unwrap();
        let (back, err) = Settings::load(&dir);
        assert!(err.is_none(), "{err:?}");
        assert!(!back.update_check);
        assert_eq!(back.update_last_check, Some(1_800_000_000));
        assert_eq!(back.update_skip_version, "0.6.0");
        // A file of 0.5.2 has none of the fields: the check is on.
        std::fs::write(dir.join(SETTINGS_FILE), r#"{"msg_decimal": true}"#).unwrap();
        let (old, err) = Settings::load(&dir);
        assert!(err.is_none(), "{err:?}");
        assert!(old.msg_decimal && old.update_check && old.update_last_check.is_none() && old.update_skip_version.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn auto_transmit_fields_saved_and_old_file() {
        let dir = temp("autotx");
        let d = Settings::default();
        assert!(!d.master_hb_enabled && d.auto_start_nodes.is_empty(), "off by default");
        assert_eq!((d.master_hb_node, d.master_hb_period_ms, d.master_hb_state), (1, 500, 0x05));
        assert_eq!(d.master_heartbeat(), None);
        let s = Settings { master_hb_enabled: true, master_hb_node: 3, master_hb_period_ms: 250, master_hb_state: 0x7F, auto_start_nodes: vec![20, 16], ..Settings::default() };
        s.save(&dir).unwrap();
        let (back, err) = Settings::load(&dir);
        assert!(err.is_none(), "{err:?}");
        assert!(back.master_hb_enabled);
        assert_eq!((back.master_hb_node, back.master_hb_period_ms, back.master_hb_state), (3, 250, 0x7F));
        assert_eq!(back.auto_start_nodes, vec![16, 20]);
        assert_eq!(back.master_heartbeat().map(|h| h.cob_id()), Some(0x703));
        // A file of 0.7.0 has none of the fields: all off.
        std::fs::write(dir.join(SETTINGS_FILE), r#"{"msg_decimal": true}"#).unwrap();
        let (old, err) = Settings::load(&dir);
        assert!(err.is_none(), "{err:?}");
        assert!(old.msg_decimal && !old.master_hb_enabled && old.auto_start_nodes.is_empty());
        assert_eq!((old.master_hb_node, old.master_hb_period_ms, old.master_hb_state), (1, 500, 0x05));
        // Values out of range are corrected.
        std::fs::write(dir.join(SETTINGS_FILE), r#"{"master_hb_node": 0, "master_hb_period_ms": 1, "master_hb_state": 9, "auto_start_nodes": [0, 128, 5, 5]}"#).unwrap();
        let (bad, err) = Settings::load(&dir);
        assert!(err.is_none(), "{err:?}");
        assert_eq!((bad.master_hb_node, bad.master_hb_period_ms, bad.master_hb_state), (1, 10, 0x05));
        assert_eq!(bad.auto_start_nodes, vec![5]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
