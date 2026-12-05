# SPDX-License-Identifier: GPL-3.0-or-later
"""tools/validation/drivers/boot/freestar-open-camera.sh: the boot-time loader
for the open camera drivers. The arm file covers exactly one boot; ours falls
back to stock; with no arm, stock always loads. Run with fake insmod and
modprobe commands that record their calls."""
import os
import subprocess
from pathlib import Path

import pytest

SCRIPT = Path(__file__).resolve().parent.parent / "validation" / "drivers" / "boot" / "freestar-open-camera.sh"


@pytest.fixture
def env(tmp_path):
    d = tmp_path / "open"
    d.mkdir()
    k = tmp_path / "kernel" / "drivers" / "media"
    (k / "i2c").mkdir(parents=True)
    (k / "platform" / "rockchip" / "cif").mkdir(parents=True)
    (k / "i2c" / "imx462.ko").write_text("stock-imx462")
    (k / "platform" / "rockchip" / "cif" / "video_rkcif.ko").write_text("stock-rkcif")
    calls = tmp_path / "calls"
    fail = tmp_path / "fail"  # module paths whose insmod fails, one per line
    fail.write_text("")
    bin_ = tmp_path / "bin"
    bin_.mkdir()
    (bin_ / "insmod").write_text(
        '#!/bin/sh\necho "insmod $1" >> %s\ngrep -qxF "$1" %s && exit 1\nexit 0\n' % (calls, fail))
    (bin_ / "modprobe").write_text('#!/bin/sh\necho "modprobe $*" >> %s\nexit 0\n' % calls)
    (bin_ / "modinfo").write_text('#!/bin/sh\necho "v4l2-fwnode,videobuf2-v4l2"\n')
    for f in bin_.iterdir():
        f.chmod(0o755)
    e = dict(os.environ, PATH="%s:%s" % (bin_, os.environ["PATH"]), OPEN_DIR=str(d), MEDIA_DIR=str(k),
             BOOT_ID_FILE=str(tmp_path / "boot_id"))
    (tmp_path / "boot_id").write_text("boot-A\n")
    return {"dir": d, "k": k, "calls": calls, "fail": fail, "env": e}


def run(env):
    r = subprocess.run(["sh", str(SCRIPT)], env=env["env"], capture_output=True, text=True)
    calls = env["calls"].read_text().splitlines() if env["calls"].exists() else []
    return r.returncode, calls, (env["dir"] / "boot.log").read_text()


def ours(env):
    for m in ("imx462", "video_rkcif"):
        (env["dir"] / ("%s.ko" % m)).write_text("ours-" + m)


def insmods(calls):
    return [c.split(" ", 1)[1] for c in calls if c.startswith("insmod ")]


def test_not_armed_loads_stock(env):
    ours(env)
    rc, calls, log = run(env)
    assert rc == 0
    assert insmods(calls) == [str(env["k"] / "i2c" / "imx462.ko"),
                              str(env["k"] / "platform" / "rockchip" / "cif" / "video_rkcif.ko")]
    assert "boot-A" in log and "stock" in log


def test_armed_loads_ours_and_consumes_the_arm(env):
    ours(env)
    (env["dir"] / "armed").write_text("")
    rc, calls, log = run(env)
    assert rc == 0
    assert insmods(calls) == [str(env["dir"] / "imx462.ko"), str(env["dir"] / "video_rkcif.ko")]
    assert not (env["dir"] / "armed").exists()
    # the dependencies are loaded first, by name
    assert calls.index("modprobe v4l2-fwnode") < calls.index("insmod %s" % (env["dir"] / "imx462.ko"))
    assert "ours" in log


def test_the_next_boot_is_stock_again(env):
    ours(env)
    (env["dir"] / "armed").write_text("")
    run(env)
    env["calls"].unlink()
    (Path(env["env"]["BOOT_ID_FILE"])).write_text("boot-B\n")
    rc, calls, log = run(env)
    assert insmods(calls)[0] == str(env["k"] / "i2c" / "imx462.ko")


def test_ours_failing_falls_back_to_stock(env):
    ours(env)
    (env["dir"] / "armed").write_text("")
    env["fail"].write_text(str(env["dir"] / "imx462.ko") + "\n")
    rc, calls, log = run(env)
    assert rc == 0
    assert insmods(calls)[:2] == [str(env["dir"] / "imx462.ko"), str(env["k"] / "i2c" / "imx462.ko")]
    assert "fell back to stock" in log


def test_armed_without_our_modules_loads_stock(env):
    (env["dir"] / "armed").write_text("")
    rc, calls, log = run(env)
    assert insmods(calls)[0] == str(env["k"] / "i2c" / "imx462.ko")
    assert not (env["dir"] / "armed").exists()


def test_missing_open_dir_still_loads_stock(env, tmp_path):
    env["env"]["OPEN_DIR"] = str(tmp_path / "absent")
    env["env"]["WAIT_S"] = "0"
    rc, calls, _ = run_nolog(env)
    assert rc == 0
    assert insmods(calls) == [str(env["k"] / "i2c" / "imx462.ko"),
                              str(env["k"] / "platform" / "rockchip" / "cif" / "video_rkcif.ko")]


def run_nolog(env):
    r = subprocess.run(["sh", str(SCRIPT)], env=env["env"], capture_output=True, text=True)
    return r.returncode, env["calls"].read_text().splitlines(), r.stdout


def test_waits_for_the_open_dir_to_appear(env, tmp_path):
    # OBSERVED 2026-12-04: /home/pi (fstab, nofail) was mounted at 4.3 s, after
    # rc.local had already run the loader at about 3.3 s, so the arm was missed.
    # The loader waits up to WAIT_S for the directory.
    import shutil
    import threading
    import time
    real = env["dir"]
    ours(env)
    (real / "armed").write_text("")
    hidden = tmp_path / "hidden"
    shutil.move(str(real), str(hidden))
    env["env"]["WAIT_S"] = "10"

    def mount_later():
        time.sleep(1.5)
        shutil.move(str(hidden), str(real))

    t = threading.Thread(target=mount_later)
    t.start()
    rc, calls, log = run(env)
    t.join()
    assert insmods(calls) == [str(real / "imx462.ko"), str(real / "video_rkcif.ko")]
    assert "ours" in log


def test_ours_leaves_a_boot_snapshot(env):
    # OBSERVED 2026-12-04: an armed boot loaded ours, then never reached the
    # network, with no pstore record. The loader leaves a background snapshot
    # in OPEN_DIR so the next such boot says how far it got.
    import time
    ours(env)
    (env["dir"] / "armed").write_text("")
    env["env"]["SNAP_DELAY_S"] = "0"
    run(env)
    snap = env["dir"] / "snapshot-boot-A.txt"
    for _ in range(50):
        if snap.exists() and "END" in snap.read_text():
            break
        time.sleep(0.1)
    text = snap.read_text()
    assert "uptime" in text and "END" in text


def test_stock_boot_leaves_no_snapshot(env):
    import time
    env["env"]["SNAP_DELAY_S"] = "0"
    run(env)
    time.sleep(1)
    assert not list(env["dir"].glob("snapshot-*"))
