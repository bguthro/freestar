# SPDX-License-Identifier: GPL-3.0-or-later
"""os/initramfs/init, the Freestar initramfs (P2, Task 4), run under sh with
fake mount/umount/losetup/switch_root/sync/rm/sleep and a fake /sys.

Fake devices are directories: mounting one links the target to it, so the
script's reads and writes land in the fake partition's tree."""
import hashlib
import os
import subprocess
from pathlib import Path

import pytest

INIT = Path(__file__).resolve().parent.parent.parent / "os" / "initramfs" / "init"

FAKES = {
    # mount [-t TYPE] [-o OPTS] SRC TARGET  |  mount --bind SRC TARGET  |  mount --move ...
    "mount": r'''
echo "mount $*" >> "$CALLS"
t= o= args=
while [ $# -gt 0 ]; do
  case $1 in -t) t=$2; shift 2;; -o) o=$2; shift 2;; --bind|--move) o=$1; shift;; *) args="$args $1"; shift;; esac
done
set -- $args
case " $FAKE_FAIL " in *" mount-$t "*|*" mount-$(basename "${1:-x}") "*) exit 1;; esac
src=$1 dst=$2
case $t in
  proc|sysfs|devtmpfs) exit 0;;
  tmpfs) mkdir -p "$dst"; exit 0;;
  squashfs) src=$(cat "$src.map");;
  overlay) src=$(echo "$o" | sed 's/.*lowerdir=\([^,]*\).*/\1/');;
esac
case $o in *remount*) exit 0;; esac
[ -e "$src" ] || exit 1
rmdir "$dst" 2>/dev/null || rm -f "$dst"
ln -s "$src" "$dst"
''',
    "umount": 'echo "umount $*" >> "$CALLS"\n',
    "losetup": r'''
echo "losetup $*" >> "$CALLS"
case " $FAKE_FAIL " in *" losetup "*) exit 1;; esac
if [ "$1" = -f ] && [ $# -eq 1 ]; then echo "$SYSROOT/dev/loop0"; exit 0; fi
[ "$1" = -r ] && shift
[ "$1" = -d ] && exit 0
echo "$2" > "$1.map"
''',
    "switch_root": 'echo "switch_root $*" >> "$CALLS"\n[ -e "$1$2" ] && echo "init-present" >> "$CALLS"\n',
    "sync": 'echo "sync" >> "$CALLS"\n',
    # rm-flag: the flag survives (EIO, or ext4 gone read-only after an error).
    "rm": 'case " $FAKE_FAIL " in *" rm-flag "*) case "$*" in *boot-freestar*) exit 1;; esac;; esac\nexec /bin/rm "$@"\n',
    "sleep": "",
    "mv": 'case " $FAKE_FAIL " in *" mv-previous "*) case "$*" in *"/previous") exit 1;; esac;; esac\nexec /bin/mv "$@"\n',
    # dd if=SRC of=DST ...: a plain copy; dd-corrupt writes garbage instead.
    "dd": r'''
echo "dd $*" >> "$CALLS"
for a; do case $a in if=*) i=${a#if=};; of=*) o=${a#of=};; esac; done
case " $FAKE_FAIL " in *" dd-corrupt "*) echo garbage > "$o"; exit 0;; esac
cat "$i" > "$o"
''',
    "sha256sum": 'shasum -a 256 "$@"\n',
    # reboot -f never returns on the unit: end the init here.
    "reboot": 'echo "reboot $*" >> "$CALLS"\nkill -9 $PPID\n',
    "date": 'echo 2026-12-04T00:00:00Z\n',
}


