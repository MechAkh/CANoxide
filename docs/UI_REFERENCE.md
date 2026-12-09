# CANoxide user interface reference

This page describes the user interface of CANoxide in its current
development state after 0.7.0. It was the section "User interface" of the
README.

The window has a menu bar, a connection bar (adapter, channel, bitrate,
listen-only, Connect, **Scan nodes**, bus state and load) and a status bar.
While anything sends by itself (Master heartbeat, Auto start, a periodic
or on-receive entry of the transmit list), the status bar shows an **Auto
TX** item in the warning colour, for example `Auto TX: heartbeat 0x701 ·
2 periodic · auto start 16`; the hover text lists the entries. A node
warning item (for example `Node 16: pre-operational`, with `+2` when there
are more) shows node state changes, boot-ups and heartbeats lost or back;
the hover text lists them, and a click acknowledges all. Connect and
Disconnect clear the warnings.
**Scan nodes** starts the node scan of the Network view and opens that
view; while the scan runs, the bar shows its progress and a **Cancel scan**
button. The views are dock tabs; open and close them from the **View**
menu:

- **Devices** and **EDS library**: the named devices and the EDS/DCF files.
- **Object dictionary**: the object tree of the active device, read and
  write by SDO, the manual SDO box, upload and download of large objects.
  - **Manual SDO box.** A new Index or Sub of an object of the EDS sets the
    **Type** box to the type of the object; a type picked by hand stays
    until the next change. The object name is shown beside the fields (a
    long name is cut; the full name is on the hover text). Enter in Value
    writes (with the same checks and question as **Write**); Enter in Index
    or Sub reads. The **Recent** menu lists the last 10 different writes of
    the box in this run (newest first, not saved), as
    `0x2001:00 = 12000 (UNSIGNED16)`. A click on the text fills the fields
    and sends nothing; the send icon fills the fields and writes (with the
    question when it is on). A write that the device aborted is listed too.
  - **Value column.** It shows the newest value of an object from a PDO of
    the active device (mapping from the EDS or from PDOs read from the
    node) with a
    small "PDO" tag; the hover text names the PDO and the age. An SDO read
    or write replaces it until a newer PDO frame comes.
  - **Read all objects** (toolbar): reads every readable object of the
    device once by SDO, one after the other, with progress and Cancel. It
    asks first ("Read N objects from node X?") and never writes.
    Write-only and DOMAIN objects are left out.
  - **Scaling and bits...** (toolbar, for the selected object, or a
    right-click on a name): a factor, an offset, a unit and a name per bit
    of the object (8, 16, 24 or 32 bit rows by the type). They are saved in
    a notes file beside the EDS in the library (`MyDevice.eds` ->
    `MyDevice.notes.json`). A value then shows as `0x82 = ready | fault`
    (the names of the set bits; `bit 3` for a set bit without a name) or as
    `12.029 V` (raw x factor + offset); bit names win over scaling. The raw
    value is on the hover text. This applies in the Object dictionary, in
    the decoded PDO texts of the Trace and Messages views, and in the
    mapped values of the Messages bit view. **Add to graph** beside a named
    bit adds it to the Graph as a 1-bit raw signal of the PDO frame; for an
    object in no known PDO the button is disabled and its hover text says
    "not in a PDO". A new PDO or SDO-poll signal without a scale, offset and
    unit of its own takes them from the notes; saved signals do not change.
    A notes file that cannot be read gives one
    warning and is ignored; Save in the dialog replaces it and keeps the
    old file as `.notes.json.bad`. Removing an EDS from the library removes
    its notes file.
  - The error register 0x1001 shows its bits by name, for example
    `0x03 = generic | current`, also without a notes file.
- **Network**: NMT for one node or all, SYNC, node scan, heartbeat, and an
  overview of the nodes heard on the bus. The **Parameters** group stores
  the parameters of the node (0x1010, "save") or restores its defaults
  (0x1011, "load", always asks first; the defaults are active after a
  reset node or a power cycle).
  - **Master heartbeat** row (off by default): **Produce**, **Node-ID**
    (1..127), **Period** (10 to 60000 ms) and **State** (Operational,
    Pre-operational or Stopped). While connected, CANoxide sends the
    heartbeat `0x700 + node-ID` with that state byte every period, the
    first frame at once. No boot-up frame is sent. When a heartbeat or
    boot-up with the same COB-ID is received (a device uses this node-ID),
    the master heartbeat stops and an error text says so.
  - **Auto start nodes** field (off by default; node-IDs 1..127, separated
    by commas) and the **Auto start** column of the node table: such a node
    gets NMT Start when its boot-up or pre-operational heartbeat is
    received. At most one Start per node in 2 s; after 5 Starts in 60 s
    without an operational heartbeat, the Auto start of that node stops
    until the next Connect. Each Start is in the trace and in the status
    line. Never to all nodes.
  - Master heartbeat and Auto start are disabled in listen-only mode and in
    a log replay, and stop at disconnect.
  - **Lost** state in the node table: a node that has sent heartbeats and
    sends none for 3 heartbeat periods (at least 2 s) shows "Lost" in the
    warning colour, with the time since its last heartbeat. The next
    heartbeat ends it. Nothing is sent.
