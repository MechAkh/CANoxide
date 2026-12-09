//! The event log and the node state watch (heartbeat consumer).
//!
//! `EventLog` holds the newest `MAX_EVENTS` events in time order, each with
//! the bus time stamp (the clock of the trace and the graph), a kind, an
//! optional node and a short text. The Graph draws them as markers; a later
//! session report reads the structured kinds.
//!
//! `NodeWatch` follows the heartbeats of every node that sends one: a node
//! is "lost" when no heartbeat arrives for `LOST_PERIODS` times its
//! measured period, at least `LOST_MIN_US`. It reports state changes,
//! boot-ups, lost and back as events; the first heartbeat of a node (after
//! a clear, that is after Connect) is not a change. It never sends a frame.

use crate::can::{CanFrame, Dir};
use crate::canopen::decode::emcy_code_text;
use crate::canopen::nmt::{NmtCommand, NodeState};
use crate::canopen::{COB_EMCY, COB_HEARTBEAT, COB_NMT};
use std::collections::{BTreeMap, VecDeque};

/// The log keeps the newest events up to this count.
pub const MAX_EVENTS: usize = 10_000;
/// A node is lost after this many heartbeat periods without a heartbeat ...
pub const LOST_PERIODS: u64 = 3;
/// ... and not before this time (us).
pub const LOST_MIN_US: u64 = 2_000_000;

/// What happened (structured, for the markers and a later report).
#[derive(Clone, Debug, PartialEq)]
pub enum EventKind {
    /// A heartbeat with another state than the one before, or a boot-up.
    NodeState { from: NodeState, to: NodeState },
    HeartbeatLost,
    HeartbeatBack,
    /// An NMT command sent by the user (`auto` false) or by Auto start.
    /// The node of the event is `None` for "all nodes".
    NmtSent { cmd: NmtCommand, auto: bool },
    /// An SDO write and its result (`error`: `None` = ok, else the abort
    /// or error text).
    SdoWrite { index: u16, sub: u8, value: String, error: Option<String> },
    Emcy { code: u16, register: u8 },
    Connect,
    Disconnect,
}

/// The colour group of an event (the Graph markers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    /// A node state change or a lost heartbeat: a warning.
    Warning,
    /// A heartbeat back, an operational node: good news.
    Good,
    /// A command or a write that CANoxide sent.
    Command,
    /// A failed write or an EMCY.
    Error,
    /// Connect and disconnect.
    Link,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// Bus time stamp (us), the clock of the trace and the graph.
    pub t_us: u64,
    pub node: Option<u8>,
    pub kind: EventKind,
    /// The full text (hover, report).
    pub text: String,
}

/// The short name of an NMT command in a marker ("start", "pre-op").
fn cmd_short(c: NmtCommand) -> &'static str {
    match c {
        NmtCommand::Start => "start",
        NmtCommand::Stop => "stop",
        NmtCommand::PreOperational => "pre-op",
        NmtCommand::ResetNode => "reset node",
        NmtCommand::ResetCommunication => "reset comm",
    }
}

/// The short name of a state in a marker ("pre-op").
fn state_short(s: NodeState) -> String {
    match s {
        NodeState::PreOperational => "pre-op".to_string(),
        other => other.label().to_ascii_lowercase(),
    }
}

/// The state change gives a status bar warning: Operational to
/// Pre-operational or Stopped, and any state to boot-up.
pub fn state_change_matters(from: NodeState, to: NodeState) -> bool {
    to == NodeState::BootUp || (from == NodeState::Operational && matches!(to, NodeState::PreOperational | NodeState::Stopped))
}

/// "0x2001:00" as "2001" (sub 0) or "2001:01".
fn object_short(index: u16, sub: u8) -> String {
    if sub == 0 {
        format!("{index:04X}")
    } else {
        format!("{index:04X}:{sub:02X}")
    }
}

