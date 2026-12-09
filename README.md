<div align="center">

<img src="assets/icon/canoxide_128.png" width="96" alt="CANoxide icon">

<h1>CANoxide</h1>

A small, free tool for Windows and Linux to test, configure and debug CANopen devices on a bench.

[![Latest release](https://img.shields.io/github/v/release/MechAkh/CANoxide)](https://github.com/MechAkh/CANoxide/releases/latest)
![Downloads](https://img.shields.io/github/downloads/MechAkh/CANoxide/total)
[![CI](https://github.com/MechAkh/CANoxide/actions/workflows/ci.yml/badge.svg)](https://github.com/MechAkh/CANoxide/actions/workflows/ci.yml)
![Licence](https://img.shields.io/github/license/MechAkh/CANoxide)
![Platform](https://img.shields.io/badge/platform-Windows%2010%20%2F%2011%20x64%20%7C%20Linux%20x86--64-blue)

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

CANoxide is a small, free tool to test, configure and debug CANopen
devices on a bench. It runs on Windows 10/11 (64 bit) and on Linux x86-64.
On Windows it works with a PEAK PCAN-USB adapter, an ifm CANfox, a Kvaser
interface or an SLCAN device (CANable, CANUSB, USBtin, or a gateway over
TCP). On Linux it works with any CAN interface that has a kernel driver,
through SocketCAN, and with an SLCAN gateway over TCP. On both systems it
also works with no hardware at all, through a built-in simulated node. The
Kvaser and SLCAN adapters are not tested on hardware yet. On Linux one
adapter is tested with the command-line tool and the GUI, a PEAK PCAN-USB
through SocketCAN (see [Supported adapters](#supported-adapters)).

- **GUI** (`CANoxide.exe` on Windows, `CANoxide` on Linux): on Windows one
  portable exe of about 9 MB, or a standard Windows installer.
- **Command line** (`canoxide-cli.exe` on Windows, `canoxide-cli` on
  Linux): the same functions with JSON output, made for scripts and AI
  agents.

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

On Linux, download `CANoxide-x.y.z-linux-x86_64.tar.gz` from the same page,
unpack it, then start `CANoxide` and do steps 3 to 5.

## Features

### Watch the bus

- **Live trace** that decodes NMT, SYNC, EMCY, heartbeat, SDO, PDO and LSS
  messages. With an EDS, SDO lines show object names and PDOs are split
  into their mapped signals.
- Switch the data view between hex, decimal and string; filter, pause, log
  to a file.
- **Filter the Messages view** by terms: `=701` for one COB-ID, `700-77F`
  for a range, other words for a part of the COB-ID, type or node. The **Type** box
  shows one message type only. A row with no new frame for 5 cycle times
  is dimmed.
- **Watch the nodes.** A node whose heartbeat stops is "Lost" in the
  Network view. A state change, a boot-up, a lost or returned heartbeat
  gives a warning in the status bar. Nothing is sent.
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
- **Events and cursors in the Graph.** Show node state changes, NMT
  commands, SDO writes and EMCYs as lines in the plot. Place two cursors
  to read the values at A and B and the time between them. A signal with
  no new value is dimmed.

### Talk to a device

- Load its EDS or DCF file, then read and write its objects by SDO
  (expedited, segmented and block transfer) from a tree of the object
  dictionary. A manual SDO box works without an EDS. With an EDS it takes
  the type of the object; Enter reads or writes; **Recent** lists the last
  writes.
- **See live values.** The Object dictionary shows the newest value of an
  object from a PDO, with a "PDO" tag. **Read all objects** reads every
  readable object once by SDO.
- **Give values a meaning.** **Scaling and bits...** sets a factor, an
  offset, a unit and bit names per object, in a notes file beside the EDS.
  Values then show as `12.029 V` or `0x82 = ready | fault`. The error
  register 0x1001 shows its bits by name.
- **Check a device against its EDS.** Read every entry of the EDS from the
  node and list what does not match: missing objects, wrong access, wrong
  size, constant values that differ. Read only; CSV and JUnit XML export.
- **Control the network.** NMT start / stop / reset, node scan, network
  overview, SYNC, heartbeat set-up, and a transmit list of raw frames
  (manual, periodic or on reception).
- **Act as a simple master** (each option off by default): send a master
  heartbeat, send NMT Start to chosen nodes after their boot-up or
  pre-operational heartbeat (**Auto start**), and start transmit list
  entries at each Connect (**On connect**). See [Safety](#safety).
- **Keep a library.** Named devices (node ID plus EDS) and your EDS files.
- **One window per data folder.** A second start with the same data folder
  opens no second window (on Windows it brings the open window to the
  front). A setting or `--new-instance` allows a second window, for a
  second adapter.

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
[latest release](https://github.com/MechAkh/CANoxide/releases/latest):

| File | System | Use |
|---|---|---|
| `CANoxide-x.y.z-setup.exe` | Windows 10/11, 64 bit | Installer with the usual setup wizard (Start menu entry, uninstaller, optional desktop shortcut and PATH entry for the command-line tool). |
| `CANoxide.exe` | Windows 10/11, 64 bit | Portable GUI: copy it anywhere and run it. |
| `canoxide-cli.exe` | Windows 10/11, 64 bit | Portable command-line tool. |
| `CANoxide-x.y.z-linux-x86_64.tar.gz` | Linux x86-64 | Since 0.7.0. Both programs (`CANoxide`, `canoxide-cli`), the licence, the third-party notices and the font licences. Unpack and run; no installer, no `.deb`, no AppImage, no Flatpak. |
| `SHA256SUMS-linux.txt` | Linux x86-64 | Since 0.7.0. The SHA-256 checksum of the Linux file. |

> [!NOTE]
> The files are not code signed, so Windows SmartScreen may warn on the
> first start ("More info" then "Run anyway").

Check a download: on Windows, `Get-FileHash .\CANoxide.exe -Algorithm SHA256`
in PowerShell, and compare the result with the checksum on the release
page. On Linux, run `sha256sum -c SHA256SUMS-linux.txt` in the folder with
the downloaded `tar.gz`.

Linux: developed and tested on Ubuntu 26.04 (Wayland session). Other
distributions are not tested. There is no macOS version. A normal desktop
has the run-time libraries; see [Build](#build) for the list.

## Supported adapters

| Adapter | System | Driver needed | State |
|---|---|---|---|
| PEAK PCAN-USB | Windows | PEAK driver with `PCANBasic.dll` (64 bit) | Tested on hardware (light use only) |
| ifm CANfox | Windows | Sontheim / ifm CANfox driver (`SIECA164.DLL`, 64 bit) | Tested on hardware (one unit only) |
| Kvaser | Windows | Kvaser drivers with CANlib (`canlib32.dll`) | Not tested on hardware yet |
| SLCAN (serial) | Windows | None | Not tested on hardware yet |
| SLCAN (TCP) | Windows, Linux | None | Not tested on hardware yet |
| SocketCAN | Linux | The kernel driver of the adapter (PEAK, Kvaser and others), or `vcan` | Tested on hardware with one PEAK PCAN-USB |
| Simulated node | Windows, Linux | None (built in) | Built in |
| Log file (replay) | Windows, Linux | None | Plays back a log file; nothing is sent |

On Linux a PEAK, Kvaser or other adapter with a kernel driver is used
through SocketCAN; the PEAK, CANfox and Kvaser adapters of the list and
SLCAN on a serial port are Windows only. Windows has no SocketCAN.

<details>
<summary><b>PEAK driver</b></summary>

The PEAK adapter needs the PEAK driver with `PCANBasic.dll` (64 bit),
loaded at run time from `System32` or from the exe folder. Without it the
app still works (EDS browser, library, simulator) and the PEAK channel list
shows "driver not found". Channels: PCAN-USB 1..8. A channel that another
program has open is listed as "in use by another program".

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

<details>
<summary><b>SocketCAN</b> (Linux; tested on one adapter only)</summary>

**Tested on one adapter only: please report results** (an issue on
GitHub).
One backend serves every CAN interface with a kernel driver (`can0`) and
the virtual interface (`vcan0`). Classic CAN only (11 and 29 bit, data and
RTR); no CAN FD.

In the GUI, the bit rate box in the Connect bar is enabled for a CAN
interface (`can0`). When the interface is up, the box shows the bit rate
that the interface runs at. **Connect** reads the state of the interface
(no root needed). If the interface is down, or its bit rate or its
listen-only mode differs from the Connect bar, CANoxide changes it: it
takes the interface down, sets the bit rate and listen-only, and brings it
up. This needs administrator rights, so the desktop shows its password
dialog (`pkexec`, polkit). The status line shows "Waiting for the password
dialog: ..." until you answer. If the interface already matches, Connect
asks for nothing.

> [!WARNING]
> Changing the bit rate takes the interface down for a moment. This
> affects every program that uses it (`candump` and others).

If you cancel the dialog or the password is wrong, the status line shows
"not authorised: the interface was not changed" with the manual command,
and nothing is opened. The same manual command is shown when `pkexec` is
not installed. CANoxide needs `ip` (iproute2), and for a change `pkexec`
with a polkit agent (standard on Ubuntu, Fedora and other desktops).

**Settings > Connection** has **Let CANoxide set up the SocketCAN
interface** (Linux only, on by default). When it is off, CANoxide never
asks for the password; an interface that does not match the Connect bar
gives an error with the manual command.

An interface at a bit rate that is not in the list of CANoxide (for
example 83.333 kbit/s) shows that bit rate beside the box. Connect leaves
it as it is unless you pick a bit rate. The status and the bus load figure
use the real bit rate of the interface when it is known.

You can still set the interface yourself (this needs root):

```
sudo ip link set can0 up type can bitrate 250000
```

The command-line tool never changes an interface and never asks for a
password (see [docs/CLI.md](docs/CLI.md)).

To try it without hardware, make a virtual interface (it is gone after a
reboot):

```
sudo modprobe vcan && sudo ip link add dev vcan0 type vcan && sudo ip link set up vcan0
```

A virtual interface has no bit rate and no mode: the bit rate box is
disabled and shows "set by the system". If `vcan0` is down, Connect only
brings it up (with the password dialog). Making `vcan0` is still your
command above.

The **Interface** list shows the CAN interfaces of the system. An
interface that is down shows as "(down, not available)"; opening it gives
an error with the command that brings it up. Other programs on the same PC
(`candump`) see the frames that CANoxide sends. The bus state (OK, Error
warning, Error passive, Bus off) comes from the error frames of the kernel
driver.

Listen only (GUI) with a CAN interface sets the real listen-only mode of
the controller: it does not acknowledge frames. CANoxide also refuses to
send. The command-line tool does not change the mode: with
`--listen-only` it sends nothing, but the controller still acknowledges
frames unless the interface itself is in listen-only mode. To set the mode
by hand:

```
sudo ip link set can0 down && sudo ip link set can0 type can bitrate 250000 listen-only on && sudo ip link set can0 up
```

Tested on hardware with one adapter: a PEAK PCAN-USB (kernel driver
`peak_usb`, interface `can0`) at 500 kbit/s on Ubuntu 26.04, with
`canoxide-cli` and the bit rate set by hand: the receive of a live bus
with no errors, and the send of single frames, acknowledged by the bus,
with error counters 0. The read of the interface state is tested on this
`can0` and on `vcan0`. Tested on `vcan0`: send, receive, time-out, listen
only, an SDO upload from the built-in simulator, `candump` / `cansend` as
an independent check, and the GUI (connect, send, trace). The decision
logic of Connect and its texts are tested with automatic tests.

Tested with the GUI on the same `can0` on a live bus at 500 kbit/s:
**Connect** with the password dialog of the desktop (`pkexec`), and a real
change of the interface by CANoxide: listen-only on and off at 500 kbit/s
(the interface goes down, is set, and comes up). Cancel of the dialog
leaves the interface unchanged. Connect on an interface that already
matches asks for nothing.

Not tested: a change of the bit rate itself by CANoxide (only 500 kbit/s
was used), and the `--bitrate` mismatch error of the command-line tool on
a real interface. Not tested on hardware: the error states and bus off, an interface that goes down while it is open, an
SDO exchange with a real node over SocketCAN, any other adapter (Kvaser
and others), other bit rates, and SLCAN over TCP on Linux with a real
gateway.

</details>

## Comparison with CANopen Magic Professional

CANopen Magic is the established commercial tool in this field. The table
compares the features of CANoxide with those of CANopen Magic
Professional, taken from the vendor's public product pages in November
2026. Check the vendor's pages for the current and complete list.
CANoxide is younger and has had far less use on real networks.

<details>
<summary><b>Show the feature table</b></summary>

| Feature | CANopen Magic Pro | CANoxide |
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
| PDO decoding from the device's real configuration | Yes | Yes (with scaling, units and bit names from a notes file) |
| PDO configuration window (read, edit, write) | Yes | Yes |
| Graphical display of process data over time | Yes | Yes (with event markers and two cursors) |
| Process data gauges and instrument panels | Yes | Yes (Dashboard: value, bar, dial, lamp) |
| Network overview (state, identity, last emergency) | Yes | Yes |
| Emergency history | not stated | Yes (EMCY list with code texts, 0x1003 read and clear) |
| Check of a node against its EDS | not stated | Yes (read only, CSV and JUnit XML) |
| Store and restore parameters (0x1010, 0x1011) | not stated | Yes |
| Program download (CiA 302-3) as a guided function | not stated | Yes (tested on the simulator only) |
| CiA 402 drive panel | not stated | Yes (over SDO; tested on the simulator only) |
| NMT, node scan, heartbeat set-up | Yes | Yes, plus a master heartbeat and Auto start (NMT Start after boot-up or a pre-operational heartbeat); both off by default |
| Bus load display | Yes | Yes |
| Transmit list (manual, periodic, on reception) | Yes | Yes (start on Connect; no keyboard triggers) |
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
canoxide-cli --adapter socketcan --channel can0 --listen-only monitor --duration 10
```

The second line is for Linux. On Linux, `--adapter pcan`, `canfox` and
`kvaser` and a COM port channel give a usage error.

Exit codes: 0 ok, 1 device/protocol error, 2 usage error, 3 adapter error.
See [docs/CLI.md](docs/CLI.md) for the safety model and worked examples.

## Safety

By default nothing is sent after Connect unless you press a button or give
a command. Connect only opens the channel.

Three options send by themselves: **Master heartbeat** and **Auto start**
(Network view) and **On connect** (Transmit list). They are off by
default. When you turn one on, it sends after each Connect without a
click. They never send in listen-only mode or in a log replay, and they
stop at disconnect. While anything sends by itself, the status bar shows
an **Auto TX** item. If **Connect automatically on start** is also on, the
program sends right after it starts.

> [!WARNING]
> Auto start sends NMT Start to a node that went to Pre-operational. The
> node may have gone there for a reason (for example a fault). Use Auto
> start on a bench only.

On Linux, Connect can also set the bit rate and the
listen-only mode of a SocketCAN interface, after the password dialog
(see the SocketCAN details above). "Listen only" opens the PCAN channel
(or the CANfox net, with the silent flag of the Sontheim driver; the
Kvaser channel in the silent driver mode; the SLCAN channel with `L`; a
SocketCAN `can` interface in the listen-only mode of the controller) in
listen-only mode and disables every send control. With
`canoxide-cli --adapter socketcan --listen-only` the program refuses to
send, but the controller still acknowledges frames unless the interface
itself is in listen-only mode.
The node scan sends one SDO request at a time.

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
> not tested on hardware at all. On Linux, SocketCAN is tested on one
> PEAK PCAN-USB at 500 kbit/s: receive and single frames sent with the
> command-line tool, and **Connect** in the GUI with the password dialog
> (listen-only on and off). A change of the bit rate by CANoxide is not
> tested. Try
> listen-only mode on a bench bus before you rely on the tool on a live
> system.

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

The update check is Windows only in this version. On Linux nothing is
asked.

## Data folder

<details>
<summary><b>Where the GUI keeps its files</b></summary>

All state of the GUI lives in one data folder: `settings.json`,
`devices.json`, `eds\` (copies of the added EDS/DCF files), the saved
PDO configurations, `layout.json` (the dock layout), `signals.json` (the
graph signals), `user_signals.json` (the user signals of the Messages
view), `txlist.json` (the transmit list) and `dashboard.json` (the
dashboard widgets; a data folder without it starts with an empty
dashboard). The notes of an EDS (scaling, units and bit names) are in
`<name>.notes.json` beside the EDS in `eds\`. On Linux the file
`.instance.lock` is the lock file of the one-window check.

- **Portable:** `CANoxide_data\` next to the exe. A data folder of the old
  name (version 0.1) there is renamed to it on the first start.
- **Installed:** `%APPDATA%\CANoxide` (the installer puts a file
  `CANoxide.installed` next to the exe, which selects this folder).
- **Linux:** `$XDG_DATA_HOME/canoxide`, else `~/.local/share/canoxide`.
  There is no portable mode on Linux.

A settings file from the other system loads. An adapter that this system
does not have falls back to the Simulator; the other settings are kept.

If the folder is not writable, the app shows the error and saves nothing.
A broken `devices.json` is kept as `devices.json.bad`. The command-line
tool uses a data folder only when it gets `--data-dir`.

</details>

## Build

<details>
<summary><b>Build from source</b></summary>

**Windows.** Rust stable (MSVC), from this folder:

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

**Linux.** Rust stable through rustup and a C toolchain with a linker
(Ubuntu: `build-essential`), from this folder:

```
cargo build --release
```

The programs are `target/release/CANoxide` and
`target/release/canoxide-cli`.

No `-dev` package is needed: the window and graphics libraries are loaded
at run time. This is checked from the crate features and on Ubuntu 26.04;
a build on a clean machine is not proved until the first CI run.

The programs need these libraries at run time (a normal desktop has
them): libxkbcommon, libwayland-client or libX11/libxcb, and Vulkan or
OpenGL/EGL drivers (Mesa); `xdg-desktop-portal` for the file dialogs. On
Debian and Ubuntu the packages are `libxkbcommon0`, `libxkbcommon-x11-0`,
`libwayland-client0`, `libwayland-egl1`, `libx11-6`, `libx11-xcb1`,
`libxcb1`, `libxcursor1`, `libxi6`, `libxrender1`, `libvulkan1`, `libegl1`
and `libgl1`. These package names are not verified on a clean machine.

For a build that you publish, use the packaging tool. It remaps the build
paths, so that no home folder path ends up in the binaries:

```
python3 tools/package_linux.py build
python3 tools/package_linux.py check-paths
python3 tools/package_linux.py package --out dist
```

The UI tests render offscreen and need a Vulkan software adapter
(`mesa-vulkan-drivers`). The SocketCAN tests need a `vcan0` interface (see
the SocketCAN details above):

```
CANOXIDE_VCAN=vcan0 cargo test socketcan_vcan_ -- --ignored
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
- A second Y axis in the Graph.
- The notes (scaling, units, bit names) of an EDS apply only to the live
  views, not to a decoded log file export.
- The event list (node states, NMT commands, SDO writes, EMCYs) is not
  saved.
- Adapters other than PEAK, the CANfox, Kvaser, SLCAN, SocketCAN and the
  simulator (the `CanAdapter` trait allows more backends later).
- macOS.

## Licence

MIT. See [LICENSE](LICENSE). The embedded fonts (Inter, JetBrains Mono)
are under the SIL Open Font License, see `licenses\`. The icons are
Phosphor icons (MIT). The licences of the Rust crates and fonts in the
exes are in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt), those in
the Linux programs in
[THIRD-PARTY-NOTICES-linux.txt](THIRD-PARTY-NOTICES-linux.txt).

No driver file of PEAK, Sontheim or Kvaser is part of CANoxide. Product
and company names in this file are trademarks of their owners and are
used only to describe compatibility.
