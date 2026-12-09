//! Automatic transmit of the bus worker: the master heartbeat and the
//! automatic NMT Start. Both are off by default; the bus worker runs them
//! only while it is connected and may send (not in listen-only mode, not in
//! a log replay), and stops them at disconnect.
//!
//! - Master heartbeat: COB-ID `0x700 + node`, DLC 1, the state byte, every
//!   period. The first frame goes at once (at Connect, or when it is turned
//!   on or changed). No boot-up frame is sent. A heartbeat or boot-up frame
//!   with the same COB-ID that is received from the bus (another device uses
//!   this node-ID) stops it.
//! - Automatic NMT Start: a boot-up (`00`) or pre-operational (`7F`)
//!   heartbeat of a node in the list gets NMT Start for that node (never a
//!   broadcast). At most one Start per node in `AUTO_START_GAP_MS`; after
//!   `AUTO_START_MAX` Starts within `AUTO_START_WINDOW_MS` without an
//!   operational heartbeat (`05`) of the node in between, the next trigger
//!   stops the automatic Start of that node until the next Connect.
//!
//! The logic here has no clock and no adapter: the worker gives it the time
//! and the received frames, and sends what it returns.

use crate::can::{CanFrame, Dir};
use crate::canopen::nmt::{nmt_frame, NmtCommand, NodeState};
use crate::canopen::COB_HEARTBEAT;
use std::collections::{BTreeMap, VecDeque};

/// The shortest time between two automatic Starts of one node.
pub const AUTO_START_GAP_MS: u64 = 2_000;
/// Automatic Starts of one node within `AUTO_START_WINDOW_MS` (without an
/// operational heartbeat in between) after which it stops.
pub const AUTO_START_MAX: usize = 5;
pub const AUTO_START_WINDOW_MS: u64 = 60_000;

/// The states that the master heartbeat can report (state byte, label).
pub const MASTER_HB_STATES: [(u8, &str); 3] = [(0x05, "Operational"), (0x7F, "Pre-operational"), (0x04, "Stopped")];

/// The label of a master heartbeat state byte.
pub fn state_label(b: u8) -> String {
    match MASTER_HB_STATES.iter().find(|s| s.0 == b) {
        Some(s) => s.1.to_string(),
        None => format!("State 0x{b:02X}"),
    }
}

/// The master heartbeat configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MasterHeartbeat {
    /// Node-ID of the master, 1..127.
    pub node: u8,
    /// 10..60000 ms.
    pub period_ms: u32,
    /// The state byte (0x05, 0x7F or 0x04).
    pub state: u8,
}

impl MasterHeartbeat {
    pub fn new(node: u8, period_ms: u32, state: u8) -> MasterHeartbeat {
        MasterHeartbeat { node: node.clamp(1, 127), period_ms: period_ms.clamp(10, 60_000), state }
    }

    pub fn cob_id(&self) -> u32 {
        COB_HEARTBEAT + self.node as u32
    }

    pub fn frame(&self) -> CanFrame {
        CanFrame::new(self.cob_id(), &[self.state])
    }
}

/// What the worker does with the result of `AutoTx::on_rx`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AutoTxOut {
    /// Send this frame.
    Send(CanFrame),
    /// A note for the user (the status line).
    Info(String),
    /// An error text for the user.
    Error(String),
    /// The master heartbeat stopped: a device uses this node-ID.
    HeartbeatConflict(u8),
}

/// The state of the automatic transmit that the UI shows (status bar).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutoTxState {
    /// The running master heartbeat.
    pub heartbeat: Option<MasterHeartbeat>,
    /// The nodes that get an automatic Start (not stopped).
    pub auto_start: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
struct NodeStarts {
    /// The times of the automatic Starts since the last operational
    /// heartbeat (at most the last `AUTO_START_WINDOW_MS`).
    sent: VecDeque<u64>,
    /// Stopped until the next Connect.
    stopped: bool,
}

#[derive(Clone, Debug, Default)]
pub struct AutoTx {
    hb: Option<MasterHeartbeat>,
    /// The time of the next heartbeat frame; `None` while not active.
    hb_next: Option<u64>,
    /// The worker is connected and may send.
    active: bool,
    nodes: Vec<u8>,
    starts: BTreeMap<u8, NodeStarts>,
}

impl AutoTx {
    /// Connected and allowed to send: the heartbeat sends at once, the
    /// automatic Start of every node is allowed again.
    pub fn on_connect(&mut self, now_ms: u64) {
        self.active = true;
        self.starts.clear();
        self.hb_next = self.hb.map(|_| now_ms);
    }

    /// Disconnected (or a log replay, listen-only): nothing is sent.
    pub fn on_disconnect(&mut self) {
        self.active = false;
        self.hb_next = None;
        self.starts.clear();
    }

