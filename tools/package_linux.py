"""Linux release steps of CANoxide (.github/workflows/release.yml, job build-linux).

    python3 tools/package_linux.py version
    python3 tools/package_linux.py build
    python3 tools/package_linux.py check-paths [--needle TEXT ...]
    python3 tools/package_linux.py package --out DIR

version      Print the version of the [package] section of Cargo.toml.
build        cargo build --release --locked with RUSTFLAGS that remap the
             build paths (home folder, cargo home, repository) to fixed
             /build/... paths, so that no path of the build machine ends up
             in the binaries.
check-paths  Fail when a home folder path (/home/, /Users/, C:\\Users\\), the
             home folder, the cargo home, the repository folder or the user
             name (when 4 characters or more) is in CANoxide or canoxide-cli:
             case-insensitive, with "/" or "\\", as ASCII or UTF-16LE text.
             --needle adds a text (for example $GITHUB_WORKSPACE).
package      Write DIR/CANoxide-<version>-linux-x86_64.tar.gz (one top folder
             with both binaries, LICENSE, THIRD-PARTY-NOTICES.txt, licenses/
             and README.txt) and DIR/SHA256SUMS-linux.txt (lower-case hex, two
             spaces, file name, LF). THIRD-PARTY-NOTICES.txt in the tar is
             THIRD-PARTY-NOTICES-linux.txt of the repository root (made by
             tools/make_notices.py --platform linux); the step fails when
             that file is missing. The tar is deterministic: sorted names,
             owner root, mtime SOURCE_DATE_EPOCH or the HEAD commit time.

The binaries are read from the cargo target folder (CARGO_TARGET_DIR or
target/) under release/. Exit code: 0 = done, 1 = check failed, 2 = error.
Standard library only.
"""

import argparse
import gzip
import hashlib
import io
import os
import re
import subprocess
import sys
import tarfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BINARIES = ("CANoxide", "canoxide-cli")
# (name in the tar, file at the repository root). The Linux notices file
# (tools/make_notices.py --platform linux) goes in as THIRD-PARTY-NOTICES.txt.
DOC_FILES = (("LICENSE", "LICENSE"),
             ("THIRD-PARTY-NOTICES.txt", "THIRD-PARTY-NOTICES-linux.txt"))
GENERIC_NEEDLES = ("/home/", "/Users/", "C:\\Users\\")

README = """CANoxide {version} for Linux x86-64
{underline}

CANoxide is a portable CANopen bench tester: EDS browser, SDO client, NMT and
bus trace. CANoxide is the window program, canoxide-cli the command line
program. Both talk to the bus through SocketCAN (any adapter with a Linux
kernel driver), SLCAN over TCP, or the built-in simulator.

Start
-----

No installation. Unpack the folder anywhere and start a program from it:

    ./CANoxide
    ./canoxide-cli help
    ./canoxide-cli --adapter socketcan adapters    (lists the interfaces)

SocketCAN set-up
----------------

The system sets the bit rate, not the program (it needs root). For a real
adapter on can0 at 250 kbit/s:

    sudo ip link set can0 up type can bitrate 250000

A virtual interface for a test without hardware:

    sudo modprobe vcan
    sudo ip link add dev vcan0 type vcan
    sudo ip link set up vcan0

Run-time packages
-----------------

The binaries need glibc {glibc} or newer. The window program loads these
libraries at run time; on Debian and Ubuntu they come from:

    libxkbcommon0 libxkbcommon-x11-0    keyboard input
    libwayland-client0 libwayland-egl1  Wayland session
    libx11-6 libx11-xcb1 libxcb1 libxcursor1 libxi6 libxrender1
                                        X11 session
    libvulkan1 or libegl1 + libgl1      graphics (Vulkan, or OpenGL)
    and the Vulkan or OpenGL driver of the graphics card (Mesa:
    mesa-vulkan-drivers, libegl-mesa0, libgl1-mesa-dri)

A desktop with the XDG desktop portal (xdg-desktop-portal and a back end such
as xdg-desktop-portal-gtk or -kde) gives the file dialogs. canoxide-cli needs
none of these.

LICENSE holds the licence of CANoxide (MIT). THIRD-PARTY-NOTICES.txt and the
folder licenses/ hold the licences of the code and fonts that it contains.
"""


class Failure(Exception):
    pass