impl Event {
    /// An event with its full text.
    pub fn new(t_us: u64, node: Option<u8>, kind: EventKind) -> Event {
        let n = node.map_or_else(|| "all".to_string(), |n| n.to_string());
        let text = match &kind {
            EventKind::NodeState { from, to } => format!("Node {n}: {} to {}", from.label(), to.label()),
            EventKind::HeartbeatLost => format!("Node {n}: heartbeat lost"),
            EventKind::HeartbeatBack => format!("Node {n}: heartbeat back"),
            EventKind::NmtSent { cmd, auto } => {
                let to = if node.is_some() { format!("node {n}") } else { "all nodes".to_string() };
                format!("NMT {} sent to {to}{}", cmd.label(), if *auto { " (Auto start)" } else { "" })
            }
            EventKind::SdoWrite { index, sub, value, error } => {
                let r = error.as_deref().map_or_else(|| "ok".to_string(), |e| format!("failed: {e}"));
                format!("SDO write node {n} 0x{index:04X}:{sub:02X} = {value}: {r}")
            }
            EventKind::Emcy { code, register } => format!("EMCY node {n}: 0x{code:04X} {}, error register 0x{register:02X}", emcy_code_text(*code)),
            EventKind::Connect => "Connect".to_string(),
            EventKind::Disconnect => "Disconnect".to_string(),
        };
        Event { t_us, node, kind, text }
    }

    /// The bus time in seconds (the graph clock).
    pub fn t_s(&self) -> f64 {
        self.t_us as f64 / 1e6
    }

    /// The short label of a marker ("SDO 2001=12000", "NMT start 16",
    /// "16 pre-op").
    pub fn label(&self) -> String {
        let n = self.node.map_or_else(|| "all".to_string(), |n| n.to_string());
        match &self.kind {
            EventKind::NodeState { to, .. } => format!("{n} {}", state_short(*to)),
            EventKind::HeartbeatLost => format!("{n} lost"),
            EventKind::HeartbeatBack => format!("{n} back"),
            EventKind::NmtSent { cmd, .. } => format!("NMT {} {n}", cmd_short(*cmd)),
            EventKind::SdoWrite { index, sub, value, error } => {
                let v = if value.chars().count() > 16 { format!("{}...", value.chars().take(16).collect::<String>()) } else { value.clone() };
                format!("SDO {}={v}{}", object_short(*index, *sub), if error.is_some() { " failed" } else { "" })
            }
            EventKind::Emcy { code, .. } => format!("EMCY {n} {code:04X}"),
            EventKind::Connect => "Connect".to_string(),
            EventKind::Disconnect => "Disconnect".to_string(),
        }
    }

    pub fn category(&self) -> Category {
        match &self.kind {
            EventKind::NodeState { to: NodeState::Operational, .. } | EventKind::HeartbeatBack => Category::Good,
            EventKind::NodeState { .. } | EventKind::HeartbeatLost => Category::Warning,
            EventKind::NmtSent { .. } => Category::Command,
            EventKind::SdoWrite { error: None, .. } => Category::Command,
            EventKind::SdoWrite { .. } | EventKind::Emcy { .. } => Category::Error,
            EventKind::Connect | EventKind::Disconnect => Category::Link,
        }
    }

    /// The status bar warning of this event ("Node 16: pre-operational"),
    /// `None` for an event that is not a node warning.
    pub fn warning(&self) -> Option<String> {
        let n = self.node?;
        match &self.kind {
            EventKind::NodeState { from, to } if state_change_matters(*from, *to) => Some(format!("Node {n}: {}", to.label().to_ascii_lowercase())),
            EventKind::HeartbeatLost => Some(format!("Node {n}: heartbeat lost")),
            EventKind::HeartbeatBack => Some(format!("Node {n}: heartbeat back")),
            _ => None,
        }
    }
}