    /// Set (or clear) the master heartbeat. A new or changed configuration
    /// sends its first frame at once while active.
    pub fn set_heartbeat(&mut self, hb: Option<MasterHeartbeat>, now_ms: u64) {
        let hb = hb.map(|h| MasterHeartbeat::new(h.node, h.period_ms, h.state));
        if hb == self.hb {
            return;
        }
        self.hb = hb;
        self.hb_next = if self.active { hb.map(|_| now_ms) } else { None };
    }

    pub fn heartbeat(&self) -> Option<MasterHeartbeat> {
        self.hb
    }

    /// The nodes of the automatic Start (1..127; others are dropped).
    pub fn set_auto_start(&mut self, nodes: &[u8]) {
        let mut v: Vec<u8> = nodes.iter().copied().filter(|n| (1..=127).contains(n)).collect();
        v.sort_unstable();
        v.dedup();
        self.starts.retain(|n, _| v.contains(n));
        self.nodes = v;
    }

    /// The heartbeat frame that is due at `now_ms`.
    pub fn due(&mut self, now_ms: u64) -> Option<CanFrame> {
        let hb = self.hb?;
        let next = self.hb_next?;
        if !self.active || now_ms < next {
            return None;
        }
        let period = hb.period_ms as u64;
        // A late round does not send a burst: the next one is a period on.
        self.hb_next = Some(if now_ms > next + period { now_ms + period } else { next + period });
        Some(hb.frame())
    }

    /// A frame received from the bus. Sent frames (`Dir::Tx`) never count.
    pub fn on_rx(&mut self, f: &CanFrame, now_ms: u64) -> Vec<AutoTxOut> {
        let mut out = Vec::new();
        if !self.active || f.dir != Dir::Rx || f.extended || f.rtr || f.dlc < 1 {
            return out;
        }
        if f.id <= COB_HEARTBEAT || f.id > COB_HEARTBEAT + 127 {
            return out;
        }
        let node = (f.id - COB_HEARTBEAT) as u8;
        if let Some(hb) = self.hb {
            if hb.node == node {
                self.hb = None;
                self.hb_next = None;
                out.push(AutoTxOut::HeartbeatConflict(node));
                out.push(AutoTxOut::Error(format!("Master heartbeat stopped: node-ID {node} is used by a device")));
            }
        }
        if !self.nodes.contains(&node) {
            return out;
        }
        let st = self.starts.entry(node).or_default();
        let state = NodeState::from_byte(f.data[0]);
        let what = match state {
            NodeState::Operational => {
                st.sent.clear();
                return out;
            }
            NodeState::BootUp => "boot-up",
            NodeState::PreOperational => "pre-operational",
            _ => return out,
        };
        if st.stopped {
            return out;
        }
        if st.sent.back().is_some_and(|t| now_ms < t + AUTO_START_GAP_MS) {
            return out;
        }
        while st.sent.front().is_some_and(|t| now_ms >= t + AUTO_START_WINDOW_MS) {
            st.sent.pop_front();
        }
        if st.sent.len() >= AUTO_START_MAX {
            st.stopped = true;
            out.push(AutoTxOut::Error(format!("Auto start of node {node} stopped: the node does not stay operational")));
            return out;
        }
        st.sent.push_back(now_ms);
        out.push(AutoTxOut::Send(nmt_frame(NmtCommand::Start, node)));
        out.push(AutoTxOut::Info(format!("Auto start: NMT Start sent to node {node} ({what})")));
        out
    }

    /// What the UI shows: the running heartbeat and the nodes whose
    /// automatic Start is not stopped (nothing while not active).
    pub fn state(&self) -> AutoTxState {
        if !self.active {
            return AutoTxState::default();
        }
        AutoTxState {
            heartbeat: self.hb.filter(|_| self.hb_next.is_some()),
            auto_start: self.nodes.iter().copied().filter(|n| !self.starts.get(n).is_some_and(|s| s.stopped)).collect(),
        }
    }
}

/// Parse a node list text ("16, 20" or "16 20"): node-IDs 1..127, sorted,
/// each once.
pub fn parse_nodes(s: &str) -> Result<Vec<u8>, String> {
    let mut v = Vec::new();
    for t in s.split(|c: char| c == ',' || c == ';' || c.is_whitespace()).filter(|t| !t.is_empty()) {
        match t.parse::<u8>() {
            Ok(n) if (1..=127).contains(&n) => v.push(n),
            _ => return Err(format!("'{t}' is not a node-ID 1..127")),
        }
    }
    v.sort_unstable();
    v.dedup();
    Ok(v)
}