def cargo_version():
    section = ""
    with open(os.path.join(ROOT, "Cargo.toml"), encoding="utf-8") as f:
        for line in f:
            t = line.strip()
            m = re.match(r"^\[(.+)\]$", t)
            if m:
                section = m.group(1).strip()
                continue
            if section == "package":
                m = re.match(r'^version\s*=\s*"([^"]+)"', t)
                if m:
                    v = m.group(1)
                    if not re.match(r"^\d+\.\d+\.\d+([-+][0-9A-Za-z.-]+)?$", v):
                        raise RuntimeError("unexpected version in Cargo.toml: " + v)
                    return v
    raise RuntimeError("no version in the [package] section of Cargo.toml")


def target_dir():
    d = os.environ.get("CARGO_TARGET_DIR") or os.path.join(ROOT, "target")
    return os.path.abspath(os.path.join(ROOT, d))


def binary_paths():
    paths = [os.path.join(target_dir(), "release", b) for b in BINARIES]
    for p in paths:
        if not os.path.isfile(p):
            raise RuntimeError("binary not found: %s (run the build step first)" % p)
    return paths


def home_dir():
    return os.path.realpath(os.path.expanduser("~"))


def cargo_home():
    return os.path.realpath(os.environ.get("CARGO_HOME") or os.path.join(home_dir(), ".cargo"))


def cmd_build(_args):
    home = home_dir()
    chome = cargo_home()
    repo = os.path.realpath(ROOT)
    for p in (home, chome, repo):
        if re.search(r"\s", p):
            raise RuntimeError("RUSTFLAGS cannot hold a path with a space: " + p)
    # The last matching prefix wins, so the most specific folder comes last.
    flags = ["--remap-path-prefix=%s=/build/user" % home]
    flags.append("--remap-path-prefix=%s=/build/cargo" % chome)
    flags.append("--remap-path-prefix=%s=/build/CANoxide" % repo)
    env = dict(os.environ)
    env["RUSTFLAGS"] = " ".join(flags)
    print("RUSTFLAGS=" + env["RUSTFLAGS"], flush=True)
    r = subprocess.run(["cargo", "build", "--release", "--locked"], cwd=ROOT, env=env,
                       stdin=subprocess.DEVNULL)
    if r.returncode != 0:
        raise RuntimeError("cargo build failed (exit %d)" % r.returncode)


def needle_variants(needles):
    out = []
    for n in needles:
        if not n or len(n) < 4:
            raise RuntimeError("needle too short: '%s'" % n)
        for v in sorted({n.replace("/", "\\"), n.replace("\\", "/")}):
            low = v.lower()
            out.append((v, "ASCII", low.encode("latin-1", "replace")))
            out.append((v, "UTF-16LE", low.encode("utf-16-le")))
    return out


def cmd_check_paths(args):
    needles = list(GENERIC_NEEDLES)
    needles += [home_dir(), cargo_home(), os.path.realpath(ROOT)]
    leaf = os.path.basename(home_dir())
    if len(leaf) >= 4:
        needles.append(leaf)
    needles += args.needle or []
    patterns = needle_variants(sorted(set(needles)))
    found = 0
    for f in binary_paths():
        with open(f, "rb") as fh:
            data = fh.read().lower()
        for text, kind, pat in patterns:
            at = data.find(pat)
            if at >= 0:
                end = data.find(b"\0", at)
                ctx = data[at:end if 0 <= end < at + 120 else at + 120]
                print("FOUND  %s  '%s' (%s) at byte %d: %r" % (f, text, kind, at, ctx))
                found += 1
        print("checked %s" % f)
    if found:
        raise Failure("%d build path(s) found in the release binaries" % found)