- **Emergencies**: every EMCY received, newest first: time, node and
  device name, code with its CiA 301 text, error register with its bits,
  manufacturer bytes. Node filter, **Clear**, **Export CSV...**. **Read
  error history (0x1003)** lists the error field of the node; **Clear error
  history** writes 0 to 0x1003:00. On the simulator, **Raise EMCY** and
  **Reset EMCY** make the simulated node send one.
- **Trace 1..4**: up to four trace tabs on one shared buffer, each with its
  own filter, display mode and pause; **Save trace...** writes CSV, PEAK
  `.trc` (version 1.1) or Vector `.asc`. With **Autoscroll** on,
  the view follows the newest frame; scroll up (wheel, Page Up, Home) and
  it stops; scroll back to the end (or End) and it follows again. With
  Autoscroll off, the visible rows stay in place while new frames arrive.
- **Messages**: one row per COB-ID with count, cycle time, DLC, the data
  bytes and the age. A byte that changed is tinted blue (value up) or red
  (value down) and fades out (fade time in Settings); **Mute noisy bytes**
  hides the tint of bytes that change on almost every frame. Select a row
  to see its bits (how often each bit toggles), the mapped PDO signals and
  their values; select bits and click **Add to Graph** to plot them as raw
  bits. Drag over bits, click a bit or a byte label; **Shift + click**
  extends the selection from its first bit to the clicked bit, or to whole
  bytes on a `Byte n` label. A user signal with bits in the selection is
  marked in the value list. Each user signal and mapped PDO signal there has
  two buttons: add it to the Graph (not twice) or to the Dashboard. The bit
  view is shown below the table (default), left, right or above it (the
  buttons next to **Close**; saved in the settings). Statistics reset for
  one row or for all. Signal analysis, see below.
  - **Filter terms.** The filter text is split at spaces and a row must
    match each term. `=701` shows only that COB-ID, `700-77F` a range (hex,
    both ends included; 29-bit IDs too); other terms are a part of the
    COB-ID, type or node text. A term that looks like `=` or a range but is not valid matches
    nothing and is shown in red.
  - **Type** box: show only the rows of one message type (TPDO,
    Heartbeat, SDO req and so on); it works together with the filter text.
  - **Stale rows.** A row whose newest frame is older than 5 cycle times
    (at least 2 s) is dimmed and its Age is in the warning colour. A row
    with one frame is never stale. Nothing is stale while not connected or
    while a replay is paused.
  - After a node scan, the rows of the scan requests (0x601 to 0x67F) to
    nodes that did not answer are removed when they hold nothing but the
    scan's own frame. The Trace keeps every frame.
- **Graph**: plot PDO signals (TPDOs and RPDOs of the device), SDO-polled
  values or raw frame bits; export as CSV. SDO polling runs only while you
  start it. The **Add signal** window can be moved, so that the plot stays
  visible.
  - **Events** toggle (off by default, saved): each event in view (node
    state changes, heartbeat lost and back, NMT commands, SDO writes,
    EMCYs, Connect and Disconnect) is a thin line with a short label
    (`SDO 2001=12000`, `NMT start 16`, `16 pre-op`); the full text is on
    the hover text. With more than 200 events in view the labels are left
    out. The markers do not change the scaling. The event list keeps the
    newest 10 000 events; **Clear** in the Trace clears it too. It is not
    saved.
  - **Cursors** toggle: a click in the plot places cursor A, the next click
    B, then the nearer one; a drag moves the nearer one. A line under the
    plot shows both times and Δt; the signal table shows the values at A
    and B (the newest point at or before the cursor) and B − A. In Follow
    mode the cursors keep their time.
  - **Stale signals.** In the signal table the Last value of a signal with
    no new value for 5 sample periods (at least 2 s) is dimmed; the hover
    text says how long (for example "no new value for 17 min").
