# SPDX-License-Identifier: GPL-3.0-or-later
"""bcmdhd (the Wi-Fi driver) built from public source, P3 Task 10.

Ours is pinned (tools/kernel/bcmdhd.lock), shipped outside /lib/modules so
nothing but an explicit insmod can load it, and loaded for one boot only
when ~/freestar/try-open lists it; otherwise, and if ours fails to load, the
unit's own bcmdhd from stock p6 loads, as in P2."""
import os
import re
import subprocess
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
KERNEL = REPO / "tools" / "kernel"
OS = REPO / "os"
LIB = OS / "overlay" / "usr" / "lib" / "freestar"
UNITS = OS / "overlay" / "etc" / "systemd" / "system"
STOCK_BCMDHD = "/lib/modules/4.19.111/kernel/drivers/net/wireless/rockchip_wlan/rkwifi/bcmdhd_wifi6/bcmdhd.ko"


def lock():
    return dict(re.findall(r"^(\w+)=(\S+)$", (KERNEL / "bcmdhd.lock").read_text(), re.M))


def test_bcmdhd_lock_pins_commit_and_hash():
    l = lock()
    assert re.fullmatch(r"https://github\.com/[\w.-]+/[\w.-]+", l["url"])
    assert re.fullmatch(r"[0-9a-f]{40}", l["commit"])
    assert re.fullmatch(r"[0-9a-f]{40}", l["tree"])
    assert re.fullmatch(r"[0-9a-f]{64}", l["sha256"])
    assert l["path"] == "drivers/net/wireless/rockchip_wlan/rkwifi/bcmdhd"
    assert l["version"] == "101.10.361.28"


# --- fetch-bcmdhd.sh: fetch the pinned folder, refuse anything else ---------