def make_tree(tmp_path, *, armed=False, p5=True, freestar=True, current="v1", sqfs=True,
              enabled=False, pending=False, tries=None, previous=None, prev_boot="good",
              legacy_overlay=False):
    s = tmp_path / "sys_root"
    for d in ("proc", "sys/class/block", "dev", "mnt/pi", "mnt/p6", "mnt/lower", "newroot"):
        (s / d).mkdir(parents=True, exist_ok=True)
    (s / "proc" / "cmdline").write_text(
        "storagemedia=emmc ro rootwait console=ttyFIQ0 root=PARTUUID=614e0000-0000 rootfstype=ext4\n")
    parts = {"mmcblk0p6": "rootfs", "mmcblk0p3": "boot"}
    if p5:
        parts["mmcblk0p5"] = "pi"
    for dev, name in parts.items():
        b = s / "sys" / "class" / "block" / dev
        b.mkdir()
        (b / "uevent").write_text(f"MAJOR=179\nDEVNAME={dev}\nDEVTYPE=partition\nPARTNAME={name}\n")
    # Fake partition contents.
    (s / "dev" / "mmcblk0p3").write_bytes(b"P3-CURRENT" * 100)
    p6 = s / "dev" / "mmcblk0p6"
    (p6 / "sbin").mkdir(parents=True)
    (p6 / "sbin" / "init").write_text("stock init\n")
    if freestar:
        fs = p6 / "freestar"
        (fs / "roots").mkdir(parents=True)
        if current is not None:
            (fs / "current").write_text(current + "\n")
        if sqfs:
            root = fs / "roots" / "v1.sqfs"
            (root / "sbin").mkdir(parents=True)
            (root / "sbin" / "init").write_text("freestar init\n")
        if pending:
            (fs / "pending").write_text("")
        if tries is not None:
            (fs / "tries").write_text(f"{tries}\n")
        if previous is not None:
            (fs / "previous").write_text(previous + "\n")
            proot = fs / "roots" / f"{previous}.sqfs"
            (proot / "sbin").mkdir(parents=True)
            (proot / "sbin" / "init").write_text("previous init\n")
            img = fs / "roots" / f"{previous}.boot.img"
            if prev_boot in ("good", "badsha"):
                img.write_bytes(b"P3-PREVIOUS" * 100)
                h = hashlib.sha256(img.read_bytes()).hexdigest()
                if prev_boot == "badsha":
                    h = "0" * 64
                (fs / "roots" / f"{previous}.boot.img.sha256").write_text(h + "\n")
        if legacy_overlay:
            (fs / "overlay" / "upper").mkdir(parents=True)
            (fs / "overlay" / "upper" / "kept").write_text("x")
    if p5:
        pi = s / "dev" / "mmcblk0p5"
        pi.mkdir()
        if armed or enabled:
            (pi / "freestar").mkdir()
        if armed:
            (pi / "freestar" / "boot-freestar").write_text("")
        if enabled:
            (pi / "freestar" / "enabled").write_text("")
    return s


# The limit only catches a hung script: init and shutdown start many processes, so how long a run takes depends on how busy the machine
# is (20 s failed 14 of 40 tests on a loaded one).
RUN_LIMIT = 120


def run(tmp_path, sysroot, fail="", rebooted=False, timeout=RUN_LIMIT):
    bin_ = tmp_path / "bin"
    bin_.mkdir(exist_ok=True)
    for name, body in FAKES.items():
        (bin_ / name).write_text("#!/bin/sh\n" + body)
        os.chmod(bin_ / name, 0o755)
    calls = tmp_path / "calls"
    env = dict(os.environ, PATH=f"{bin_}:{os.environ['PATH']}", SYSROOT=str(sysroot),
               CALLS=str(calls), FAKE_FAIL=fail)
    r = subprocess.run(["sh", str(INIT)], env=env, capture_output=True, text=True, timeout=timeout)
    if rebooted:
        assert r.returncode != 0, "init did not stop at reboot"
    else:
        assert r.returncode == 0, r.stderr
    log = sysroot / "dev" / "mmcblk0p5" / "freestar" / "boot.log"
    return calls.read_text().splitlines(), (log.read_text() if log.exists() else "")


def switch(calls):
    sw = [c for c in calls if c.startswith("switch_root")]
    assert len(sw) == 1, calls
    return sw[0]


def stock_mount_ro(calls, s):
    return any(c.startswith("mount -t ext4 -o ro") and c.endswith(f"{s}/dev/mmcblk0p6 {s}/newroot")
               for c in calls)


def test_init_unarmed_boots_stock(tmp_path):
    s = make_tree(tmp_path)
    calls, log = run(tmp_path, s)
    assert switch(calls) == f"switch_root {s}/newroot /sbin/init"
    assert stock_mount_ro(calls, s)
    assert not any("squashfs" in c or "overlay" in c for c in calls)
    assert "init-present" in calls
    # An unarmed boot only reads p5: stock rc.local reformats p5 if it ever
    # fails to mount, so an ordinary boot must never risk leaving it dirty.
    assert f"mount -t ext4 -o ro {s}/dev/mmcblk0p5 {s}/mnt/pi" in calls
    assert not any("remount,rw" in c for c in calls)
    assert log == ""


