# SPDX-License-Identifier: GPL-3.0-or-later
"""freestar-usbnet: the app's Interface mode switch (docs/superpowers/specs/2027-01-01-usb-host-role-design.md)."""
import importlib.util
import pathlib

LIB = pathlib.Path(__file__).resolve().parents[2] / "os/overlay/usr/lib/freestar"
spec = importlib.util.spec_from_file_location("usbnet", LIB / "usbnet.py")
usbnet = importlib.util.module_from_spec(spec)
spec.loader.exec_module(usbnet)


class Port:
    def __init__(self):
        self.calls, self.boosting, self.outside, self.plugged, self.fault = [], False, False, False, False

    def role(self, r):
        self.calls.append(r)

    def idpullup(self, on):
        self.idpull = on

    def boost(self, on):
        self.boosting = on

    def external_power(self):
        return self.outside

    def boost_fault(self):
        return self.fault

    def device(self):
        return self.plugged


def switch(tmp_path):
    port = Port()
    return port, usbnet.Switch(port, tmp_path / "typec_mode")


def test_file_mode_by_default_touches_nothing(tmp_path):
    port, s = switch(tmp_path)
    s.tick(0)
    assert s.mode == "file" and port.calls == [] and not port.boosting


def test_net_makes_the_port_a_powered_host_and_is_kept(tmp_path):
    port, s = switch(tmp_path)
    s.set("net")
    s.tick(0)
    assert port.calls == ["host"] and port.idpull is False and port.boosting
    again_port, again = switch(tmp_path)  # a reboot
    assert again.mode == "net" and again_port.calls == ["host"]


def test_file_gives_the_port_back(tmp_path):
    port, s = switch(tmp_path)
    s.set("net")
    s.tick(0)
    s.set("file")
    assert port.calls == ["host", "device"] and port.idpull is True and not port.boosting


def test_an_empty_port_is_powered_only_briefly_and_now_and_then(tmp_path):
    port, s = switch(tmp_path)
    s.set("net")
    s.tick(0)
    s.tick(usbnet.PROBE)
    assert port.boosting
    s.tick(usbnet.PROBE + 1)
    assert not port.boosting
    s.tick(usbnet.PROBE + 2)
    assert not port.boosting
    s.tick(usbnet.PROBE + 1 + usbnet.RETRY)
    assert port.boosting


def test_a_device_keeps_the_power_and_unplugging_it_ends_it(tmp_path):
    port, s = switch(tmp_path)
    s.set("net")
    port.plugged = True
    for now in range(0, 100):
        s.tick(now)
    assert port.boosting
    port.plugged = False
    s.tick(100 + usbnet.PROBE)
    assert not port.boosting


def test_outside_power_is_never_boosted_over(tmp_path):
    port, s = switch(tmp_path)
    port.outside = True
    s.set("net")
    port.plugged = True
    s.tick(0)
    assert not port.boosting and port.calls == ["host"]


def test_a_boost_fault_switches_the_power_off_and_waits(tmp_path):
    port, s = switch(tmp_path)
    s.set("net")
    port.plugged = True
    s.tick(0)
    port.fault = True
    s.tick(1)
    assert not port.boosting
    port.fault = False
    s.tick(2)
    assert not port.boosting


def test_the_front_protocol(tmp_path):
    port, s = switch(tmp_path)
    assert usbnet.answer(s, '{"id":1,"method":"get_setting","params":{}}')["result"] == {"typec_mode": "file"}
    assert usbnet.answer(s, '{"id":2,"method":"set_setting","params":{"typec_mode":"net"}}')["result"] == 0
    assert s.mode == "net"
    assert usbnet.answer(s, '{"id":3,"method":"set_setting","params":{"typec_mode":"x"}}')["code"] == 106
    assert usbnet.answer(s, "not json")["code"] == 100


def test_a_port_that_cannot_switch_is_reported(tmp_path):
    port, s = switch(tmp_path)
    def broken(r):
        raise OSError("no such file")
    port.role = broken
    assert usbnet.answer(s, '{"id":1,"method":"set_setting","params":{"typec_mode":"net"}}')["code"] == 207
    assert s.mode == "file"


def test_the_image_installs_and_enables_it():
    root = LIB.parents[3]
    unit = (root / "overlay/etc/systemd/system/freestar-usbnet.service").read_text()
    assert "ExecStart=/usr/lib/freestar/usbnet.py" in unit and "ExecStopPost=-/usr/lib/freestar/usbnet.py --off" in unit
    assert "freestar-usbnet.service" in (root / "build.sh").read_text()
    assert (LIB / "usbnet.py").stat().st_mode & 0o111
    arp = (root / "overlay/etc/sysctl.d/60-freestar-arp.conf").read_text()
    assert "net.ipv4.conf.all.arp_ignore = 1" in arp and "net.ipv4.conf.all.arp_announce = 2" in arp
