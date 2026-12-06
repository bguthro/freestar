# SPDX-License-Identifier: GPL-3.0-or-later
"""The Wi-Fi/BT firmware manifest (P3 Task 11).

No identical public copy of the unit's Wi-Fi firmware or nvram exists
(searched 2026-12-05 and 2026-12-06, docs/validation/updates.md; the Bluetooth
patch has one), so Freestar keeps its own copy of the unit's
files, made from stock p6 on the first boot that lacks one, in
p6:/freestar/firmware/ with a SHA256SUMS. /vendor/etc/firmware points at
/run/freestar/wifi-firmware, which early-modules points at the copy for a
boot whose try-open lists wifi-firmware, else at stock p6's /lib/firmware."""
import hashlib
import os
import re
import subprocess
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
OS = REPO / "os"
LIB = OS / "overlay" / "usr" / "lib" / "freestar"
MANIFEST = LIB / "wifi-firmware.manifest"
SCRIPT = LIB / "wifi-firmware.sh"


def entries(text):
    files, links = [], []
    for line in text.splitlines():
        w = line.split("#")[0].split()
        if not w:
            continue
        (files if w[0] == "file" else links).append(w)
    return files, links


def test_manifest_lines_are_pinned():
    files, links = entries(MANIFEST.read_text())
    names = {f[1] for f in files}
    assert {"fw_bcm43456c5_ag.bin", "nvram_ap6256.txt", "BCM4345C5.hcd"} <= names
    for kind, name, sha, size in files:
        assert re.fullmatch(r"[0-9a-f]{64}", sha), name
        assert size.isdigit(), name
    # The unit's own files (docs/validation/updates.md, OBSERVED 2026-12-05).
    fw = [f for f in files if f[1] == "fw_bcm43456c5_ag.bin"][0]
    assert fw[2] == "4e0d27ab7486d419f2e2c2ef473dad775df9a046428cf0bd2c46fbd80c5c7da9"
    assert ["link", "nvram.txt", "nvram_ap6256.txt"] in links


def test_bluetooth_patch_names_its_public_source():
    """2026-12-06: the unit's BCM4345C5.hcd is byte-identical to the public one
    in LineageOS' android_hardware_amlogic_kernel-modules_dhd-driver at
    b002bfa0 (docs/validation/updates.md). The manifest says so, and no longer
    claims that no public copy of any of the files exists."""
    text = MANIFEST.read_text()
    line = [l for l in text.splitlines() if l.startswith("file BCM4345C5.hcd")][0]
    assert "b002bfa0372e842ffd0a0a55e8f17b828ab23907" in text
    assert "public" in line.lower()
    assert "No public copy of these exists" not in text
    # The Wi-Fi firmware and nvram still have no identical public copy.
    for name in ("fw_bcm43456c5_ag.bin", "nvram_ap6256.txt"):
        l = [x for x in text.splitlines() if x.startswith(f"file {name}")][0]
        assert "public" not in l.lower(), name


# --- wifi-firmware.sh ----------------------------------------------------------

def sha(b):
    return hashlib.sha256(b).hexdigest()


def setup(tmp_path, stock_files=None, manifest_files=None):
    """A fake stock p6 firmware dir, a /freestar dir, and a manifest."""
    stock_files = stock_files if stock_files is not None else {
        "fw_bcm43456c5_ag.bin": b"firmware", "nvram_ap6256.txt": b"nvram", "BCM4345C5.hcd": b"bt"}
    manifest_files = manifest_files if manifest_files is not None else stock_files
    stock = tmp_path / "stock" / "lib" / "firmware"
    stock.mkdir(parents=True)
    for n, b in stock_files.items():
        (stock / n).write_bytes(b)
    os.symlink("nvram_ap6256.txt", stock / "nvram.txt")
    (stock / "unrelated.bin").write_bytes(b"not copied")
    m = tmp_path / "manifest"
    m.write_text("".join(f"file {n} {sha(b)} {len(b)}\n" for n, b in manifest_files.items())
                 + "link nvram.txt nvram_ap6256.txt\n")
    sysd = tmp_path / "system"
    sysd.mkdir()
    return {"STOCK": str(tmp_path / "stock"), "SYSTEM": str(sysd), "MANIFEST": str(m),
            "LINK": str(tmp_path / "run" / "wifi-firmware"),
            "TRYOPEN": str(tmp_path / "run" / "try-open")}


def run(env):
    return subprocess.run(["sh", str(SCRIPT)], env=dict(os.environ, **env), capture_output=True,
                          text=True)


def copy_dir(env):
    return Path(env["SYSTEM"]) / "firmware"