def test_init_consumes_flag_before_mounting_freestar(tmp_path):
    s = make_tree(tmp_path, armed=True)
    calls, _ = run(tmp_path, s)
    assert not (s / "dev" / "mmcblk0p5" / "freestar" / "boot-freestar").exists()
    assert f"mount -o remount,rw {s}/mnt/pi" in calls
    first_sync = calls.index("sync")
    p6_rw = next(i for i, c in enumerate(calls)
                 if c.startswith("mount -t ext4 -o rw") and f"{s}/dev/mmcblk0p6" in c)
    assert first_sync < p6_rw


def test_init_armed_boots_freestar(tmp_path):
    s = make_tree(tmp_path, armed=True)
    calls, log = run(tmp_path, s)
    sys_ = f"{s}/mnt/p6/freestar"
    assert f"losetup -r {s}/dev/loop0 {sys_}/roots/v1.sqfs" in calls
    assert f"mount -t squashfs -o ro {s}/dev/loop0 {s}/mnt/lower" in calls
    ov = next(c for c in calls if c.startswith("mount -t overlay"))
    assert f"lowerdir={s}/mnt/lower" in ov
    assert f"upperdir={sys_}/overlays/v1/upper" in ov and f"workdir={sys_}/overlays/v1/work" in ov
    assert f"mount --bind {s}/mnt/p6 {s}/newroot/run/freestar/stock-p6" in calls
    assert any(c.startswith("mount -o remount,bind,ro") and c.endswith(f"{s}/newroot/run/freestar/stock-p6")
               for c in calls)
    assert f"mount --bind {sys_} {s}/newroot/run/freestar/system" in calls
    assert switch(calls) == f"switch_root {s}/newroot /sbin/init"
    assert "FREESTAR v1" in log


@pytest.mark.parametrize("case,tree,fail", [
    ("no p5", dict(p5=False), ""),          # no flag can be read: unarmed, stock
    ("no /freestar", dict(freestar=False), ""),
    ("no current", dict(current=None), ""),
    ("missing sqfs", dict(sqfs=False), ""),
    ("loop fails", {}, "losetup"),
    ("squashfs mount fails", {}, "mount-squashfs"),
    ("overlay mount fails", {}, "mount-overlay"),
    ("/run tmpfs fails", {}, "mount-tmpfs"),           # P3 Task 12
    ("stock-p6 view fails", {}, "mount-p6"),
    ("system bind fails", {}, "mount-freestar"),
])
def test_init_every_failure_falls_back_to_stock(tmp_path, case, tree, fail):
    armed = tree.get("p5", True)
    s = make_tree(tmp_path, armed=armed, **tree)
    calls, log = run(tmp_path, s, fail)
    assert switch(calls) == f"switch_root {s}/newroot /sbin/init"
    assert stock_mount_ro(calls, s), calls
    if armed:
        assert "FALLBACK" in log and "STOCK" in log


def test_init_logs_armed_boots_to_p5(tmp_path):
    s = make_tree(tmp_path, armed=True)
    log_ = s / "dev" / "mmcblk0p5" / "freestar" / "boot.log"
    log_.write_text("".join(f"old {i}\n" for i in range(300)))
    _, log = run(tmp_path, s)
    lines = log.splitlines()
    assert len(lines) == 200
    assert lines[-1].startswith("2026-12-04T00:00:00Z") and "FREESTAR v1" in lines[-1]


BUILD = INIT.parent / "build.sh"
APPLETS = ("sh", "mount", "umount", "losetup", "switch_root", "sync", "rm", "sleep", "date",
           "cat", "grep", "sed", "tail", "mv", "mkdir", "dd", "head", "wc", "sha256sum", "cut",
           "reboot", "cp", "chmod", "ln")


