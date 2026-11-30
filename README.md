<div align="center">

<img src="assets/icon/canoxide_128.png" width="96" alt="CANoxide icon">

<h1>CANoxide</h1>

A small, free Windows tool to test, configure and debug CANopen devices on a bench.

[![Latest release](https://img.shields.io/github/v/release/MechAkh/CANoxide)](https://github.com/MechAkh/CANoxide/releases/latest)
![Downloads](https://img.shields.io/github/downloads/MechAkh/CANoxide/total)
[![CI](https://github.com/MechAkh/CANoxide/actions/workflows/ci.yml/badge.svg)](https://github.com/MechAkh/CANoxide/actions/workflows/ci.yml)
![Licence](https://img.shields.io/github/license/MechAkh/CANoxide)
![Platform](https://img.shields.io/badge/platform-Windows%2010%20%2F%2011%20x64-blue)

**[Download](https://github.com/MechAkh/CANoxide/releases/latest)** ·
**[Wiki](https://github.com/MechAkh/CANoxide/wiki)** ·
**[Command line](docs/CLI.md)** ·
**[Changelog](CHANGELOG.md)**

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screens/main_dark.png">
  <img alt="CANoxide main window" src="docs/screens/main_light.png" width="100%">
</picture>

<table>
  <tr>
    <td width="33%" align="center">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/screens/trace_dark.png">
        <img alt="CANoxide trace view" src="docs/screens/trace_light.png">
      </picture>
      <br><b>Trace and messages</b>
    </td>
    <td width="33%" align="center">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/screens/graph_dark.png">
        <img alt="CANoxide graph view" src="docs/screens/graph_light.png">
      </picture>
      <br><b>Graph</b>
    </td>
    <td width="33%" align="center">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/screens/dashboard_dark.png">
        <img alt="CANoxide dashboard" src="docs/screens/dashboard_light.png">
      </picture>
      <br><b>Dashboard</b>
    </td>
  </tr>
  <tr>
    <td width="33%" align="center">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/screens/j1939_dark.png">
        <img alt="CANoxide J1939 tab" src="docs/screens/j1939_light.png">
      </picture>
      <br><b>J1939</b>
    </td>
    <td width="33%" align="center">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/screens/pdo_dark.png">
        <img alt="CANoxide PDO configuration" src="docs/screens/pdo_light.png">
      </picture>
      <br><b>PDO configuration</b>
    </td>
    <td width="33%" align="center">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/screens/drive_dark.png">
        <img alt="CANoxide drive view (CiA 402)" src="docs/screens/drive_light.png">
      </picture>
      <br><b>Drive (CiA 402)</b>
    </td>
  </tr>
</table>

CANoxide is a small, free Windows tool to test, configure and debug
CANopen devices on a bench. It works with a PEAK PCAN-USB adapter, an ifm
CANfox, a Kvaser interface, an SLCAN device (CANable, CANUSB, USBtin, or a
gateway over TCP), or with no hardware at all through a built-in simulated
node. The Kvaser and SLCAN adapters are not tested on hardware yet.

- **GUI** (`CANoxide.exe`): one portable exe of about 9 MB, or a standard
  Windows installer.
- **Command line** (`canoxide-cli.exe`): the same functions with JSON
  output, made for scripts and AI agents.

It is an independent open-source project, written in Rust with `egui`. It
is not affiliated with any commercial CANopen tool.

## Quick start

No hardware is needed.

1. Download `CANoxide.exe` from the
   [latest release](https://github.com/MechAkh/CANoxide/releases/latest).
2. Copy it anywhere and run it. If Windows SmartScreen warns, click
   "More info" then "Run anyway".
3. In the connection bar, set **Adapter** to **Simulator**.
4. Click **Connect**.
5. Look at the **Trace** tab. The simulated node sends heartbeat and PDOs,
   so the trace shows live frames.

## Features

### Watch the bus

- **Live trace** that decodes NMT, SYNC, EMCY, heartbeat, SDO, PDO and LSS
  messages. With an EDS, SDO lines show object names and PDOs are split
  into their mapped signals.
- Switch the data view between hex, decimal and string; filter, pause, log
  to a file.
- Save as CSV, PEAK `.trc` or Vector `.asc`. Play back a log (CANoxide
  CSV, candump, PEAK `.trc`, Vector `.asc`) as if it were the bus.
- **Decode your own messages.** Define signals in the bit grid, or import
  them from a DBC file.
- **Follow its emergencies.** A history of every EMCY on the bus with the
  CiA 301 code text and the error register bits, and the error history
  0x1003 of a node (read and clear).

### Plot values

- Graph PDO signals, SDO-polled objects or raw frame bits over time.
- Show them on a **Dashboard** as large values, bars, dials and lamps with
  warning and alarm thresholds.

### Talk to a device

- Load its EDS or DCF file, then read and write its objects by SDO
  (expedited, segmented and block transfer) from a tree of the object
  dictionary. A manual SDO box works without an EDS.
- **Check a device against its EDS.** Read every entry of the EDS from the
  node and list what does not match: missing objects, wrong access, wrong
  size, constant values that differ. Read only; CSV and JUnit XML export.
- **Control the network.** NMT start / stop / reset, node scan, network
  overview, SYNC, heartbeat set-up, and a transmit list of raw frames
  (manual, periodic or on reception).
- **Keep a library.** Named devices (node ID plus EDS) and your EDS files.

### Configure and program a device

- Read and change its PDO configuration. A PDO check finds a mapping or a
  COB-ID that cannot work before it is written.
- Set its node-ID and bit rate by LSS. Save its configuration to a DCF,
  compare and restore it.
- Store its parameters (0x1010) or restore its defaults (0x1011).
- **Download a program** to a node by CiA 302-3 (objects 0x1F50, 0x1F51,
  0x1F56, 0x1F57): stop, optional clear, download, wait for the flash,
  start, wait for the boot-up, each step optional and reported.
- **Drive a CiA 402 axis.** Read its state and values, send the state
  machine commands, write the mode and the targets. The commands that can
  move the drive stay locked until you confirm that it can move safely.

### Read J1939 traffic

- 29-bit frames decoded as J1939: PGN, source address, transport protocol,
  address claim and DM1 faults, in the Trace and in a J1939 tab.
- Receive only.

### Try it without hardware

- The simulated node answers SDO, sends heartbeat and PDOs, reacts to NMT
  and LSS.

## Download

From the
[latest release](https://github.com/MechAkh/CANoxide/releases/latest),
Windows 10/11, 64 bit:

| File | Use |
|---|---|
| `CANoxide-x.y.z-setup.exe` | Installer with the usual setup wizard (Start menu entry, uninstaller, optional desktop shortcut and PATH entry for the command-line tool). |
| `CANoxide.exe` | Portable GUI: copy it anywhere and run it. |
| `canoxide-cli.exe` | Portable command-line tool. |

> [!NOTE]
> The files are not code signed, so Windows SmartScreen may warn on the
> first start ("More info" then "Run anyway").

## Supported adapters

| Adapter | Driver needed | State |
|---|---|---|
| PEAK PCAN-USB | PEAK driver with `PCANBasic.dll` (64 bit) | Tested on hardware (light use only) |
| ifm CANfox | Sontheim / ifm CANfox driver (`SIECA164.DLL`, 64 bit) | Tested on hardware (one unit only) |
| Kvaser | Kvaser drivers with CANlib (`canlib32.dll`) | Not tested on hardware yet |
| SLCAN (serial or TCP) | None | Not tested on hardware yet |
| Simulated node | None (built in) | Built in |
| Log file (replay) | None | Plays back a log file; nothing is sent |

<details>
<summary><b>PEAK driver</b></summary>

The PEAK adapter needs the PEAK driver with `PCANBasic.dll` (64 bit),
loaded at run time from `System32` or from the exe folder. Without it the
app still works (EDS browser, library, simulator) and the PEAK channel list
shows "driver not found". Channels: PCAN-USB 1..8.

</details>

<details>
<summary><b>CANfox driver</b></summary>

The CANfox adapter needs the Sontheim / ifm CANfox driver installed (the
64-bit `SIECA164.DLL` of the Sontheim MT-API). It is looked for in the
path of the environment variable `CANOXIDE_SIECA_DLL`, then by name (the
Windows search), then in `Sontheim\MT_Api` under Program Files (x86) and
Program Files. Without it the app still works and the CANfox net list shows
the error. A `channel` is a net number: a CANfox is net 105. The adapter
never forces the bitrate of a net that another program (for example
CoDeSys) owns; when the driver does not answer, it stops after about 3 s
and asks you to close CoDeSys and restart the PC. Tested so far, on
one CANfox at 500 kbit/s: the net list, reception and one SDO read. It
is not known whether a CANfox in listen-only mode still
acknowledges frames.

</details>

<details>
<summary><b>Kvaser driver</b> (not tested on hardware)</summary>

**Not tested on hardware: please report results** (an issue on GitHub).
The Kvaser adapter needs the Kvaser drivers with CANlib (`canlib32.dll`;
the 64-bit DLL has the same name), loaded at run time from `System32` or
from the exe folder. Without it the app still works and the channel list
shows "Kvaser driver not found: install the Kvaser drivers". A `channel`
is the CANlib channel number (0, 1, ...); the Kvaser virtual channels
work too. A channel is opened shared (not exclusive); listen only uses the
silent driver mode; the bus state comes from `canReadStatus`. As with the
CANfox, every driver call has a time-out of about 3 s. 20 and 800 kbit/s
have no predefined CANlib setting and are set from bit timing values
(16 and 10 time quanta per bit).

</details>

<details>
<summary><b>SLCAN adapters</b> (not tested on hardware)</summary>

**Not tested on hardware: please report results** (an issue on GitHub).
"SLCAN (serial)" talks the Lawicel ASCII protocol on a COM port (CANable
or candleLight with slcan firmware, Lawicel CANUSB, USBtin; 115200 8N1,
which a USB device ignores). "SLCAN (TCP)" talks the same protocol to a
network gateway at `host:port` (for example a VSCOM NET-CAN in ASCII mode).
No driver DLL is needed. Opening sends `C`, `V`, `S<n>` and `O` (or `L`
for listen only), never a CAN frame; a device that does not answer `V`
is refused. Received time stamps are ignored (the PC time is used).
A lost connection or a removed device is reported once and the bus shows
"Connection lost"; connect again after you fix it.

What is not known without hardware:

- whether each device answers `V` (a device that does not is refused);
- what a device that does not know `L` does (the CANable firmware has no
  listen-only command: it is expected to ignore `L`, so the channel stays
  closed and nothing is received; it is never opened with `O` instead);
- the 800 kbit/s code `S7` (the CANable firmware uses `S7` for 750
  kbit/s);
- the COM port settings and time-outs on a real port, the COM port list,
  and how a removed USB device is seen;
- the time-outs of a real TCP gateway, and whether it closes the
  connection when the CAN side has a fault;
- the error flags of `F` on a real bus.

</details>

## Comparison with CANopen Magic Professional

CANopen Magic is the established commercial tool in this field. The table
compares the features of CANoxide 0.6 with those of CANopen Magic
Professional, taken from the vendor's public product pages in November
2026. Check the vendor's pages for the current and complete list.
CANoxide is younger and has had far less use on real networks.

<details>
<summary><b>Show the feature table</b></summary>

| Feature | CANopen Magic Pro | CANoxide 0.6 |
|---|---|---|
| Price and licence | Commercial licence | Free, MIT, open source |
| EDS / DCF import, object dictionary browser | Yes | Yes |
| SDO read / write, expedited and segmented | Yes | Yes |
| SDO block transfer | Yes | Yes |
| SDO data to / from a file | Yes | Yes |
| Trace with CANopen decoding and filters | Yes | Yes |
| Several trace windows | Yes | Yes (up to 4 tabs) |
| Continuous logging to a file | Yes | Yes (CSV) |
| Log playback | Yes | Yes (CANoxide CSV, candump, PEAK `.trc` 1.0 to 2.1, Vector `.asc`) |
| Save a trace as PEAK `.trc` or Vector `.asc` | not stated | Yes (`.trc` 1.1, `.asc`) |
| DBC import (signals of non-CANopen messages) | not stated | Yes (no multiplexed signals) |
| Check of a PDO configuration before the write | not stated | Yes (length, EDS, COB-ID, transmission type) |
| PDO decoding from the device's real configuration | Yes | Yes |
| PDO configuration window (read, edit, write) | Yes | Yes |
| Graphical display of process data over time | Yes | Yes |
| Process data gauges and instrument panels | Yes | Yes (Dashboard: value, bar, dial, lamp) |
| Network overview (state, identity, last emergency) | Yes | Yes |
| Emergency history | not stated | Yes (EMCY list with code texts, 0x1003 read and clear) |
| Check of a node against its EDS | not stated | Yes (read only, CSV and JUnit XML) |
| Store and restore parameters (0x1010, 0x1011) | not stated | Yes |
| Program download (CiA 302-3) as a guided function | not stated | Yes (tested on the simulator only) |
| CiA 402 drive panel | not stated | Yes (over SDO; tested on the simulator only) |
| NMT, node scan, heartbeat set-up | Yes | Yes |
| Bus load display | Yes | Yes |
| Transmit list (manual, periodic, on reception) | Yes | Yes (no keyboard triggers) |
| LSS master, including Fastscan | Yes | Yes |
| DCF save and restore of a node configuration | Yes | Yes, with compare and dry run |
| Dockable, movable windows | Yes | Yes |
| Dark and light themes | not stated | Yes |
| Command-line tool with JSON output for scripts and AI agents | Command-line options | Yes (`canoxide-cli`) |
| Built-in simulated node | Ultimate edition (full node simulation) | One simple node |
| Scripting inside the tool | Ultimate edition (Python) | No (use the command-line tool) |
| CAN FD / CANopen FD | Yes | No |
| CiA 447 and other application profiles | Yes | No |
| Error frame display | Yes | No |
| CAN interfaces | PEAK, Kvaser and others | PEAK PCAN-USB, ifm CANfox; Kvaser and SLCAN (not tested on hardware) |
| Portable single exe | No (installer) | Yes, plus an installer |
| Vendor support, long field history | Yes | No |

</details>

## Documentation

- [Wiki](https://github.com/MechAkh/CANoxide/wiki): step-by-step guides.
- [docs/UI_REFERENCE.md](docs/UI_REFERENCE.md): every view, button and
  setting of the GUI.
- [docs/CLI.md](docs/CLI.md): the command-line tool, its safety model and
  worked examples.
- [docs/UI_DESIGN.md](docs/UI_DESIGN.md): the design rules of the GUI.
- [CHANGELOG.md](CHANGELOG.md): the changes of each release.
- [SECURITY.md](SECURITY.md): how to report a security problem.

## Command line

`canoxide-cli.exe` is a command-line CANopen master for scripts and AI
agents, on the same library: scan, node info, SDO read/write (block
transfer included), OD dump, NMT, SYNC, raw frames, a bounded bus monitor,
PDO read/enable/set/map, heartbeat, value watch, LSS, DCF
save/restore/compare, the EDS check (`check`, JUnit XML for CI), the
error history (`emcy history`, `emcy clear`), `store` and
`restore-defaults`, `dbc info`, the program download of CiA 302-3
(`program info`, `program download`), a CiA 402 drive (`drive status`,
`drive command`), and a `shell` that keeps one session open.
`program download` and `drive command enable` send nothing without `--yes`.
`pdo set` and `pdo map` run the PDO check first and stop on an error
unless `--force` is given. Output is
JSON (JSON Lines for `monitor`, `watch` and `shell`); `--text` gives
tables. The simulator is the default adapter, and `--listen-only` refuses
every command that transmits.

```
canoxide-cli --adapter pcan --listen-only monitor --duration 10
```

Exit codes: 0 ok, 1 device/protocol error, 2 usage error, 3 adapter error.
See [docs/CLI.md](docs/CLI.md) for the safety model and worked examples.

## Safety

Nothing is sent unless you press a button or give a command. Connect only
opens the channel. "Listen only" opens the PCAN channel (or the CANfox
net, with the silent flag of the Sontheim driver; the Kvaser channel in
the silent driver mode; the SLCAN channel with `L`) in listen-only
mode and disables every send control. The node scan sends one SDO request
at a time.

> [!WARNING]
> LSS and DCF restore change a device: a new node-ID or bit rate can take a
> device off the bus, and a failed PDO change leaves that PDO disabled until
> it is written again. A program download stops the program of the node, and
> a wrong file can leave it without a working program. The Drive panel can
> make a motor move. The tool asks before these actions (see the Safety
> settings).

> [!WARNING]
> The PEAK adapter has had only light use on real hardware; the CANfox
> adapter was tested on one unit only; the Kvaser and SLCAN adapters are
> not tested on hardware at all. Try listen-only
> mode on a bench bus before you rely on the tool on a live system.

## Update check

The GUI asks GitHub whether a newer release exists: at start, at most once
a day, and on **Help > Check for updates...**. This is the only network
traffic of the program: one HTTPS GET of
`https://api.github.com/repos/MechAkh/CANoxide/releases/latest` with the
headers `User-Agent: CANoxide/<version>` and
`Accept: application/vnd.github+json`, through the system proxy settings.
Nothing else is sent: no ID, no settings, no machine or user name, no
cookie, no logon. A newer release shows an **Update x.y.z** button at the
right end of the menu bar; its window opens the release page in your
browser. Nothing is downloaded or run. Turn the check at start off in
Settings, Updates: **Check for updates at start**. The command-line tool
never checks.

## Data folder

<details>
<summary><b>Where the GUI keeps its files</b></summary>

All state of the GUI lives in one data folder: `settings.json`,
`devices.json`, `eds\` (copies of the added EDS/DCF files), the saved
PDO configurations, `layout.json` (the dock layout), `signals.json` (the
graph signals), `user_signals.json` (the user signals of the Messages
view), `txlist.json` (the transmit list) and `dashboard.json` (the
dashboard widgets; a data folder without it starts with an empty
dashboard).

- **Portable:** `CANoxide_data\` next to the exe. A data folder of the old
  name (version 0.1) there is renamed to it on the first start.
- **Installed:** `%APPDATA%\CANoxide` (the installer puts a file
  `CANoxide.installed` next to the exe, which selects this folder).

If the folder is not writable, the app shows the error and saves nothing.
A broken `devices.json` is kept as `devices.json.bad`. The command-line
tool uses a data folder only when it gets `--data-dir`.

</details>

## Build

<details>
<summary><b>Build from source</b></summary>

Rust stable (MSVC), from this folder:

```
cargo test
cargo clippy --all-targets -- -D warnings
cargo build --release
```

The exes are `target\release\CANoxide.exe` and
`target\release\canoxide-cli.exe`: single files with a static CRT. Both
carry the app icon (`assets\icon\canoxide.ico`, compiled by `build.rs`
with the `winresource` crate and the `rc.exe` of the Windows SDK);
`py -3 tools\check_exe_icon.py` checks the built exes. The installer is
built with Inno Setup 6, see [installer/README.md](installer/README.md).

A Rust exe contains the source paths of its dependencies, and so the name
of your user folder. For a build that you publish, replace it (PowerShell):

```
$env:RUSTFLAGS = "-C target-feature=+crt-static --remap-path-prefix=$env:USERPROFILE=C:\Users\user"
cargo build --release
```

</details>

## Limits (not built)

- CAN FD.
- J1939 sending: the decoder only receives. CANoxide sends no address
  claim, no request and no CTS, so it does not take part in an RTS/CTS
  transfer to its own address. Extended transport (ETP, more than 1785
  bytes) is named, not reassembled. No SPN database: only the DM1 / DM2
  fault fields (SPN, FMI, OC) and the PGN names of a short table. A user
  signal reads a single frame, not a reassembled message.
- Error frame display, application profiles such as CiA 447.
- Multiplexed signals of a DBC file; scripting inside the tool.
- Adapters other than PEAK, the CANfox, Kvaser, SLCAN and the simulator
  (the `CanAdapter` trait allows more backends later).

## Licence

MIT. See [LICENSE](LICENSE). The embedded fonts (Inter, JetBrains Mono)
are under the SIL Open Font License, see `licenses\`. The icons are
Phosphor icons (MIT). The licences of the Rust crates and fonts in the
exes are in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

No driver file of PEAK, Sontheim or Kvaser is part of CANoxide. Product
and company names in this file are trademarks of their owners and are
used only to describe compatibility.