/// The NMT command and node of a sent NMT frame (node `None`: all).
pub fn nmt_of(f: &CanFrame) -> Option<(NmtCommand, Option<u8>)> {
    if f.extended || f.rtr || f.id != COB_NMT || f.dlc < 2 {
        return None;
    }
    let cmd = NmtCommand::from_code(f.data[0])?;
    let node = f.data[1];
    Some((cmd, if node == 0 { None } else { Some(node) }))
}

/// The node and state of a received heartbeat or boot-up frame.
pub fn heartbeat_of(f: &CanFrame) -> Option<(u8, NodeState)> {
    if f.extended || f.rtr || f.dir != Dir::Rx || f.dlc < 1 || f.id <= COB_HEARTBEAT || f.id > COB_HEARTBEAT + 127 {
        return None;
    }
    Some(((f.id - COB_HEARTBEAT) as u8, NodeState::from_byte(f.data[0])))
}

/// The EMCY event of a received EMCY frame (0x81..0xFF, at least 3 bytes).
pub fn emcy_event(f: &CanFrame) -> Option<Event> {
    if f.extended || f.rtr || f.dir != Dir::Rx || f.dlc < 3 || f.id <= COB_EMCY || f.id > COB_EMCY + 127 {
        return None;
    }
    let code = u16::from_le_bytes([f.data[0], f.data[1]]);
    Some(Event::new(f.timestamp_us, Some((f.id - COB_EMCY) as u8), EventKind::Emcy { code, register: f.data[2] }))
}

/// The bounded list of events, in time order.
#[derive(Clone, Debug, Default)]
pub struct EventLog {
    events: VecDeque<Event>,
}