/// The text form of a node list ("16, 20").
pub fn nodes_text(v: &[u8]) -> String {
    v.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rx(id: u32, data: &[u8]) -> CanFrame {
        let mut f = CanFrame::new(id, data);
        f.dir = Dir::Rx;
        f
    }

    fn hb(node: u8, period_ms: u32) -> Option<MasterHeartbeat> {
        Some(MasterHeartbeat::new(node, period_ms, 0x05))
    }

    fn sends(v: &[AutoTxOut]) -> Vec<CanFrame> {
        v.iter().filter_map(|o| if let AutoTxOut::Send(f) = o { Some(*f) } else { None }).collect()
    }

    #[test]
    fn heartbeat_frame_period_and_first_at_once() {
        let mut a = AutoTx::default();
        a.set_heartbeat(hb(1, 500), 0);
        assert_eq!(a.due(0), None, "nothing before Connect");
        a.on_connect(100);
        let f = a.due(100).expect("first frame at Connect");
        assert_eq!((f.id, f.dlc, f.data[0], f.extended, f.rtr), (0x701, 1, 0x05, false, false));
        assert_eq!(a.due(599), None);
        assert!(a.due(600).is_some());
        assert_eq!(a.due(1000), None);
        assert!(a.due(1100).is_some());
        // A late round does not send a burst.
        assert!(a.due(5000).is_some());
        assert_eq!(a.due(5001), None);
        assert!(a.due(5500).is_some());
        // A change applies at once.
        a.set_heartbeat(Some(MasterHeartbeat::new(3, 1000, 0x7F)), 5600);
        let f = a.due(5600).unwrap();
        assert_eq!((f.id, f.data[0]), (0x703, 0x7F));
        assert_eq!(a.due(6599), None);
        assert!(a.due(6600).is_some());
        // The same configuration again keeps the schedule.
        a.set_heartbeat(Some(MasterHeartbeat::new(3, 1000, 0x7F)), 6700);
        assert_eq!(a.due(6700), None);
        // Off: nothing.
        a.set_heartbeat(None, 7000);
        assert_eq!(a.due(9000), None);
        assert_eq!(a.state(), AutoTxState::default());
    }

    #[test]
    fn heartbeat_stops_at_disconnect_and_starts_again_at_connect() {
        let mut a = AutoTx::default();
        a.set_heartbeat(hb(1, 100), 0);
        a.on_connect(0);
        assert!(a.due(0).is_some());
        a.on_disconnect();
        assert_eq!(a.due(1000), None);
        assert_eq!(a.state(), AutoTxState::default());
        a.on_connect(2000);
        assert!(a.due(2000).is_some());
        assert_eq!(a.state().heartbeat, hb(1, 100));
    }

    #[test]
    fn heartbeat_values_are_clamped() {
        let h = MasterHeartbeat::new(0, 1, 0x05);
        assert_eq!((h.node, h.period_ms), (1, 10));
        let h = MasterHeartbeat::new(200, 100_000, 0x04);
        assert_eq!((h.node, h.period_ms, h.cob_id()), (127, 60_000, 0x77F));
    }

    #[test]
    fn conflict_guard() {
        let mut a = AutoTx::default();
        a.set_heartbeat(hb(1, 100), 0);
        a.on_connect(0);
        assert!(a.due(0).is_some());
        // Our own frame (Tx), another node, an extended ID: no conflict.
        let mut own = CanFrame::new(0x701, &[0x05]);
        own.dir = Dir::Tx;
        assert!(a.on_rx(&own, 10).is_empty());
        assert!(a.on_rx(&rx(0x702, &[0x05]), 10).is_empty());
        let mut ext = rx(0x701, &[0x05]);
        ext.extended = true;
        assert!(a.on_rx(&ext, 10).is_empty());
        assert!(a.due(100).is_some());
        // A boot-up of a device with node-ID 1.
        let out = a.on_rx(&rx(0x701, &[0x00]), 150);
        assert_eq!(out, vec![AutoTxOut::HeartbeatConflict(1), AutoTxOut::Error("Master heartbeat stopped: node-ID 1 is used by a device".into())]);
        assert_eq!(a.due(200), None);
        assert_eq!(a.heartbeat(), None);
        assert_eq!(a.state().heartbeat, None);
        // A heartbeat of a device with the same node-ID also stops it.
        a.set_heartbeat(hb(1, 100), 300);
        assert!(a.due(300).is_some());
        assert_eq!(a.on_rx(&rx(0x701, &[0x05]), 310)[0], AutoTxOut::HeartbeatConflict(1));
        assert_eq!(a.due(400), None);
    }

    #[test]
    fn auto_start_on_boot_up_and_pre_operational() {
        let mut a = AutoTx::default();
        a.set_auto_start(&[16]);
        // Not active: nothing.
        assert!(a.on_rx(&rx(0x710, &[0x00]), 0).is_empty());
        a.on_connect(0);
        let out = a.on_rx(&rx(0x710, &[0x00]), 100);
        assert_eq!(sends(&out), vec![CanFrame::new(0x000, &[0x01, 16])]);
        assert!(out.contains(&AutoTxOut::Info("Auto start: NMT Start sent to node 16 (boot-up)".into())));
        let out = a.on_rx(&rx(0x710, &[0x7F]), 2200);
        assert_eq!(sends(&out), vec![CanFrame::new(0x000, &[0x01, 16])]);
        assert!(out.contains(&AutoTxOut::Info("Auto start: NMT Start sent to node 16 (pre-operational)".into())));
        // Operational, stopped and other states: nothing.
        assert!(a.on_rx(&rx(0x710, &[0x05]), 5000).is_empty());
        assert!(a.on_rx(&rx(0x710, &[0x04]), 8000).is_empty());
        // A node that is not in the list, and a sent frame: nothing.
        assert!(a.on_rx(&rx(0x711, &[0x00]), 9000).is_empty());
        let mut own = rx(0x710, &[0x00]);
        own.dir = Dir::Tx;
        assert!(a.on_rx(&own, 9000).is_empty());
        // Never a broadcast: node 0 is not a valid list entry.
        a.set_auto_start(&[0, 16]);
        assert_eq!(a.state().auto_start, vec![16]);
    }

    #[test]
    fn auto_start_at_most_once_in_two_seconds() {
        let mut a = AutoTx::default();
        a.set_auto_start(&[16]);
        a.on_connect(0);
        assert_eq!(sends(&a.on_rx(&rx(0x710, &[0x7F]), 1000)).len(), 1);
        assert!(a.on_rx(&rx(0x710, &[0x7F]), 1500).is_empty());
        assert!(a.on_rx(&rx(0x710, &[0x00]), 2999).is_empty());
        assert_eq!(sends(&a.on_rx(&rx(0x710, &[0x7F]), 3000)).len(), 1);
    }

    #[test]
    fn auto_start_stops_after_five_in_sixty_seconds() {
        let mut a = AutoTx::default();
        a.set_auto_start(&[16, 20]);
        a.on_connect(0);
        for i in 0..5u64 {
            assert_eq!(sends(&a.on_rx(&rx(0x710, &[0x00]), i * 3000)).len(), 1, "start {i}");
        }
        let out = a.on_rx(&rx(0x710, &[0x00]), 15_000);
        assert_eq!(out, vec![AutoTxOut::Error("Auto start of node 16 stopped: the node does not stay operational".into())]);
        assert!(a.on_rx(&rx(0x710, &[0x00]), 100_000).is_empty(), "stopped until the next Connect");
        assert_eq!(a.state().auto_start, vec![20]);
        // The other node is not affected.
        assert_eq!(sends(&a.on_rx(&rx(0x714, &[0x00]), 15_000)).len(), 1);
        // The next Connect allows it again.
        a.on_disconnect();
        a.on_connect(200_000);
        assert_eq!(a.state().auto_start, vec![16, 20]);
        assert_eq!(sends(&a.on_rx(&rx(0x710, &[0x00]), 200_000)).len(), 1);
    }

    #[test]
    fn auto_start_counter_reset_by_operational_and_by_time() {
        let mut a = AutoTx::default();
        a.set_auto_start(&[16]);
        a.on_connect(0);
        // An operational heartbeat between the Starts: never stops.
        for i in 0..10u64 {
            assert_eq!(sends(&a.on_rx(&rx(0x710, &[0x00]), i * 3000)).len(), 1, "start {i}");
            assert!(a.on_rx(&rx(0x710, &[0x05]), i * 3000 + 500).is_empty());
        }
        // Five Starts spread over more than 60 s: the oldest drop out.
        let mut b = AutoTx::default();
        b.set_auto_start(&[16]);
        b.on_connect(0);
        for i in 0..8u64 {
            assert_eq!(sends(&b.on_rx(&rx(0x710, &[0x00]), i * 12_500)).len(), 1, "start {i}");
        }
    }

    #[test]
    fn node_list_text() {
        assert_eq!(parse_nodes("16, 20"), Ok(vec![16, 20]));
        assert_eq!(parse_nodes(" 20 16 16;3 "), Ok(vec![3, 16, 20]));
        assert_eq!(parse_nodes(""), Ok(vec![]));
        assert!(parse_nodes("0").is_err());
        assert!(parse_nodes("128").is_err());
        assert!(parse_nodes("1a").is_err());
        assert_eq!(nodes_text(&[16, 20]), "16, 20");
        assert_eq!(state_label(0x7F), "Pre-operational");
    }
}
