# SPDX-License-Identifier: GPL-3.0-or-later
"""The dwc3 patch that obeys a role written to debugfs on the runtime path (docs/superpowers/specs/2027-01-01-usb-host-role-design.md)."""
import glob
import pathlib

ROOT = pathlib.Path(__file__).resolve().parents[2]


def patch():
    found = sorted(glob.glob(str(ROOT / "tools/kernel/patches/0006-*.patch")))
    assert found, "tools/kernel/patches/0006-*.patch does not exist"
    return pathlib.Path(found[0]).read_text()


def added():
    return "\n".join(line[1:] for line in patch().splitlines() if line.startswith("+") and not line.startswith("+++"))


def test_a_written_host_role_holds_against_cable_events():
    a = added()
    assert "dwc->role_host = mode == DWC3_GCTL_PRTCAP_HOST;" in a
    assert "dwc->desired_dr_role = dwc->role_host ? DWC3_GCTL_PRTCAP_HOST : mode;" in a
    assert "if (dwc->role_host ||" in a


def test_a_role_change_tears_down_once_and_comes_back():
    a = added()
    assert "dwc->role_asked && dwc->drd_connected" in a and "queue_work(system_freezable_wq, &dwc->drd_work);" in a
    assert "if (dwc->role_asked && !dwc->drd_connected)" in a


def test_the_patch_touches_only_the_dwc3_role_code():
    files = [line.split(" b/")[-1] for line in patch().splitlines() if line.startswith("diff --git")]
    assert files == ["drivers/usb/dwc3/core.c", "drivers/usb/dwc3/core.h", "drivers/usb/dwc3/debugfs.c"]


def test_a_written_host_role_has_usb2_link_power_management_off():
    """A Realtek adapter drops twice a second with it on (docs/validation/usb-ethernet.md)."""
    text = (ROOT / "tools/kernel/patches/0007-usb-dwc3-no-usb2-lpm-under-a-written-host-role.patch").read_text()
    assert "+	if (dwc->usb2_lpm_disable || dwc->role_host)" in text
    assert [x.split(" b/")[-1] for x in text.splitlines() if x.startswith("diff --git")] == ["drivers/usb/dwc3/host.c"]