- **PDO configuration**: read the PDOs of a node, edit, enable or disable
  them, save and load them from the library. Under the editor, the **PDO
  check** lists errors and warnings while you edit: more than 64 bits, an
  object that is not in the EDS, not mappable or of another length, the
  wrong access for the PDO direction, a COB-ID in a restricted range of
  CiA 301 or used by another PDO, a reserved transmission type. With an
  error, **Apply**
  asks first and **Write anyway** writes it.
- **Transmit list**: saved raw frames, sent once, periodically or on
  reception of a COB-ID. The **On connect** column (off by default): a
  periodic or on-receive entry with it starts at each Connect, as if Start
  was pressed. Disconnect stops it. It does not start in listen-only mode
  or in a log replay.
- **Extended (29-bit) IDs** everywhere a raw ID is shown or typed: Trace,
  Messages, Graph, user signals, Find signal, the transmit list, the files
  and the CLI. A standard ID shows as 3 hex digits (`123`), an extended ID
  as 8 (`00000123`, `18FEF100`); a standard and an extended frame with the
  same number are two different messages. Type an ID in hex: a value above
  7FF, 8 digits or a trailing `x` (`123x`) is extended. The Trace filter
  has an extended range and a frame format filter (all, standard only,
  extended only). Setting **Simulator: extended-ID demo frames** makes the
  simulator also act as a small J1939 node. Extended frames get no
  CANopen meaning.
- **J1939** (receive only; Settings, Connection: **Extended IDs are**
  J1939, the default, or Raw frames, type `Ext`): a 29-bit frame is
  decoded as SAE J1939: type `J1939`, the source address as the node, the
  PGN with its name for the common groups (65280-65535: `PropB`), the
  priority and the destination. The transport protocol (TP.CM / TP.DT,
  BAM and RTS/CTS, timeouts 750 / 1250 ms) is followed per source and
  destination; the last packet shows the reassembled message. Address
  claim NAME, Request, Acknowledgement and DM1 / DM2 faults are decoded.
  The Trace filters **PGN** and **Source address**; Messages shows
  `PGN n NAME  SA n`. The **J1939** tab lists the parameter groups by PGN
  and source address (select a row for a hex dump and the faults), the
  addresses with their claimed NAME and the active DM1 faults (a fault
  no longer reported stays dimmed until **Clear**), with the transport
  counters and **Export CSV...**. A user signal or a DBC message can match
  by its PGN from any source address (or one). Nothing is sent.
- **LSS**: switch state, inquire, fastscan, configure node-ID and bit
  timing.
- **DCF save / restore**: save a node to a DCF, compare a DCF with a node,
  dry run and restore.
- **EDS check**: read each entry of the active device's EDS (on the
  simulator without a device: its built-in EDS) from the node and compare:
  ok, missing, write-only ok, access, size, value, abort, time-out. Options
  (skip DOMAIN, index range, stop after time-outs), a progress bar with
  Cancel, the summary line and the result table (**show ok entries**),
  **Export CSV...** and **Export JUnit XML...**. Nothing is written.
- **Program download** (File menu, and **Program download...** in the
  Network view): node, program number and file (size and SHA-256), the
  steps to run, then **Download program** (it asks first). The step list
  shows the progress in bytes, with Cancel; a failed step stops the
  sequence. See docs/CLI.md for the steps.
- **Drive (CiA 402)** (View menu, closed by default): polls 0x6041, 0x6061,
  0x6064, 0x606C, 0x6077 and 0x603F (an object that the drive does not
  have shows n/a). State chips, status bits, the commands that the state
  allows, the mode (0x6060). **Quick stop** and **Disable voltage** are
  always enabled while connected. **Enable operation** and the target
  writes (0x60FF, 0x607A, 0x6071) are in the **Motion (danger)** group,
  locked until "I have checked that the drive can move safely" is ticked;
  the tick is not saved and is cleared on disconnect and on a node change.
  In listen-only mode every command is disabled.
- **Dashboard** (View menu, closed by default): **Add signal...** adds a
  widget (Value, Bar, Dial or Lamp) with a title, min / max, decimals,
  warning and alarm thresholds and a size (Small, Medium, Large). It shares
  its signals with the Graph, so a signal is polled once. A value older
  than 5 poll periods (at least 2 s) is dimmed and shows its age. The
  widgets are cards on a canvas: drag the title row to move a card, the
  corner grip to resize it (120 x 90 to 800 x 600 points); both snap to a
  10-point grid. Cards may overlap; the last moved, resized or added one is
  on top. The value text and the bar, dial or lamp scale with the card.
  **Arrange** places the widgets in rows that fit the visible width. The
  places and sizes are saved in `dashboard.json`.

