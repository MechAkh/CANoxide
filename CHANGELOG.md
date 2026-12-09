# Changelog

The notable changes of each release. The release pages on GitHub have the
download files and their SHA-256 checksums.

## 0.8.0 (2026-12-09)

The new functions of this version are tested with the simulator and with
automatic tests only, not on hardware. Three of them send frames after
Connect when you turn them on (master heartbeat, Auto start, "On
connect"); all three are off by default.

### New

- **Master heartbeat (off by default):** the Network view has a row
  "Master heartbeat" (Produce, node-ID, period, state). While connected,
  CANoxide sends the heartbeat `0x700 + node-ID` with the state byte
  (Operational, Pre-operational or Stopped) every period, the first frame
  at once. No boot-up frame is sent. When a heartbeat or boot-up with the
  same COB-ID is received (a device uses this node-ID), the master
  heartbeat stops and an error text says so.
- **Auto start (off by default):** a node in the "Auto start nodes" list
  (or with the "Auto start" box in the node table) gets NMT Start when its
  boot-up or pre-operational heartbeat is received. At most one Start per
  node in 2 s; after 5 Starts in 60 s without an operational heartbeat
  the Auto start of that node stops until the next Connect. Each Start is
  in the trace and in the status line. Never to all nodes.
- **Transmit list "On connect" (off by default):** a periodic or
  on-receive entry with "On connect" starts at each Connect, as if Start
  was pressed. Disconnect stops it as before.
- All three are never active in listen-only mode or in a log replay, and
  stop at disconnect. While anything sends by itself, the status bar
  shows an "Auto TX" item (for example `Auto TX: heartbeat 0x701 ·
  2 periodic · auto start 16`) in the warning colour; the hover text
  lists the entries.
- **Manual SDO box, Recent:** the "Recent" menu lists the last 10
  different writes of the box in this run (newest first, not saved), as
  `0x2001:00 = 12000 (UNSIGNED16)`. A click on the text fills the fields
  and sends nothing; the send icon fills the fields and writes (with the
  question when it is on). A write that the device aborts is listed too.
- **Manual SDO box, Enter:** Enter in Value writes (the same checks and
  question as Write); Enter in Index or Sub reads.
- **"Do not ask again"** in the question of an SDO write ("Write object"):
  ticked and confirmed, it turns off Settings > Safety > Confirm before SDO
  write. Danger questions never have it.
- **Messages filter terms:** the filter text is split at spaces and a row
  must match each term. `=701` shows only that COB-ID, `700-77F` a range
  (hex, both ends included; 29-bit IDs too); other terms are a part of the
  row text as before. A term that looks like `=` or a range but is not
  valid matches nothing and is shown in red.
- **Messages Type box:** show only the rows of one message type (TPDO,
  Heartbeat, SDO req and so on); it works together with the filter text.
- **One window per data folder:** a second start of CANoxide with the same
  data folder brings the open window to the front and exits (Windows; if
  the window is not found: "CANoxide is already running"). On Linux the
  second start shows "CANoxide is already running" and exits. New setting
  Settings > Data folder > "Allow more than one window" (off), and the
  switch `--new-instance` for one start, for two adapters in two windows.
- **Stale values:** in the Messages view a row whose newest frame is older
  than 5 cycle times (at least 2 s) is dimmed and its Age is in the
  warning colour; in the Graph signal table the Last value of such a
  signal is dimmed (hover: "no new value for 17 min"). The rule is the one
  of the Dashboard. A row with one frame is never stale. Nothing is stale
  while not connected or while a replay is paused.
- **Node state watch:** a node that has sent heartbeats and sends none for
  3 heartbeat periods (at least 2 s) is "Lost" in the Network node table
  (warning colour, with the time since its last heartbeat). The next
  heartbeat ends it. Operational to Pre-operational or Stopped, a boot-up,
  heartbeat lost and heartbeat back give a status bar warning (for example
  `Node 16: pre-operational`, `+2` when there are more, the list on
  hover); a click acknowledges all. The first heartbeat after Connect is
  not a change. Connect and Disconnect clear the warnings. Nothing is sent.
- **Event log:** node state changes, heartbeat lost and back, NMT commands
  (by the user or by Auto start), SDO writes with the result, EMCYs,
  Connect and Disconnect are kept with their bus time (the newest
  10 000). Clear in the Trace clears it too. It is not saved yet.
- **Graph, Events (off by default, saved):** each event in view is a thin
  line with a short label (`SDO 2001=12000`, `NMT start 16`, `16 pre-op`);
  the full text on hover. With more than 200 events in view the labels
  are left out. The markers do not change the scaling.
- **Graph, Cursors:** a click in the plot places cursor A, the next click
  B, then the nearer one; a drag moves the nearer one. A line under the
  plot shows both times and Δt; the signal table shows the values at A
  and B (the newest point at or before the cursor) and B − A. In Follow
  mode the cursors keep their time.
- **Scaling and bits:** in the Object dictionary, "Scaling and bits..."
  (toolbar, for the selected object, or a right-click on a name) sets a
  factor, an offset, a unit and a name per bit of an object (8, 16, 24 or
  32 bit rows by the type). They are saved in a notes file beside the EDS
  in the library (`MyDevice.eds` -> `MyDevice.notes.json`). A value then
  shows as `0x82 = ready | fault` (the names of the set bits; `bit 3` for a
  set bit without a name) or as `12.029 V` (raw x factor + offset, with
  the digits of the factor); bit names win over scaling. The raw value is
  on the hover text, in the Hex or Decimal mode. This applies in the
  Object dictionary, in the decoded PDO texts of the Trace and Messages
  views, and in the mapped values of the Messages bit view. A notes file
  that cannot be read gives one warning and is ignored; Save in the
  dialog replaces it and keeps the old file as `.notes.json.bad`. Removing
  an EDS from the library removes its notes file.
- **Error register 0x1001** shows its bits by name, for example
  `0x03 = generic | current`, also without a notes file.
- **Signals from the notes:** a new PDO or SDO-poll signal without a scale,
  offset and unit of its own takes them from the notes; saved signals do
  not change. A named bit of an object in a known PDO goes to the Graph
  from the dialog ("Add to graph", a 1-bit raw signal of the PDO frame);
  an object in no PDO says "not in a PDO".
- **Live values in the Object dictionary:** the Value column shows the
  newest value of an object from a PDO of the active device (mapping from
  the EDS or from "read PDOs") with a small "PDO" tag; the hover text
  names the PDO and the age. An SDO read or write replaces it until a
  newer PDO frame comes.
- **Read all objects:** a toolbar button of the Object dictionary reads
  every readable object of the device once by SDO, one after the other,
  with progress and Cancel. It asks first ("Read N objects from node
  X?") and never writes. Write-only and DOMAIN objects are left out.

### Changed

- **Manual SDO box:** a new Index or Sub of an object of the EDS sets the
  Type box to the type of the object; a type picked by hand stays until the
  next change. The object name is shown beside the fields (long names cut,
  the full name on hover). The "Type from EDS" button is gone.
- **Messages after a node scan:** the rows of the scan requests (0x601 to
  0x67F) to nodes that did not answer are removed when they hold nothing
  but the scan's own frame. The Trace keeps every frame.
- **PEAK channel list:** a channel that another program has open (for
  example a first CANoxide window) is listed as "in use by another
  program" and not available, and the hint under the channel box says so
  instead of "no available channel". A channel open in PCAN-View is listed
  as "open in PCAN-View".

## 0.7.0 (2026-12-01)

### New

- **Linux x86-64:** the GUI (`CANoxide`) and the CLI (`canoxide-cli`) build
  and run on Linux, next to Windows. Developed and tested on Ubuntu 26.04
  (Wayland session); other distributions are not tested. No macOS port.
  The release has `CANoxide-<version>-linux-x86_64.tar.gz` with both
  programs, the licence, the third-party notices and the font licences (no
  installer), and its checksum in `SHA256SUMS-linux.txt`. The
  update check is Windows only in this version.
- **SocketCAN adapter (Linux):** one backend for every CAN interface with a
  kernel driver (`can0`; PEAK, Kvaser and others) and for `vcan0`. The
  channel list shows the CAN interfaces of the system, and a down
  interface as "(down, not available)". Classic CAN only. On Linux the
  adapters are Simulator, SocketCAN, SLCAN (TCP) and Log file; PEAK,
  CANfox, Kvaser and SLCAN on a serial port stay Windows only.
- **SocketCAN bit rate and listen-only from the GUI (Linux):** the bit rate
  box is enabled for a CAN interface (`can0`) and shows the bit rate of an
  interface that is up. Connect reads the interface (no root). When the
  interface is down, or its bit rate or listen-only mode differs from the
  Connect bar, CANoxide takes it down, sets the bit rate and listen-only,
  and brings it up. This asks for the password in the dialog of the
  desktop (`pkexec`, polkit) and affects every program that uses the
  interface. Cancel or a wrong password: "not authorised: the interface
  was not changed", with the manual `sudo ip link` command; nothing is
  opened. Listen only now sets the listen-only mode of the controller, so
  it does not acknowledge frames. A `vcan` interface has no bit rate: the
  box shows "set by the system", and Connect only brings it up. A bit rate
  that is not in the list (for example 83.333 kbit/s) is shown beside the
  box and kept unless you pick one. The status and the bus load use the
  real bit rate when it is known. New setting in Settings > Connection
  (Linux only, on by default): "Let CANoxide set up the SocketCAN
  interface"; off, Connect never asks for the password and a mismatch is
  an error with the manual command. Needs `ip` (iproute2) and `pkexec`
  with a polkit agent.
- **SocketCAN in the CLI:** `--adapter socketcan --channel can0`. The CLI
  never changes an interface and never asks for a password. Without
  `--bitrate` it uses the interface as it is; a `--bitrate` that differs
  from the bit rate of a `can` interface is a usage error (exit 2) that
  names both values and the manual command. With `vcan` `--bitrate` has no
  effect. `--adapter socketcan adapters` also shows the kind, the bit rate
  and listen-only of each interface (null when unknown or `vcan`).
- **Linux data folder:** `$XDG_DATA_HOME/canoxide`, else
  `~/.local/share/canoxide`. No portable mode on Linux.
- **Hardware test on Linux:** SocketCAN is tested with one PEAK PCAN-USB
  (kernel driver `peak_usb`) at 500 kbit/s. With `canoxide-cli`: receive
  of a live bus and the send of single frames, with the bit rate set by
  hand. With the GUI on that `can0`: **Connect** with the password dialog
  (`pkexec`), and a real change of the interface by CANoxide (listen-only
  on and off at 500 kbit/s: down, set, up); Cancel of the dialog leaves
  the interface unchanged; Connect on an interface that already matches
  asks for nothing. The read of the interface state is tested on that
  `can0` and on `vcan0`; the GUI on `vcan0` (connect, send, trace); the
  decision logic and the texts with automatic tests. Not tested: a change
  of the bit rate itself by CANoxide (only 500 kbit/s was used), and the
  CLI `--bitrate` mismatch error on a real interface. Not tested on
  hardware: the error states and bus off, an
  interface that goes down while open, an SDO exchange with a real node,
  other adapters (Kvaser and others), other bit rates, and SLCAN over TCP
  with a real gateway.

### Changed

- A settings file with an adapter kind that this system does not know now
  loads with the Simulator and keeps the other settings (all systems).
- The release files are built by GitHub Actions from the release tag, with SHA-256 checksums (`SHA256SUMS.txt`) and a build provenance attestation.

## 0.6.0 (2026-11-26)

### New

- **Extended (29-bit) IDs in every view:** the identity of a frame is its
  number and its format, so a standard and an extended frame with the same
  number are two rows in Messages, two Trace rows in fixed mode, and two
  signals for the Graph, user signals and Find signal. A standard ID shows
  as 3 hex digits, an extended ID as 8 (Trace, Messages, Graph, transmit
  list, CLI output). An ID field reads hex: above 7FF, 8 digits or a
  trailing `x` (`123x`) is extended; more than 29 bits is an error.
- **Trace filter:** the COB-ID range takes extended IDs (all standard IDs
  sort before all extended IDs), and a new **Frame format** filter shows
  all frames, standard only or extended only.
- **Transmit list:** extended entries from the ID text or the Ext box;
  **On receive** waits for the typed ID in its own format.
- **Simulator: extended-ID demo frames** (Settings, Connection, off by
  default): the simulator also sends `0CF00400` every 50 ms, `18FEF100`
  every 100 ms and `18FEEE00` every second, with changing data.
- **CLI:** `send` and `monitor --id` read the same ID forms; `send 0x800`
  now sends an extended frame (before: an error). `monitor --id` keeps the
  two formats apart.
- **J1939 decoder (receive only):** 29-bit frames are decoded as J1939 by
  default (Settings, Connection: **Extended IDs are** J1939 or Raw frames).
  The Trace shows type `J1939`, the source address as the node, and a text
  with the PGN, its name for the common groups, the priority and the
  destination; the transport protocol (TP.CM / TP.DT, BAM and RTS/CTS) is
  followed per source and destination, and the last packet shows the
  reassembled message. Address claim NAME, Request, Acknowledgement and
  DM1 / DM2 faults are decoded. New Trace filters **PGN** and **Source
  address**; Messages shows `PGN n NAME  SA n` per ID. Nothing is sent:
  no address claim, no request, no CTS.
- **J1939 tab** (View menu): the parameter groups by PGN and source
  address (with a hex dump and the DM1 / DM2 faults of the selected row),
  the addresses with their claimed NAME, the active faults (a fault that
  is no longer reported stays dimmed until Clear), the transport counters
  and `Export CSV...`.
- **User and Graph signals by PGN:** Define signal has **Match the PGN
  (any source address)** with an optional source address; a DBC file with
  J1939 messages offers **Match by PGN (J1939)** on import (a message with
  source address 254 matches any address).
- **Simulator:** the extended-ID demo is a small J1939 node: EEC1, CCVS and
  ET1 from address 0, ET1 from address 33, an address claim at the start
  and a DM1 with two faults by BAM every second.
- **CLI:** `monitor` adds a `j1939` field (`pgn`, `name`, `priority`, `sa`,
  `da`) to each J1939 frame and has the class `j1939`; `--ext-raw` decodes
  29-bit frames as raw frames. New `j1939 decode-id <id>` (no bus).
- **Update notice:** at start (at most once a day) and on **Help > Check
  for updates...**, the app asks GitHub for the latest release: one HTTPS
  GET of `https://api.github.com/repos/MechAkh/CANoxide/releases/latest`
  with the headers `User-Agent: CANoxide/<version>` and
  `Accept: application/vnd.github+json`, through the system proxy settings.
  Nothing else is sent (no ID, no settings, no machine or user name), no
  cookie is kept and no redirect is followed. A newer release shows an
  **Update x.y.z** button in the menu bar; it opens a window with the two
  versions, the release name and date, **Open the release page** (in your
  browser), **Skip this version** and **Close**. Nothing is downloaded or
  run. Turn the check at start off in Settings, Updates: **Check for
  updates at start**. A failed check at start says nothing; the CLI never
  checks.

### Changed

- Buffer sizes: the Graph buffer has the same choices as the Trace buffer (10 000 to 1 000 000); the default of both is 500 000 (before: Trace 100 000 frames, Graph 20 000 points per signal). A stored setting keeps its value.

### Fixed

- Graph: with Follow off, the points older than the time window were not drawn after a drag or zoom back; they are drawn as long as they are in the buffer (Settings: Buffer size).

- The transmit list **On receive** trigger lost the extended format of its
  ID when an entry was edited, and took a standard ID above 7FF as
  extended only by its value.
- Find signal with a typed ID searched the standard and the extended frame
  of that number together.
- A raw Graph signal of an extended frame was named and listed like the
  standard frame of the same number.
- `canoxide-cli send` printed an extended ID with 3 digits; the bus status
  line of a failed send did the same.
- Old `txlist.json` files without the `extended` fields load as standard
  entries.

## 0.5.2 (2026-11-26)

### Fixed

- **Toolbar rows at some panel widths:** a combo box, a status pill or the
  Trace counters that do not fit in the rest of a toolbar row go to the next
  row. Before, at some widths the Trace counters were drawn over the Clear,
  Save, New tab and Filters buttons, and a combo box (for example `Type` and
  `Transfer` in the Manual SDO row) ran past the end of its row, under the
  next button or out of the panel. A wide panel looks as before.
- **Connection bar and status bar at a small window width:** the
  connection state and the bus load keep their place at the right end of
  the connection bar, and the adapter controls go on to a second row when
  they do not fit; before, the state and the Load meter were drawn over
  Scan nodes. In the status bar the message is cut with an ellipsis (the
  full text is shown on hover) before the Trace fill and the data folder;
  before, a long message was drawn over them.

## 0.5.1 (2026-11-25)

### Fixed

- **Dashboard widget layout:** each widget card is laid out top down in
  its own rectangle. In 0.5.0 the value text showed one character per line,
  the title and the Edit / Remove buttons were outside the card frame, a
  bar was far below its title and the cards had different heights.

### New

- **Dashboard canvas:** drag the title row of a widget to move it, the
  corner grip to resize it (120 x 90 to 800 x 600 points). Place and size
  snap to a 10-point grid, shown during the drag, and are saved in
  `dashboard.json`. The last moved, resized or added card is on top. The
  value text, the bar, the dial and the lamp scale with the card. **Arrange**
  places the widgets in rows that fit the visible width. A new widget goes
  to the first free place. A `dashboard.json` of 0.5.0 loads with its
  widgets arranged.
- **Messages view, Shift + click:** extends the bit selection from its
  first bit to the clicked bit, or to whole bytes on a `Byte n` label. The
  user signals with bits in the selection are marked in the value list.
- **Messages view, bit view position:** bottom (as before), left, right or
  top of the table, saved in the settings.
- **Messages view, to Graph and to Dashboard:** two buttons on each user
  signal and mapped PDO signal of the bit view (and on a Find signal
  candidate that is a defined signal). A signal that the Graph already
  shows is not added twice.

## 0.5.0 (2026-11-25)

### New

- **Emergencies view:** a history of the received EMCY messages with the
  error code as text, and the error history of a node (object 0x1003).
- **EDS check:** reads every object of a node and reports the differences
  from its EDS; `canoxide-cli check` gives the same as JSON or JUnit XML.
- **Store and restore parameters** (objects 0x1010 and 0x1011) in the
  Network view and in the command-line tool.
- `THIRD-PARTY-NOTICES.txt` with the licences of the Rust crates and fonts
  in the program.
- **PEAK and Vector trace files:** log replay reads PEAK `.trc` files
  (versions 1.0 to 2.1, `$COLUMNS` included) and Vector `.asc` files (hex
  or decimal base, absolute or relative time). Records that are no classic
  CAN frame (CAN FD, error frames, events) are skipped and counted. The
  format is found from the content. **Save trace...** writes CSV, `.trc`
  version 1.1 or `.asc`.
- **Import DBC:** the messages and signals of a DBC file become user
  signals (Messages view and File menu). Add them, or replace all signals
  of the imported IDs. Multiplexed signals are skipped and counted.
  `canoxide-cli dbc info` shows what an import gives.
- **PDO check:** the PDO editor lists errors and warnings while you edit
  (length over 64 bits, an object that is not in the EDS or not mappable,
  a reserved or duplicate COB-ID, a reserved transmission type). With an
  error, Apply asks before it writes. `canoxide-cli pdo set` and `pdo map`
  stop with exit code 2 (kind `pdo_check`) unless `--force` is given.
- **Program download (CiA 302-3):** a wizard (File menu and Network view)
  stops the program (0x1F51), optionally clears it, downloads a file to
  0x1F50, waits for the flash (0x1F57), checks its error code, starts the
  program, waits for the boot-up and reads the program identification
  (0x1F56) before and after. Each step is optional and reported, with the
  progress in bytes and Cancel; a failed step stops the sequence.
  `canoxide-cli program info` and `program download` (which needs `--yes`)
  do the same. The simulator has the program objects.
- **Drive (CiA 402) panel:** polls the statusword and the actual values,
  shows the state and the status bits, sends the state machine commands
  that the state allows and writes the mode. Enable operation and the
  target writes are locked until the drive is confirmed safe to move;
  Quick stop and Disable voltage are always enabled while connected.
  `canoxide-cli drive status` and `drive command` (`enable` needs `--yes`).
  The simulator has a CiA 402 axis.
- **Dashboard:** large values, bars, dials and lamps of the Graph signals,
  with warning and alarm thresholds and dimmed stale values. Saved in the
  data folder.
- **SLCAN adapters** (Lawicel ASCII protocol: CANable / candleLight slcan
  firmware, Lawicel CANUSB, USBtin, network gateways). GUI: "SLCAN
  (serial)" with the COM port list and "SLCAN (TCP)" with a host:port
  field. CLI: `--adapter slcan --channel COM5` or `--channel host:port`.
  Opening sends no CAN frame; a lost connection is reported once. Not
  tested on hardware.
- **Kvaser adapter** through CANlib (`canlib32.dll`, loaded at run time).
  GUI: a "Kvaser" entry with the channel list; virtual channels work.
  CLI: `--adapter kvaser --channel <number>`. Every driver call has a
  time-out. Not tested on hardware.

### Changed

- The **Save CSV...** button of the trace is now **Save trace...**.

## 0.4.0 (2026-11-20)

### New

- **ifm CANfox adapter** through the Sontheim MT-API. The driver's
  `SIECA164.DLL` is loaded at run time. GUI: a "CANfox" entry in the adapter
  picker with the net list. CLI: `--adapter canfox`, `--channel <net>`.
- Every CANfox driver call has a time-out, so a driver that hangs cannot
  freeze the program.
- Opening a CANfox net sends nothing and never forces the bitrate of a net
  that another program owns.

### Fixed

- A receive error that lasts is reported once, not on every poll.

## 0.3.3 (2026-11-20)

### New

- Network: "Add as device" on each scan result.
- Messages, bit view: a bit that changes is filled and then fades, and so
  is the Hex cell of its byte.
- Help > Copy display diagnostics.

### Fixed

- Cut-off letters on PCs with two graphics chips: the window is drawn on
  the low-power graphics chip; OpenGL remains as the fallback.
- Object dictionary: the Read / Write column always shows both buttons.

## 0.3.2 (2026-11-19)

- Messages: Hex / Decimal switch for the data bytes; a labelled Close
  button on the bit view.

## 0.3.1 (2026-11-19)

- Object dictionary: adjustable columns. Bit view: a close button.
- Graph: Follow goes off on a click, drag or scroll in the plot; zoom
  buttons.
- Trace: one tooltip on the Decoded cell. Messages: a Decoded column.
- The window restores its maximised state, size and position.

## 0.3.0 (2026-11-19)

- Messages view with the data-change display, Scan nodes button, RPDO
  signals in the Graph.
- Log replay of CANoxide CSV and candump logs, in the GUI and the CLI.
- Signal analysis: user signals, similar bits, Find signal, history.
- App icon and Windows installer.