def test_initramfs_build_writes_a_kernel_file_list(tmp_path):
    bb = tmp_path / "busybox"
    bb.write_bytes(b"\x7fELF fake")
    out = tmp_path / "out"
    r = subprocess.run(["sh", str(BUILD), str(bb), str(out), "/ifs"], capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    lst = (out / "initramfs.list").read_text().splitlines()
    assert "file /init /ifs/init 0755 0 0" in lst
    assert "file /shutdown /ifs/shutdown 0755 0 0" in lst
    assert "file /bin/busybox /ifs/busybox 0755 0 0" in lst
    assert "nod /dev/console 0600 0 0 c 5 1" in lst
    for a in APPLETS:
        assert f"slink /bin/{a} busybox 0777 0 0" in lst, a
    for d in ("/proc", "/sys", "/mnt/pi", "/mnt/p6", "/mnt/lower", "/newroot"):
        assert f"dir {d} 0755 0 0" in lst, d
    assert (out / "init").read_bytes() == INIT.read_bytes()
    assert (out / "busybox").read_bytes() == bb.read_bytes()


def test_init_flag_that_survives_is_not_armed(tmp_path):
    # Review I1: if the flag cannot be removed, a hang would repeat on every
    # power-up. Then it is an ordinary (stock) boot.
    s = make_tree(tmp_path, armed=True)
    calls, log = run(tmp_path, s, "rm-flag")
    assert (s / "dev" / "mmcblk0p5" / "freestar" / "boot-freestar").exists()
    assert not any("squashfs" in c or "overlay" in c for c in calls)
    assert not any(c.startswith("mount -t ext4 -o rw") for c in calls)
    assert stock_mount_ro(calls, s)
    assert "flag not consumed" in log


@pytest.mark.parametrize("fail", ["losetup", "mount-squashfs", "mount-overlay"])
def test_init_fallback_leaves_p6_read_only(tmp_path, fail):
    # Review I2: an umount of p6 that fails would leave it rw, and the 4.19
    # kernel refuses the stock ro mount (EBUSY): the boot would stop.
    s = make_tree(tmp_path, armed=True)
    calls, _ = run(tmp_path, s, fail)
    ro = calls.index(f"mount -o remount,ro {s}/mnt/p6")
    stock = next(i for i, c in enumerate(calls)
                 if c.startswith("mount -t ext4 -o ro") and c.endswith(f"{s}/newroot"))
    assert ro < stock


# --- P3 Task 2: enabled flag, boot counter, automatic rollback -------------

def p6fs(s):
    return s / "dev" / "mmcblk0p6" / "freestar"


def test_init_enabled_boots_freestar_without_consuming(tmp_path):
    s = make_tree(tmp_path, enabled=True)
    calls, log = run(tmp_path, s)
    assert (s / "dev" / "mmcblk0p5" / "freestar" / "enabled").exists()
    assert switch(calls) == f"switch_root {s}/newroot /sbin/init"
    assert "FREESTAR v1" in log
    assert (p6fs(s) / "tries").read_text().strip() == "1"
    # the counter is written and synced before the root is mounted
    sq = next(i for i, c in enumerate(calls) if c.startswith("mount -t squashfs"))
    assert "sync" in calls[:sq]
    assert "FREESTAR v1" in (p6fs(s) / "log").read_text()


def test_init_tries_one_boots_and_counts_two(tmp_path):
    s = make_tree(tmp_path, enabled=True, pending=True, tries=1, previous="v0")
    calls, log = run(tmp_path, s)
    assert "FREESTAR v1" in log
    assert (p6fs(s) / "tries").read_text().strip() == "2"
    assert (s / "dev" / "mmcblk0p3").read_bytes() == b"P3-CURRENT" * 100


def test_init_rollback_after_two_unconfirmed_boots(tmp_path):
    s = make_tree(tmp_path, enabled=True, pending=True, tries=2, previous="v0")
    calls, log = run(tmp_path, s, rebooted=True)
    fs = p6fs(s)
    assert (s / "dev" / "mmcblk0p3").read_bytes() == b"P3-PREVIOUS" * 100
    assert fs.joinpath("current").read_text().strip() == "v0"
    assert fs.joinpath("previous").read_text().strip() == "v1"
    assert not fs.joinpath("pending").exists() and not fs.joinpath("tries").exists()
    assert "ROLLBACK v1 -> v0" in log and "ROLLBACK v1 -> v0" in fs.joinpath("log").read_text()
    assert "reboot -f" in calls
    assert not any(c.startswith("switch_root") for c in calls)
    assert not any(c.startswith("mount -t squashfs") for c in calls)


@pytest.mark.parametrize("case,tree,fail", [
    ("no previous", dict(previous=None), ""),
    ("saved boot image missing", dict(previous="v0", prev_boot="missing"), ""),
    ("saved boot image hash wrong", dict(previous="v0", prev_boot="badsha"), ""),
    ("read-back fails", dict(previous="v0"), "dd-corrupt"),
])
def test_init_unconfirmed_without_good_previous_boots_stock(tmp_path, case, tree, fail):
    s = make_tree(tmp_path, enabled=True, pending=True, tries=2, **tree)
    calls, log = run(tmp_path, s, fail)
    assert stock_mount_ro(calls, s)
    assert switch(calls) == f"switch_root {s}/newroot /sbin/init"
    assert "FALLBACK unconfirmed" in log
    assert p6fs(s).joinpath("current").read_text().strip() == "v1"
    if fail != "dd-corrupt":
        assert (s / "dev" / "mmcblk0p3").read_bytes() == b"P3-CURRENT" * 100
        assert not any(c.startswith("dd ") for c in calls)


def test_init_confirmed_release_failing_boots_stock_once(tmp_path):
    # Final review I4: two interrupted boots of a confirmed release must not
    # switch Freestar off for good. Stock this once, then Freestar again.
    s = make_tree(tmp_path, enabled=True, tries=2, previous="v0")
    calls, log = run(tmp_path, s)
    assert stock_mount_ro(calls, s)
    assert "FALLBACK confirmed release failing" in log
    assert not any(c.startswith("dd ") for c in calls)
    assert p6fs(s).joinpath("current").read_text().strip() == "v1"
    assert not p6fs(s).joinpath("tries").exists()


def test_init_rollback_writes_current_before_previous(tmp_path):
    # Final review I1: a crash between the two must never leave both naming
    # the bad release. Here the write of previous fails.
    s = make_tree(tmp_path, enabled=True, pending=True, tries=2, previous="v0")
    run(tmp_path, s, "mv-previous")
    assert p6fs(s).joinpath("current").read_text().strip() == "v0"


@pytest.mark.parametrize("content", [None, ""])
def test_init_stock_fallback_recovery(tmp_path, content):
    # Removing (or emptying) tries is how the owner leaves the sticky fallback.
    s = make_tree(tmp_path, enabled=True)
    if content is not None:
        p6fs(s).joinpath("tries").write_text(content)
    calls, log = run(tmp_path, s)
    assert "FREESTAR v1" in log
    assert p6fs(s).joinpath("tries").read_text().strip() == "1"


def test_init_uses_overlays_by_version(tmp_path):
    s = make_tree(tmp_path, enabled=True)
    calls, _ = run(tmp_path, s)
    sys_ = f"{s}/mnt/p6/freestar"
    ov = next(c for c in calls if c.startswith("mount -t overlay"))
    assert f"upperdir={sys_}/overlays/v1/upper" in ov and f"workdir={sys_}/overlays/v1/work" in ov


def test_init_leaves_p2_overlay_alone(tmp_path):
    # Final review I5: P2's overlay/ carries the P2 root's state; a release
    # starts with its own, empty layer (spec §5.2).
    s = make_tree(tmp_path, enabled=True, legacy_overlay=True)
    run(tmp_path, s)
    fs = p6fs(s)
    assert fs.joinpath("overlay", "upper", "kept").read_text() == "x"
    assert not any(fs.joinpath("overlays", "v1", "upper").iterdir())


def test_init_enabled_only_writes_p5_for_the_log(tmp_path):
    s = make_tree(tmp_path, enabled=True)
    run(tmp_path, s)
    pi = sorted(p.name for p in (s / "dev" / "mmcblk0p5" / "freestar").iterdir())
    assert pi == ["boot.log", "enabled"]


# --- P3 Task 3: shutdown pivot ---------------------------------------------

def test_init_installs_shutdown_pivot(tmp_path):
    s = make_tree(tmp_path, enabled=True)
    (s / "bin").mkdir(exist_ok=True)
    (s / "bin" / "busybox").write_bytes(b"\x7fELF fake")
    (s / "shutdown").write_text("#!/bin/sh\n")
    calls, _ = run(tmp_path, s)
    ird = s / "newroot" / "run" / "initramfs"
    assert (ird / "shutdown").read_text() == "#!/bin/sh\n"
    assert (ird / "bin" / "busybox").read_bytes() == b"\x7fELF fake"
    for a in ("sh", "umount", "losetup", "mount", "sync", "reboot", "poweroff", "halt"):
        assert os.readlink(ird / "bin" / a) == "busybox", a
    # p6 and the root image's lower are moved where the shutdown can see them
    assert f"mount --move {s}/mnt/p6 {s}/newroot/run/freestar/p6" in calls
    assert f"mount --move {s}/mnt/lower {s}/newroot/run/freestar/lower" in calls
    mv = calls.index(f"mount --move {s}/mnt/p6 {s}/newroot/run/freestar/p6")
    assert calls.index(f"switch_root {s}/newroot /sbin/init") > mv


def test_init_boots_without_shutdown_pivot_files(tmp_path):
    # A missing pivot is logged, not fatal: the boot goes on.
    s = make_tree(tmp_path, enabled=True)
    calls, log = run(tmp_path, s)
    assert switch(calls) == f"switch_root {s}/newroot /sbin/init"
    assert "no shutdown pivot" in log


SHUTDOWN = INIT.parent / "shutdown"


@pytest.mark.parametrize("verb,act", [("reboot", "reboot -f"), ("poweroff", "poweroff -f"),
                                      ("halt", "halt -f"), ("kexec", "reboot -f")])
def test_shutdown_unmounts_p6_then_acts(tmp_path, verb, act):
    s = tmp_path / "pivot"
    (s / "proc").mkdir(parents=True)
    (s / "dev").mkdir()
    (s / "dev" / "loop0").write_text("")
    (s / "proc" / "mounts").write_text(
        "overlay /oldroot overlay rw 0 0\n"
        "tmpfs /oldroot/run tmpfs rw 0 0\n"
        "/dev/mmcblk0p6 /oldroot/run/freestar/p6 ext4 ro 0 0\n"
        "/dev/loop0 /oldroot/run/freestar/lower squashfs ro 0 0\n"
        "/dev/mmcblk0p6 /oldroot/run/freestar/system ext4 rw 0 0\n"
        "/dev/mmcblk0p5 /oldroot/home/pi ext4 rw 0 0\n")
    bin_ = tmp_path / "bin"
    bin_.mkdir()
    fakes = {
        # umount fails for anything still holding p6 open, as on the unit
        "umount": 'echo "umount $*" >> "$CALLS"\ncase "$*" in -l*) exit 0;; *run/freestar/p6*|*/oldroot) exit 1;; esac\n',
        "mount": 'echo "mount $*" >> "$CALLS"\n',
        "losetup": 'echo "losetup $*" >> "$CALLS"\n',
        "sync": 'echo sync >> "$CALLS"\n',
        "reboot": 'echo "reboot $*" >> "$CALLS"\n',
        "poweroff": 'echo "poweroff $*" >> "$CALLS"\n',
        "halt": 'echo "halt $*" >> "$CALLS"\n',
        "mkdir": "",
    }
    for n, b in fakes.items():
        (bin_ / n).write_text("#!/bin/sh\n" + b)
        os.chmod(bin_ / n, 0o755)
    calls_f = tmp_path / "calls"
    env = dict(os.environ, PATH=f"{bin_}:{os.environ['PATH']}", SYSROOT=str(s), CALLS=str(calls_f))
    r = subprocess.run(["sh", str(SHUTDOWN), verb], env=env, capture_output=True, text=True, timeout=RUN_LIMIT)
    assert r.returncode == 0, r.stderr
    calls = calls_f.read_text().splitlines()
    um = [c for c in calls if c.startswith("umount ") and not c.startswith("umount -l")]
    # deepest first
    assert um.index("umount /oldroot/run/freestar/system") < um.index("umount /oldroot/run")
    assert um.index("umount /oldroot/run") < um.index("umount /oldroot")
    # p6's superblock goes read-only (a clean journal) while the path still
    # exists; then the tree is detached and the loop released.
    ro = calls.index("mount -o remount,ro /oldroot/run/freestar/p6")
    assert ro < calls.index("umount -l /oldroot") < calls.index(f"losetup -d {s}/dev/loop0")
    assert calls[-2:] == ["sync", act]


def test_init_gives_up_waiting_for_rootfs(tmp_path):
    # No partition named rootfs: after 60 s (600 waits of 0.1 s) it logs
    # FATAL instead of waiting forever. 4.19 has no PARTUUID in the uevent
    # (OBSERVED 2026-12-05), so root=PARTUUID= cannot be matched there.
    s = make_tree(tmp_path, enabled=True)
    (s / "sys" / "class" / "block" / "mmcblk0p6").joinpath("uevent").write_text(
        "DEVNAME=mmcblk0p6\nPARTNAME=other\n")
    # 600 passes of a loop that starts a process each: the slowest test here by far
    calls, log = run(tmp_path, s, timeout=300)
    assert "FATAL no rootfs partition" in log
    assert not any(c.startswith("switch_root") for c in calls)