def source_date():
    v = os.environ.get("SOURCE_DATE_EPOCH")
    if v:
        return int(v)
    try:
        r = subprocess.run(["git", "log", "-1", "--format=%ct"], cwd=ROOT, stdin=subprocess.DEVNULL,
                           stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        if r.returncode == 0 and r.stdout.strip():
            return int(r.stdout.strip())
    except OSError:
        pass
    return 0


def glibc_floor(paths):
    """Highest GLIBC_x.y symbol version that the binaries need (objdump -T)."""
    best = None
    for p in paths:
        try:
            r = subprocess.run(["objdump", "-T", p], stdin=subprocess.DEVNULL,
                               stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        except OSError:
            return None
        for m in re.finditer(rb"GLIBC_(\d+(?:\.\d+)*)", r.stdout):
            v = tuple(int(x) for x in m.group(1).decode().split("."))
            if best is None or v > best:
                best = v
    return ".".join(str(x) for x in best) if best else None


def cmd_package(args):
    version = cargo_version()
    top = "CANoxide-%s-linux-x86_64" % version
    bins = binary_paths()
    glibc = glibc_floor(bins)
    if not glibc:
        raise RuntimeError("objdump -T found no GLIBC version (is binutils installed?)")
    mtime = source_date()

    entries = []  # (archive name, bytes or None for a folder, mode)
    entries.append((top, None, 0o755))
    for b, p in zip(BINARIES, bins):
        with open(p, "rb") as f:
            entries.append((top + "/" + b, f.read(), 0o755))
    for name, src in DOC_FILES:
        path = os.path.join(ROOT, src)
        if not os.path.isfile(path):
            raise RuntimeError("%s not found at the repository root (for %s in the package)%s"
                               % (src, name,
                                  "; run python3 tools/make_notices.py --platform linux"
                                  if src != name else ""))
        with open(path, "rb") as f:
            entries.append((top + "/" + name, f.read(), 0o644))
    lic = os.path.join(ROOT, "licenses")
    if os.path.isdir(lic):
        entries.append((top + "/licenses", None, 0o755))
        for dirpath, dirnames, filenames in os.walk(lic):
            dirnames.sort()
            rel = os.path.relpath(dirpath, lic)
            base = top + "/licenses" + ("" if rel == "." else "/" + rel.replace(os.sep, "/"))
            if rel != ".":
                entries.append((base, None, 0o755))
            for fn in sorted(filenames):
                with open(os.path.join(dirpath, fn), "rb") as f:
                    entries.append((base + "/" + fn, f.read(), 0o644))
    title = "CANoxide %s for Linux x86-64" % version
    readme = README.format(version=version, underline="=" * len(title), glibc=glibc)
    entries.append((top + "/README.txt", readme.encode("utf-8"), 0o644))
    entries.sort(key=lambda e: e[0])

    os.makedirs(args.out, exist_ok=True)
    tar_name = top + ".tar.gz"
    tar_path = os.path.join(args.out, tar_name)
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w", format=tarfile.PAX_FORMAT) as tf:
        for name, data, mode in entries:
            ti = tarfile.TarInfo(name)
            ti.mtime = mtime
            ti.mode = mode
            ti.uid = ti.gid = 0
            ti.uname = ti.gname = "root"
            if data is None:
                ti.type = tarfile.DIRTYPE
                tf.addfile(ti)
            else:
                ti.size = len(data)
                tf.addfile(ti, io.BytesIO(data))
    with open(tar_path, "wb") as raw:
        with gzip.GzipFile(filename="", mode="wb", fileobj=raw, compresslevel=9, mtime=mtime) as gz:
            gz.write(buf.getvalue())

    with open(tar_path, "rb") as f:
        digest = hashlib.sha256(f.read()).hexdigest()
    sums_path = os.path.join(args.out, "SHA256SUMS-linux.txt")
    with open(sums_path, "w", encoding="utf-8", newline="\n") as f:
        f.write("%s  %s\n" % (digest, tar_name))
    print("glibc floor %s" % glibc)
    for name, data, _mode in entries:
        print("  %10s  %s" % ("" if data is None else len(data), name))
    print("%s  %d bytes" % (tar_path, os.path.getsize(tar_path)))
    print("%s  %s" % (digest, tar_name))


def main(argv=None):
    ap = argparse.ArgumentParser(description="Linux release steps of CANoxide.")
    sub = ap.add_subparsers(dest="action", required=True)
    sub.add_parser("version")
    sub.add_parser("build")
    cp = sub.add_parser("check-paths")
    cp.add_argument("--needle", action="append", help="another text that must not be in the binaries")
    pp = sub.add_parser("package")
    pp.add_argument("--out", required=True, help="output folder")
    args = ap.parse_args(argv)
    try:
        if args.action == "version":
            print(cargo_version())
        elif args.action == "build":
            cmd_build(args)
        elif args.action == "check-paths":
            cmd_check_paths(args)
        else:
            cmd_package(args)
    except Failure as e:
        print("error: %s" % e, file=sys.stderr)
        return 1
    except (RuntimeError, OSError) as e:
        print("error: %s" % e, file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