**Log replay.** Choose **Log file (replay)** as the adapter and pick a
CANoxide trace CSV, a candump log (`(1700000000.123456) can0 181#0102`), a
PEAK `.trc` file (versions 1.0 to 2.1, with `$COLUMNS`) or a Vector `.asc`
file (hex or decimal base, absolute or relative time). The format is found
from the content of the file, not from its name. Records that are no
classic CAN frame (CAN FD frames, error frames, status and event lines)
are skipped; the status bar gives their count. Continuous logging stays
CSV. Connect loads the log (a log with bad lines asks first) and shows the
transport bar: play / pause, step, speed (0.25x to 16x or as fast as
possible), loop and a time scrubber. Every view works on the replayed
frames as on a live bus; nothing is sent. `canoxide-cli --adapter replay
--file <log>` does the same for scripts (see docs/CLI.md).

**Signal analysis** (Messages view, Graph, **Find signal** tab):

- **Define signal.** Drag over bits in the bit grid (also across byte
  borders; **LE** or **BE** sets the byte order of the selection) and click
  **Define signal...**: name, start bit, length, byte order, unsigned /
  signed / float32, factor, offset, unit and colour. User signals are kept
  per COB-ID in `user_signals.json`; they show as outlines and names in the
  grid, in the value list beside it (edit, delete), in the decoded text of
  the trace and as the **User signal** source of the Graph. They may overlap
  the PDO-mapped signals.
- **Import DBC...** (Messages toolbar and File menu): the messages and
  signals of a DBC file become user signals. A dialog shows what the file
  gives and what is skipped (multiplexed signals, float64, IDs that are not
  CAN IDs); **Add** keeps the existing signals, **Replace all signals of
  these IDs** first removes the user signals of the imported IDs. The DBC
  start bit is used as it is (Intel: the least significant bit; Motorola:
  the most significant bit in the DBC bit numbering). The file is read as
  UTF-8, else as Windows-1252.
- **Find similar bits.** Select one bit (or use a 1-bit user signal) and
  rank every bit of the trace buffer, or of the loaded log up to the replay
  cursor, by how often it equals the reference (match) or its inverse
  (inverted match). Bits that never toggled are left out; click a row to
  select that bit. The search runs in the background and can be cancelled.
- **Find signal** (View menu): start with every bit field of the chosen
  sizes (default: single bits and byte-aligned 8, 16 and 32 bit fields,
  optionally only some COB-IDs), then keep the fields whose newest value
  (live or at the replay cursor) passes each step: = != > < between, or
  increased / decreased / changed / unchanged since the last step. **Undo
  step**, **Reset**, and **Define signal...** for a candidate. The start
  set is capped at 200 000 fields (a note says so).
- **Sparklines** of the last 10 s (Settings: Messages: sparkline time)
  beside each user signal and each mapped PDO signal in the Messages
  detail.
- **History** of the selected COB-ID under the bit grid: newest frame
  first, time, Δt, data and one column per signal, with a filter (signal,
  = != > <, value) and **Export CSV...** of the filtered rows.
- **Graph > Export range**: a CSV of a time range (from / to, default the
  visible range) with a `time_s` column and one column per signal; a cell
  is empty when that signal has no sample at that time.

**Docking.** Drag a tab to move or split it, so that several views are
visible at once. The first start picks layout A (window narrower than
1600 px) or layout B (wider, Network on the right); **View > Reset
layout** restores it. The layout is saved in `layout.json`; a broken file
gives the default layout with a note.

**Themes.** Dark, Light, or System (follows Windows); the button at the
right of the menu bar cycles them. Both themes meet the WCAG AA contrast
for text.

**Settings** (menu **Settings**): appearance (theme, UI scale, font size,
row density, zebra stripes, reduced colour), connection defaults, SDO,
LSS, scan, trace, graph and safety options (for example the confirmation
before a write); the Data folder page shows where the data is kept.
Changes apply on **Save**; **Cancel** keeps the saved values.

- **Safety > Confirm before SDO write**: the question of an SDO write
  ("Write object") has a **Do not ask again** check box. Ticked and
  confirmed, it turns this setting off; tick the setting again to get the
  question back. Danger questions never have the check box.
- **Data folder > Allow more than one window** (off by default): off, a
  second start with this data folder shows the open window; on, it opens a
  second window (for a second adapter). It is used at the next start.

**Start of the program.** There is one window per data folder. A second
start of CANoxide with the same data folder brings the open window to the
front and exits (Windows; if the window is not found, it shows "CANoxide
is already running"). On Linux the second start shows "CANoxide is already
running" and exits. **Allow more than one window** (see above) turns this
off; the switch `--new-instance` turns it off for one start, for two
adapters in two windows.
