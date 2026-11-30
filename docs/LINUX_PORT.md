# Linux port: handover and design

State: 2026-12-01, `main` at `07fd904` (version 0.6.0). No Linux code is written yet.
This file is the start point for a Claude Code session on an Ubuntu machine.
Delete it, or turn it into user documentation, when the port is released.

## Goal

CANoxide (GUI `CANoxide` and CLI `canoxide-cli`) builds and runs on Linux x86-64 and
talks to a CAN bus through SocketCAN. One SocketCAN backend covers PEAK, Kvaser and
every other adapter with a kernel driver. No macOS port.

## Project rules (they apply to every session)

- Commit, push, tag and release only on the owner's explicit word. Commits use
  `MechAkh <52231134+MechAkh@users.noreply.github.com>`.
- The owner's real name, e-mail address and PC user name must not appear in any file,
  commit, binary or screenshot. Only the handle `MechAkh`. Check `strings` of a
  release binary for the home folder path before it is published.
- No customer file, EDS, signal name or COB-ID from a real machine in the repo, a
  test or a fixture. Simulator and synthetic data only.
- Open a real CAN interface (`can0` with hardware) or send on a real bus only with
  the owner's OK. A virtual interface (`vcan0`) is free to use.
- Vendor driver files are copyrighted: never copy them into the repo or a package.
- LF line endings. `cargo clippy --all-targets -- -D warnings` stays clean. The
  Windows build and its tests must stay green: every Linux change is behind `cfg`.
- No new crate without a reason stated to the owner. `tools/make_notices.py --check`
  must pass after a dependency change (`py`/`python3 tools/make_notices.py`).
- A test must not open a window. The UI tests render offscreen (egui_kittest, wgpu).
- Docs: short sentences, plain words, state what is not tested on hardware.

## What the code looks like today

- `src/can/mod.rs`: the trait `CanAdapter` (`list_channels`, `open(channel: u32,
  bitrate, listen_only)`, `close`, `send`, `receive(timeout)`, `status`). Backends:
  `pcan.rs`, `kvaser.rs`, `sontheim.rs` (vendor DLLs through `libloading`),
  `slcan.rs` (serial COM port and TCP), `sim.rs` (simulator).
- `src/settings.rs`: `AdapterKind` (7 kinds, `ALL`, labels). `src/bus.rs`:
  `AdapterChoice`, the channel listing (about line 486) and the bus thread.
  `src/ui/mod.rs` (about lines 639 and 782): adapter and channel selection.
  `src/bin/cli/main.rs`, `cmds.rs`, `spec.rs`: `--adapter` and `--channel`.