def test_first_boot_copies_the_units_files(tmp_path):
    env = setup(tmp_path)
    r = run(env)
    assert r.returncode == 0, r.stderr
    d = copy_dir(env)
    assert (d / "fw_bcm43456c5_ag.bin").read_bytes() == b"firmware"
    assert (d / "BCM4345C5.hcd").read_bytes() == b"bt"
    assert os.readlink(d / "nvram.txt") == "nvram_ap6256.txt"
    assert not (d / "unrelated.bin").exists()
    sums = (d / "SHA256SUMS").read_text()
    assert f"{sha(b'nvram')}  nvram_ap6256.txt" in sums
    # Not trying: Wi-Fi still reads stock p6's files.
    assert os.readlink(env["LINK"]) == str(Path(env["STOCK"]) / "lib" / "firmware")


def test_trying_points_at_the_copy(tmp_path):
    env = setup(tmp_path)
    Path(env["TRYOPEN"]).parent.mkdir(parents=True)
    Path(env["TRYOPEN"]).write_text("bcmdhd\nwifi-firmware\n")
    r = run(env)
    assert r.returncode == 0, r.stderr
    assert os.readlink(env["LINK"]) == str(copy_dir(env))
    assert "wifi-firmware: ours" in r.stdout


def test_a_unit_file_that_differs_from_the_manifest_is_kept_and_logged(tmp_path):
    # Another unit or firmware release: its own files are what its stock
    # driver uses, so they are copied, and the difference is reported.
    env = setup(tmp_path, manifest_files={"fw_bcm43456c5_ag.bin": b"other", "nvram_ap6256.txt": b"nvram",
                                          "BCM4345C5.hcd": b"bt"})
    r = run(env)
    assert r.returncode == 0, r.stderr
    assert (copy_dir(env) / "fw_bcm43456c5_ag.bin").read_bytes() == b"firmware"
    assert "fw_bcm43456c5_ag.bin differs from the manifest" in r.stderr


def test_a_missing_stock_file_means_no_copy(tmp_path):
    env = setup(tmp_path, stock_files={"fw_bcm43456c5_ag.bin": b"firmware", "nvram_ap6256.txt": b"nvram"},
                manifest_files={"fw_bcm43456c5_ag.bin": b"firmware", "nvram_ap6256.txt": b"nvram",
                                "BCM4345C5.hcd": b"bt"})
    Path(env["TRYOPEN"]).parent.mkdir(parents=True)
    Path(env["TRYOPEN"]).write_text("wifi-firmware\n")
    r = run(env)
    assert r.returncode == 0, r.stderr
    assert not copy_dir(env).exists()
    assert not list(Path(env["SYSTEM"]).iterdir())  # no half-made copy left
    assert os.readlink(env["LINK"]) == str(Path(env["STOCK"]) / "lib" / "firmware")


def test_a_damaged_copy_is_made_again(tmp_path):
    env = setup(tmp_path)
    run(env)
    (copy_dir(env) / "nvram_ap6256.txt").write_bytes(b"damaged")
    Path(env["TRYOPEN"]).parent.mkdir(parents=True, exist_ok=True)
    Path(env["TRYOPEN"]).write_text("wifi-firmware\n")
    r = run(env)
    assert r.returncode == 0, r.stderr
    assert (copy_dir(env) / "nvram_ap6256.txt").read_bytes() == b"nvram"
    assert os.readlink(env["LINK"]) == str(copy_dir(env))


def test_a_good_copy_is_left_alone(tmp_path):
    env = setup(tmp_path)
    run(env)
    before = (copy_dir(env) / "SHA256SUMS").stat().st_mtime_ns
    os.utime(copy_dir(env) / "SHA256SUMS", ns=(1, 1))
    r = run(env)
    assert r.returncode == 0, r.stderr
    assert (copy_dir(env) / "SHA256SUMS").stat().st_mtime_ns == 1  # not rewritten


def test_an_unwritable_system_dir_falls_back_to_stock(tmp_path):
    env = setup(tmp_path)
    Path(env["TRYOPEN"]).parent.mkdir(parents=True)
    Path(env["TRYOPEN"]).write_text("wifi-firmware\n")
    Path(env["SYSTEM"]).chmod(0o555)
    try:
        r = run(env)
    finally:
        Path(env["SYSTEM"]).chmod(0o755)
    assert r.returncode == 0, r.stderr
    assert os.readlink(env["LINK"]) == str(Path(env["STOCK"]) / "lib" / "firmware")


# --- wiring --------------------------------------------------------------------

def test_vendor_firmware_follows_run_link():
    b = (OS / "build.sh").read_text()
    assert 'ln -s /run/freestar/wifi-firmware "$1"/vendor/etc/firmware' in b
    assert "stock-p6/lib/firmware \"$1\"/vendor" not in b


def test_early_modules_sets_firmware_before_loading_wifi():
    t = (LIB / "early-modules.sh").read_text()
    fw = t.index("wifi-firmware.sh}\"")
    assert fw < t.index('insmod "$OPEN/bcmdhd.ko"') and fw < t.index('insmod "$STOCK_BCMDHD"')
    assert fw > t.index('mv "$TRYOPEN.new" "$TRYOPEN"')  # after the try-open list is in /run