def git(cwd, *args):
    subprocess.run(["git", "-C", str(cwd), *args], check=True, capture_output=True,
                   env=dict(os.environ, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@t",
                            GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@t"))


def upstream(tmp_path):
    """A local repo with the driver folder; returns (url, commit, tree, sha256)."""
    up = tmp_path / "up"
    d = up / "drv"
    (d / "include").mkdir(parents=True)
    (d / "Makefile").write_text("obj-m += bcmdhd.o\n")
    (d / "include" / "epivers.h").write_text('#define EPI_VERSION_STR "101.10.361.28"\n')
    (up / "other.c").write_text("not fetched\n")
    git(up, "init", "-q")
    git(up, "add", ".")
    git(up, "commit", "-q", "-m", "x")
    commit = subprocess.run(["git", "-C", str(up), "rev-parse", "HEAD"], capture_output=True,
                            text=True).stdout.strip()
    tree = subprocess.run(["git", "-C", str(up), "rev-parse", "HEAD:drv"], capture_output=True,
                          text=True).stdout.strip()
    sha = subprocess.run(["sh", "-c", 'cd "$1" && find . -type f -print0 | LC_ALL=C sort -z '
                          '| xargs -0 sha256sum | sha256sum | cut -d" " -f1', "sh", str(d)],
                         capture_output=True, text=True).stdout.strip()
    return "file://%s" % up, commit, tree, sha


def fetch(tmp_path, url, commit, tree, sha, dest):
    lk = tmp_path / "bcmdhd.lock"
    lk.write_text(f"url={url}\ncommit={commit}\npath=drv\ntree={tree}\nsha256={sha}\n"
                  "version=101.10.361.28\n")
    return subprocess.run(["bash", str(KERNEL / "fetch-bcmdhd.sh"), str(dest)],
                          env=dict(os.environ, LOCK=str(lk)), capture_output=True, text=True)


def test_fetch_gets_exactly_the_pinned_folder(tmp_path):
    url, commit, tree, sha = upstream(tmp_path)
    dest = tmp_path / "src"
    r = fetch(tmp_path, url, commit, tree, sha, dest)
    assert r.returncode == 0, r.stderr
    assert (dest / "Makefile").is_file() and (dest / "include" / "epivers.h").is_file()
    assert not (dest / "other.c").exists() and not (dest / ".git").exists()


def test_fetch_refuses_a_hash_mismatch(tmp_path):
    url, commit, tree, sha = upstream(tmp_path)
    for bad_tree, bad_sha in ((tree, "0" * 64), ("0" * 40, sha)):
        dest = tmp_path / ("src-" + bad_sha[:2] + bad_tree[:2])
        r = fetch(tmp_path, url, commit, bad_tree, bad_sha, dest)
        assert r.returncode != 0
        assert "mismatch" in r.stderr
        assert not dest.exists()  # nothing half-fetched is left to build from


def test_verify_refuses_an_edited_tree(tmp_path):
    url, commit, tree, sha = upstream(tmp_path)
    dest = tmp_path / "src"
    assert fetch(tmp_path, url, commit, tree, sha, dest).returncode == 0
    env = dict(os.environ, LOCK=str(tmp_path / "bcmdhd.lock"))
    ok = subprocess.run(["bash", str(KERNEL / "fetch-bcmdhd.sh"), "--verify", str(dest)],
                        env=env, capture_output=True, text=True)
    assert ok.returncode == 0, ok.stderr
    (dest / "Makefile").write_text("edited\n")
    bad = subprocess.run(["bash", str(KERNEL / "fetch-bcmdhd.sh"), "--verify", str(dest)],
                         env=env, capture_output=True, text=True)
    assert bad.returncode != 0 and "mismatch" in bad.stderr


def test_build_verifies_source_and_vermagic():
    t = (KERNEL / "build-bcmdhd.sh").read_text()
    assert "fetch-bcmdhd.sh\" --verify" in t
    assert 'VERMAGIC="4.19.111 SMP preempt mod_unload ARMv7 p2v8"' in t


# --- the image: ours outside /lib/modules --------------------------------------

def kout(tmp_path, extra=("ak09915.ko",), insmod_only=("bcmdhd.ko",)):
    k = tmp_path / "kout"
    src = k / "modules" / "lib" / "modules" / "4.19.111"
    ko = src / "kernel/drivers/net/wireless/rockchip_wlan/rkwifi/bcmdhd/bcmdhd.ko"
    ko.parent.mkdir(parents=True)
    ko.write_text("in-tree")
    (k / "extra").mkdir()
    for f in extra:
        (k / "extra" / f).write_text("ours")
    (k / "insmod-only").mkdir()
    for f in insmod_only:
        (k / "insmod-only" / f).write_text("open-bcmdhd")
    root = tmp_path / "root"
    (root / "usr" / "lib").mkdir(parents=True)
    os.symlink("usr/lib", root / "lib")
    return k, root


def install(k, root):
    return subprocess.run(["sh", "-c", '. "$1"; install_modules "$2" "$3" 4.19.111',
                           "sh", str(OS / "lib.sh"), str(k), str(root)],
                          capture_output=True, text=True)


def test_bcmdhd_open_never_autoloads(tmp_path):
    k, root = kout(tmp_path)
    r = install(k, root)
    assert r.returncode == 0, r.stderr
    assert (root / "usr/lib/freestar/modules/bcmdhd.ko").read_text() == "open-bcmdhd"
    # Nothing named bcmdhd under /lib/modules: depmod, modprobe and SDIO
    # modalias matching can never pick ours (or the in-tree build).
    assert not [p for p in (root / "usr/lib/modules").rglob("bcmdhd*.ko")]


def test_install_refuses_bcmdhd_in_extra(tmp_path):
    k, root = kout(tmp_path, extra=("ak09915.ko", "bcmdhd.ko"))
    r = install(k, root)
    assert r.returncode != 0 and "bcmdhd" in r.stderr


def test_install_requires_the_open_bcmdhd(tmp_path):
    k, root = kout(tmp_path, insmod_only=())
    r = install(k, root)
    assert r.returncode != 0 and "insmod-only/bcmdhd.ko" in r.stderr


# --- early-modules.sh: the one-boot switch -------------------------------------

def early(tmp_path, try_text=None, fail=()):
    """Run early-modules.sh with fakes; returns (rc, calls)."""
    bin_ = tmp_path / "bin"
    bin_.mkdir(parents=True, exist_ok=True)
    calls = tmp_path / "calls"
    tryf = tmp_path / "home" / "freestar" / "try-open"
    tryf.parent.mkdir(parents=True, exist_ok=True)
    if try_text is not None:
        tryf.write_text(try_text)
    failf = tmp_path / "fail"
    failf.write_text("".join(f + "\n" for f in fail))
    # insmod records whether the p5 list still existed when it ran.
    (bin_ / "insmod").write_text(
        f'#!/bin/sh\nif [ -e "{tryf}" ]; then s=listed; else s=consumed; fi\n'
        f'echo "insmod $1 ($s)" >> "{calls}"\ngrep -qxF "$1" "{failf}" && exit 1\nexit 0\n')
    (bin_ / "modprobe").write_text(f'#!/bin/sh\necho "modprobe $*" >> "{calls}"\n')
    (bin_ / "sync").write_text(f'#!/bin/sh\necho sync >> "{calls}"\n')
    (bin_ / "wifi-fw").write_text(f'#!/bin/sh\necho "wifi-firmware $TRYOPEN" >> "{calls}"\n')
    for f in bin_.iterdir():
        f.chmod(0o755)
    env = dict(os.environ, PATH=f"{bin_}:{os.environ['PATH']}", STOCK="/stockp6",
               TRY=str(tryf), TRYOPEN=str(tmp_path / "run" / "try-open"), OPEN="/open",
               WIFI_FW=str(bin_ / "wifi-fw"))
    r = subprocess.run(["sh", str(LIB / "early-modules.sh")], env=env, capture_output=True, text=True)
    return r, (calls.read_text().splitlines() if calls.exists() else []), tryf


def test_early_modules_loads_stock_bcmdhd_otherwise(tmp_path):
    r, calls, _ = early(tmp_path)
    assert r.returncode == 0, r.stderr
    assert f"insmod /stockp6{STOCK_BCMDHD} (consumed)" in calls
    assert not any("/open/" in c for c in calls)
    r, calls, _ = early(tmp_path / "b", try_text="ak09915\n")
    assert f"insmod /stockp6{STOCK_BCMDHD} (consumed)" in calls


def test_early_modules_loads_open_bcmdhd_when_listed(tmp_path):
    r, calls, _ = early(tmp_path, try_text="ak09915\nbcmdhd\n")
    assert r.returncode == 0, r.stderr
    insmods = [c for c in calls if c.startswith("insmod")]
    assert insmods == ["insmod /open/bcmdhd.ko (consumed)"]
    # The list is handed on to the camera unit for this boot (ak09915).
    assert (tmp_path / "run" / "try-open").read_text() == "ak09915\nbcmdhd\n"


def test_try_open_is_one_shot(tmp_path):
    r, calls, tryf = early(tmp_path, try_text="bcmdhd\n")
    assert not tryf.exists()
    assert calls.index("sync") < next(i for i, c in enumerate(calls) if c.startswith("insmod"))
    # The next boot: nothing listed, stock again (and the old /run list is gone).
    (tmp_path / "calls").unlink()
    r, calls, _ = early(tmp_path)
    assert [c for c in calls if c.startswith("insmod")] == [f"insmod /stockp6{STOCK_BCMDHD} (consumed)"]
    assert not (tmp_path / "run" / "try-open").exists()


def test_open_bcmdhd_failing_falls_back_to_stock(tmp_path):
    r, calls, _ = early(tmp_path, try_text="bcmdhd\n", fail=("/open/bcmdhd.ko",))
    assert r.returncode == 0, r.stderr
    assert [c for c in calls if c.startswith("insmod")] == [
        "insmod /open/bcmdhd.ko (consumed)", f"insmod /stockp6{STOCK_BCMDHD} (consumed)"]


def test_a_list_that_cannot_be_consumed_is_ignored(tmp_path):
    # If p5's list can't be removed, honouring it would retry every boot.
    r, calls, tryf = early(tmp_path, try_text="bcmdhd\n")
    (tmp_path / "calls").unlink()
    tryf.write_text("bcmdhd\n")
    tryf.parent.chmod(0o555)
    try:
        r, calls, _ = early(tmp_path)
    finally:
        tryf.parent.chmod(0o755)
    assert [c for c in calls if c.startswith("insmod")] == [f"insmod /stockp6{STOCK_BCMDHD} (listed)"]
    assert not (tmp_path / "run" / "try-open").exists()


def test_early_modules_waits_for_home_pi():
    u = (UNITS / "freestar-early-modules.service").read_text()
    assert re.search(r"^After=.*\bhome-pi\.mount\b", u, re.M)