impl EventLog {
    /// Add an event at its place in time (an event with the same time goes
    /// after the ones already there). The oldest go above `MAX_EVENTS`.
    pub fn push(&mut self, e: Event) {
        let i = self.events.partition_point(|x| x.t_us <= e.t_us);
        self.events.insert(i, e);
        while self.events.len() > MAX_EVENTS {
            self.events.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.events.clear();
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Event> {
        self.events.iter()
    }

    /// The events with `t0_us <= t_us <= t1_us`.
    pub fn in_range(&self, t0_us: u64, t1_us: u64) -> impl Iterator<Item = &Event> {
        let a = self.events.partition_point(|x| x.t_us < t0_us);
        let b = self.events.partition_point(|x| x.t_us <= t1_us).max(a);
        self.events.range(a..b)
    }
}

/// The time without a heartbeat after which a node is lost (us).
pub fn lost_limit_us(period_us: u64) -> u64 {
    (LOST_PERIODS * period_us).max(LOST_MIN_US)
}

#[derive(Clone, Copy, Debug)]
struct Watched {
    state: NodeState,
    last_us: u64,
    /// The last two intervals between heartbeats (the period is the longer
    /// one, so that one early heartbeat does not shorten the limit).
    dt: [Option<u64>; 2],
    lost: bool,
}

impl Watched {
    fn period_us(&self) -> Option<u64> {
        match self.dt {
            [Some(a), Some(b)] => Some(a.max(b)),
            [a, b] => a.or(b),
        }
    }

    fn deadline_us(&self) -> Option<u64> {
        if self.lost {
            return None;
        }
        self.period_us().map(|p| self.last_us + lost_limit_us(p))
    }
}

/// The heartbeat consumer: per node the last state, the last heartbeat
/// time and the measured period.
#[derive(Clone, Debug, Default)]
pub struct NodeWatch {
    nodes: BTreeMap<u8, Watched>,
}

impl NodeWatch {
    /// Forget every node (at Connect: the next heartbeat is a first one).
    pub fn clear(&mut self) {
        self.nodes.clear();
    }

    /// A heartbeat or boot-up of `node` at `t_us`: the events it gives.
    pub fn on_heartbeat(&mut self, node: u8, state: NodeState, t_us: u64) -> Vec<Event> {
        let Some(w) = self.nodes.get_mut(&node) else {
            self.nodes.insert(node, Watched { state, last_us: t_us, dt: [None, None], lost: false });
            return Vec::new();
        };
        let mut out = Vec::new();
        if w.lost {
            // The gap is not a period.
            w.lost = false;
            out.push(Event::new(t_us, Some(node), EventKind::HeartbeatBack));
        } else {
            w.dt = [Some(t_us.saturating_sub(w.last_us)), w.dt[0]];
        }
        if state != w.state || state == NodeState::BootUp {
            out.push(Event::new(t_us, Some(node), EventKind::NodeState { from: w.state, to: state }));
        }
        w.state = state;
        w.last_us = w.last_us.max(t_us);
        out
    }

    /// The bus time is `now_us`: a "heartbeat lost" event for each node
    /// whose limit passed (at the time the limit ended).
    pub fn tick(&mut self, now_us: u64) -> Vec<Event> {
        let mut out = Vec::new();
        for (&node, w) in self.nodes.iter_mut() {
            if let Some(d) = w.deadline_us() {
                if now_us > d {
                    w.lost = true;
                    out.push(Event::new(d, Some(node), EventKind::HeartbeatLost));
                }
            }
        }
        out
    }

    /// The time of the last heartbeat of a lost node (`None`: not lost).
    pub fn lost_since(&self, node: u8) -> Option<u64> {
        self.nodes.get(&node).filter(|w| w.lost).map(|w| w.last_us)
    }

    /// The earliest time at which a node becomes lost.
    pub fn next_deadline_us(&self) -> Option<u64> {
        self.nodes.values().filter_map(|w| w.deadline_us()).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 1_000_000;

    fn ev(t: u64) -> Event {
        Event::new(t, None, EventKind::Connect)
    }

    #[test]
    fn log_order_bound_clear_range() {
        let mut l = EventLog::default();
        l.push(ev(30));
        l.push(ev(10));
        l.push(ev(20));
        l.push(Event::new(20, Some(1), EventKind::HeartbeatLost));
        let t: Vec<u64> = l.iter().map(|e| e.t_us).collect();
        assert_eq!(t, vec![10, 20, 20, 30]);
        // The same time: the new one goes after the old one.
        assert_eq!(l.iter().nth(2).map(|e| e.kind.clone()), Some(EventKind::HeartbeatLost));
        assert_eq!(l.in_range(15, 25).count(), 2);
        assert_eq!(l.in_range(10, 10).count(), 1);
        assert_eq!(l.in_range(31, 40).count(), 0);
        assert_eq!(l.in_range(40, 10).count(), 0, "an empty range");
        l.clear();
        assert!(l.is_empty());
        for i in 0..(MAX_EVENTS as u64 + 5) {
            l.push(ev(i));
        }
        assert_eq!(l.len(), MAX_EVENTS);
        assert_eq!(l.iter().next().map(|e| e.t_us), Some(5), "the oldest went");
        assert_eq!(l.iter().last().map(|e| e.t_us), Some(MAX_EVENTS as u64 + 4));
    }

    #[test]
    fn labels_texts_and_warnings() {
        let e = Event::new(1, Some(16), EventKind::SdoWrite { index: 0x2001, sub: 0, value: "12000".into(), error: None });
        assert_eq!(e.label(), "SDO 2001=12000");
        assert_eq!(e.text, "SDO write node 16 0x2001:00 = 12000: ok");
        assert_eq!(e.category(), Category::Command);
        assert_eq!(e.warning(), None);
        let e = Event::new(1, Some(16), EventKind::SdoWrite { index: 0x2001, sub: 2, value: "5".into(), error: Some("abort 0x06090011: x".into()) });
        assert_eq!(e.label(), "SDO 2001:02=5 failed");
        assert!(e.text.ends_with("failed: abort 0x06090011: x"), "{}", e.text);
        assert_eq!(e.category(), Category::Error);
        let e = Event::new(1, Some(16), EventKind::NmtSent { cmd: NmtCommand::Start, auto: false });
        assert_eq!((e.label().as_str(), e.text.as_str()), ("NMT start 16", "NMT Start sent to node 16"));
        let e = Event::new(1, Some(16), EventKind::NmtSent { cmd: NmtCommand::Start, auto: true });
        assert_eq!(e.text, "NMT Start sent to node 16 (Auto start)");
        let e = Event::new(1, None, EventKind::NmtSent { cmd: NmtCommand::ResetNode, auto: false });
        assert_eq!((e.label().as_str(), e.text.as_str()), ("NMT reset node all", "NMT Reset node sent to all nodes"));
        let e = Event::new(1, Some(16), EventKind::NodeState { from: NodeState::Operational, to: NodeState::PreOperational });
        assert_eq!(e.label(), "16 pre-op");
        assert_eq!(e.warning().as_deref(), Some("Node 16: pre-operational"));
        assert_eq!(e.category(), Category::Warning);
        let e = Event::new(1, Some(16), EventKind::NodeState { from: NodeState::PreOperational, to: NodeState::Operational });
        assert_eq!(e.warning(), None, "a start is not a warning");
        assert_eq!(e.category(), Category::Good);
        let e = Event::new(1, Some(16), EventKind::NodeState { from: NodeState::PreOperational, to: NodeState::Stopped });
        assert_eq!(e.warning(), None, "only from Operational");
        let e = Event::new(1, Some(16), EventKind::NodeState { from: NodeState::Stopped, to: NodeState::BootUp });
        assert_eq!(e.warning().as_deref(), Some("Node 16: boot-up"));
        assert_eq!(Event::new(1, Some(16), EventKind::HeartbeatLost).warning().as_deref(), Some("Node 16: heartbeat lost"));
        assert_eq!(Event::new(1, Some(16), EventKind::HeartbeatBack).warning().as_deref(), Some("Node 16: heartbeat back"));
        let e = Event::new(1, Some(5), EventKind::Emcy { code: 0x8130, register: 0x11 });
        assert_eq!(e.label(), "EMCY 5 8130");
        assert!(e.text.starts_with("EMCY node 5: 0x8130 "), "{}", e.text);
        assert_eq!(e.t_s(), 1e-6);
    }

    #[test]
    fn frame_helpers() {
        let mut f = CanFrame::new(0x710, &[0x7F]);
        f.dir = Dir::Rx;
        assert_eq!(heartbeat_of(&f), Some((16, NodeState::PreOperational)));
        f.dir = Dir::Tx;
        assert_eq!(heartbeat_of(&f), None, "a sent heartbeat (master) is not watched");
        assert_eq!(heartbeat_of(&CanFrame::new(0x700, &[0])), None);
        let mut e = CanFrame::new(0x085, &[0x30, 0x81, 0x11, 0, 0, 0, 0, 0]);
        e.dir = Dir::Rx;
        e.timestamp_us = 7;
        let ev = emcy_event(&e).unwrap();
        assert_eq!((ev.t_us, ev.node, ev.kind), (7, Some(5), EventKind::Emcy { code: 0x8130, register: 0x11 }));
        assert!(emcy_event(&CanFrame::new(0x080, &[])).is_none(), "SYNC");
        assert_eq!(nmt_of(&CanFrame::new(0, &[0x01, 16])), Some((NmtCommand::Start, Some(16))));
        assert_eq!(nmt_of(&CanFrame::new(0, &[0x81, 0])), Some((NmtCommand::ResetNode, None)));
        assert_eq!(nmt_of(&CanFrame::new(0, &[0x33, 1])), None);
        assert_eq!(nmt_of(&CanFrame::new(0x701, &[0x01, 1])), None);
    }

    #[test]
    fn watch_first_heartbeat_is_not_a_change() {
        let mut w = NodeWatch::default();
        assert!(w.on_heartbeat(16, NodeState::Operational, 0).is_empty());
        // One heartbeat: no period, never lost.
        assert!(w.tick(100 * S).is_empty());
        assert_eq!(w.next_deadline_us(), None);
        // The same state: nothing.
        assert!(w.on_heartbeat(16, NodeState::Operational, 101 * S).is_empty());
    }

    #[test]
    fn watch_lost_after_three_periods_and_at_least_2_s() {
        let mut w = NodeWatch::default();
        // Period 1 s: the limit is 3 s.
        for k in 0..3 {
            assert!(w.on_heartbeat(16, NodeState::Operational, k * S).is_empty());
        }
        assert_eq!(w.next_deadline_us(), Some(5 * S));
        assert!(w.tick(5 * S).is_empty(), "exactly at the limit: not yet");
        let ev = w.tick(5 * S + 1);
        assert_eq!(ev.len(), 1);
        assert_eq!((ev[0].t_us, ev[0].node, ev[0].kind.clone()), (5 * S, Some(16), EventKind::HeartbeatLost));
        assert_eq!(w.lost_since(16), Some(2 * S));
        assert!(w.tick(60 * S).is_empty(), "reported once");
        assert_eq!(w.next_deadline_us(), None);
        // Back: one event; the gap is not a period (the limit stays 3 s).
        let ev = w.on_heartbeat(16, NodeState::Operational, 60 * S);
        assert_eq!(ev.iter().map(|e| e.kind.clone()).collect::<Vec<_>>(), vec![EventKind::HeartbeatBack]);
        assert_eq!(w.lost_since(16), None);
        assert_eq!(w.next_deadline_us(), Some(63 * S));
        // Period 0.1 s: the limit is 2 s, not 0.3 s.
        let mut w = NodeWatch::default();
        w.on_heartbeat(5, NodeState::Operational, 0);
        w.on_heartbeat(5, NodeState::Operational, S / 10);
        assert!(w.tick(S / 10 + 2 * S).is_empty());
        assert_eq!(w.tick(S / 10 + 2 * S + 1).len(), 1);
        // One early heartbeat does not shorten the limit (the longer of
        // the last two intervals).
        let mut w = NodeWatch::default();
        w.on_heartbeat(7, NodeState::Operational, 0);
        w.on_heartbeat(7, NodeState::Operational, 5 * S);
        w.on_heartbeat(7, NodeState::Operational, 5 * S + 1000);
        assert_eq!(w.next_deadline_us(), Some(5 * S + 1000 + 15 * S));
    }

    #[test]
    fn watch_state_changes_reported_once() {
        let mut w = NodeWatch::default();
        w.on_heartbeat(16, NodeState::Operational, 0);
        let ev = w.on_heartbeat(16, NodeState::PreOperational, S);
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].kind, EventKind::NodeState { from: NodeState::Operational, to: NodeState::PreOperational });
        assert_eq!(ev[0].warning().as_deref(), Some("Node 16: pre-operational"));
        assert!(w.on_heartbeat(16, NodeState::PreOperational, 2 * S).is_empty(), "once");
        // Each boot-up is a change, also after a boot-up.
        assert_eq!(w.on_heartbeat(16, NodeState::BootUp, 3 * S).len(), 1);
        assert_eq!(w.on_heartbeat(16, NodeState::BootUp, 4 * S).len(), 1);
        // Lost, then back with another state: both are reported.
        let ev = w.tick(100 * S);
        assert_eq!(ev.len(), 1);
        let ev = w.on_heartbeat(16, NodeState::Operational, 101 * S);
        let kinds: Vec<EventKind> = ev.into_iter().map(|e| e.kind).collect();
        assert_eq!(kinds, vec![EventKind::HeartbeatBack, EventKind::NodeState { from: NodeState::BootUp, to: NodeState::Operational }]);
        // Clear (Connect): the next heartbeat is a first one again.
        w.clear();
        assert!(w.on_heartbeat(16, NodeState::Stopped, 200 * S).is_empty());
    }
}