- Non-Windows stubs exist already: `update.rs` (`fetch_latest` returns "only on
  Windows"), `ui/diag.rs` and `ui/mod.rs` (display diagnostics, `open_folder`),
  `slcan.rs` (no COM ports, serial open returns Unsupported).
- `Cargo.toml`: `windows-sys` and `winresource` are Windows-only dependencies.
  `build.rs` guards the resource step with `cfg(windows)`.
- Nobody has compiled the code for Linux. Expect small faults: the vendor backends
  (DLL search paths, calling conventions), the data folder, `rfd` (it needs a
  backend feature on Linux: prefer `xdg-portal`, state the choice), wgpu in a
  machine without a GPU (the UI tests need a software adapter such as lavapipe:
  `mesa-vulkan-drivers`).

## Design decisions (made; change one only with a reason)

1. **Stages.** Stage 1: build, tests and clippy green on Linux with the simulator,
   SLCAN (TCP) and log replay. Stage 2: the SocketCAN backend. Stage 3: CI job,
   package, documents. Report to the owner after each stage.
2. **Adapter list per system.** Linux shows Simulator, SocketCAN, SLCAN (TCP), Log
   file. Windows shows today's list, without SocketCAN. PEAK, CANfox, Kvaser and
   SLCAN (serial) are not offered on Linux: compile their modules out or hide the
   kinds. A settings file from the other system with an unknown kind falls back to
   Simulator and does not fail.
3. **SocketCAN backend** in `src/can/socketcan.rs`, `cfg(target_os = "linux")`:
   - Raw CAN socket (`PF_CAN`, `SOCK_RAW`, `CAN_RAW`) through the `libc` crate
     (already in the dependency tree on Linux; add it as a Linux-only dependency).
     Not the `socketcan` crate: fewer dependencies, and the needed part is small.
   - `list_channels`: the interfaces in `/sys/class/net` with `type` 280
     (`ARPHRD_CAN`). `handle` = the interface index, `name` = `can0`, `vcan0`.
     `available` = the interface is up. The settings store the interface **name**.
   - `open`: bind to the interface. Fail with a clear text when it is down ("can0
     is down: sudo ip link set can0 up type can bitrate 250000").
   - **Bit rate:** the system sets it, not the program (it needs root). The bit
     rate box is disabled for SocketCAN with a hint. If the real bit rate can be
     read without root in a simple way, show it; if not, show "set by the system".
   - **Listen only:** the program blocks its own transmit. State in the UI hint and
     the documents that the controller still acknowledges frames unless the
     interface itself is in listen-only mode (`ip link ... listen-only on`).
   - Classic CAN only (11 and 29 bit, data and RTR as the other backends handle
     them). No CAN FD.
   - Receive with a timeout (`poll`), no busy loop. Local loopback stays on (other
     programs on the PC see our frames); do not receive our own frames unless the
     bus thread needs an echo: check how `bus.rs` puts transmit frames in the trace
     (about line 1138) and do the same as the other backends.
   - Error frames on (`CAN_RAW_ERR_FILTER`) to feed `status()`: OK, error warning,
     error passive, bus off. Error frames do not go into the trace as data frames.
   - CLI: `--adapter socketcan --channel can0`.
4. **Update check on Linux:** stays off in the first Linux version (the stub). The
   update item in the UI is hidden or says so. A later decision: `curl` call or a
   TLS crate.
5. **Data folder on Linux:** `$XDG_DATA_HOME/canoxide` or `~/.local/share/canoxide`
   (check what the code does today first). `open_folder` uses `xdg-open`.
6. **Package (stage 3):** a `tar.gz` with both binaries, licence and notices, built
   in GitHub Actions on the oldest supported Ubuntu runner (older glibc), added to
   `release.yml` as a second build job. No `.deb`, AppImage or Flatpak for now.
7. **CI:** an `ubuntu-latest` job in `ci.yml`: build, tests, clippy. It loads `vcan`
   (`sudo modprobe vcan`; install `linux-modules-extra-$(uname -r)` if needed) and
   runs the SocketCAN tests against `vcan0`.

## Tests for the SocketCAN backend

- Unit tests without a socket: frame conversion both ways (11 bit, 29 bit, RTR, DLC
  0 to 8), error frame to status text, interface list parsing from a temp folder.
- Integration tests on a virtual interface, marked `#[ignore]` and run when the
  environment variable `CANOXIDE_VCAN` names the interface: open, send and receive
  between two sockets, timeout with no traffic, listen only refuses to send, open of
  a missing or down interface gives the clear error, an SDO upload against the
  built-in simulator bridged to `vcan0` if the code allows it simply.
- Set-up on the Ubuntu machine (needs root, ask the owner once):
  `sudo modprobe vcan && sudo ip link add dev vcan0 type vcan && sudo ip link set up vcan0`.
  `sudo apt install can-utils` gives `candump` and `cansend` as an independent check.
- A real window check: start the GUI on the laptop, simulator and `vcan0`.
- Not provable without hardware: bus-off and error states, a real PEAK or Kvaser
  adapter, bit rate display. Say so in the documents until the owner has tested one.

## Build packages on Ubuntu

Rust stable through rustup. Then at least:
`sudo apt install build-essential pkg-config libxkbcommon-dev libwayland-dev libx11-dev libxcb1-dev libgl1-mesa-dev libgtk-3-dev mesa-vulkan-drivers can-utils`
(the exact list is not verified: add what the first build asks for and record it in
the README build section).

## Documents to update in stage 3

`README.md` (platform badge, download table, supported adapters table, build
section, limits), `docs/CLI.md`, `CHANGELOG.md` (`## Unreleased`), the wiki pages
Adapters, Getting-started and FAQ (separate repo `CANoxide.wiki`), `installer/README.md`
(release steps).
