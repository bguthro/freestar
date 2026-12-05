# SPDX-License-Identifier: GPL-3.0-or-later
"""The backup marker: freestar-backup writes /home/pi/freestar/backup-marker.json
to the scope after a verified backup, so Freestar's first install can check
that a backup of this exact unit exists (userspace design §7.3)."""
import hashlib
import json

import pytest

from freestar_recovery import cli, discover, ssh
from freestar_recovery.cli import backup_main
from freestar_recovery.manifest import BackupManifest, PartitionImage
from freestar_recovery.marker import MARKER_PATH, build_marker, marker_json, write_marker
from freestar_recovery.ssh import RunResult
from test_backup import BackupFake, _profile
from test_cli import _bundle


class MarkerFake(BackupFake):
    """BackupFake that also serves the marker write and records its payload."""

    def __init__(self, bad_sha_for=None, marker_rc=0):
        super().__init__()
        self.bad_sha_for = bad_sha_for
        self.marker_rc = marker_rc
        self.marker_writes: list[tuple[str, bytes]] = []

    def run(self, argv, *, capture=True, binary_out=None, stdin_file=None):
        cmd = " ".join(argv)
        if stdin_file is not None:
            self.calls.append(list(argv))
            self.marker_writes.append((cmd, open(stdin_file, "rb").read()))
            return RunResult(self.marker_rc, b"", b"")
        r = super().run(argv, capture=capture, binary_out=binary_out)
        if self.bad_sha_for and self.bad_sha_for in cmd and "dd if=" in cmd:
            return RunResult(0, b"", b"0" * 64 + b"  -\n")
        return r


def _manifest():
    a = PartitionImage("boot", "/dev/mmcblk0p3", "boot.img", 4, "a" * 64, "u3", 32768)
    b = PartitionImage("rootfs", "/dev/mmcblk0p6", "rootfs.img", 4, "b" * 64, "u6", 2048)
    return BackupManifest("0.1.0", "2026-12-04T00:00:00+00:00", "Seestar S50", "armv7l",
                          512, None, None, [a, b], [])


def test_build_marker_fields():
    m = _manifest()
    raw = m.to_json().encode()
    mk = build_marker(m, raw)
    assert mk["format"] == 1
    assert mk["manifest_sha256"] == hashlib.sha256(raw).hexdigest()
    assert mk["partitions"] == {"boot": "a" * 64, "rootfs": "b" * 64}
    assert mk["created_at"] == "2026-12-04T00:00:00+00:00"
    assert mk["acquisition"] == "ssh"
    assert mk["tool_version"]


def test_marker_json_is_stable():
    m = _manifest()
    raw = m.to_json().encode()
    a = marker_json(build_marker(m, raw))
    b = marker_json(build_marker(m, raw))
    assert a == b and a.endswith("\n")
    keys = list(json.loads(a).keys())
    assert keys == sorted(keys)


def test_write_marker_is_atomic():
    r = MarkerFake()
    write_marker(r, "hello\n")
    assert len(r.marker_writes) == 1
    cmd, payload = r.marker_writes[0]
    assert payload == b"hello\n"
    assert MARKER_PATH + ".tmp" in cmd
    assert cmd.index(MARKER_PATH + ".tmp") < cmd.index("mv")
    assert "mkdir -p /home/pi/freestar" in cmd


def test_write_marker_raises_on_failure():
    from freestar_recovery.marker import MarkerError
    with pytest.raises(MarkerError):
        write_marker(MarkerFake(marker_rc=1), "x\n")


def _run_backup(monkeypatch, tmp_path, fake, *extra):
    monkeypatch.setattr(ssh, "SSHRunner", lambda host, user: fake)
    monkeypatch.setattr(discover, "discover_device", lambda runner: _profile())
    return backup_main(["--user", "pi", "--out", str(tmp_path / "b"), *extra])


def test_ssh_backup_writes_marker(monkeypatch, tmp_path):
    fake = MarkerFake()
    assert _run_backup(monkeypatch, tmp_path, fake) == 0
    assert len(fake.marker_writes) == 1
    mk = json.loads(fake.marker_writes[0][1])
    written = (tmp_path / "b" / cli.MANIFEST_NAME).read_bytes()
    assert mk["manifest_sha256"] == hashlib.sha256(written).hexdigest()
    assert "rootfs" in mk["partitions"]


def test_no_marker_flag(monkeypatch, tmp_path):
    fake = MarkerFake()
    assert _run_backup(monkeypatch, tmp_path, fake, "--no-marker") == 0
    assert fake.marker_writes == []


def test_marker_not_written_when_backup_fails(monkeypatch, tmp_path):
    fake = MarkerFake(bad_sha_for="mmcblk0p6")
    assert _run_backup(monkeypatch, tmp_path, fake) == 1
    assert fake.marker_writes == []


def test_marker_failure_after_good_backup(monkeypatch, tmp_path, capsys):
    fake = MarkerFake(marker_rc=1)
    assert _run_backup(monkeypatch, tmp_path, fake) == 1
    err = capsys.readouterr().err
    assert "backup itself is fine" in err and "--write-marker" in err
    assert (tmp_path / "b" / cli.MANIFEST_NAME).is_file()


def test_write_marker_refuses_corrupt_bundle(monkeypatch, tmp_path, capsys):
    b = _bundle(tmp_path)
    (b / "rootfs.img").write_bytes(b"corrupted!!!")
    fake = MarkerFake()
    monkeypatch.setattr(ssh, "SSHRunner", lambda host, user: fake)
    assert backup_main(["--write-marker", str(b), "--user", "pi"]) == 1
    assert "rootfs.img" in capsys.readouterr().out
    assert fake.calls == []


def test_write_marker_from_good_bundle(monkeypatch, tmp_path):
    b = _bundle(tmp_path)
    fake = CidFake()  # defined below; --write-marker reads the scope's ID
    monkeypatch.setattr(ssh, "SSHRunner", lambda host, user: fake)
    assert backup_main(["--write-marker", str(b), "--user", "pi"]) == 0
    mk = json.loads(fake.marker_writes[0][1])
    assert mk["manifest_sha256"] == hashlib.sha256((b / "manifest.json").read_bytes()).hexdigest()


def test_write_marker_requires_user(tmp_path, capsys):
    assert backup_main(["--write-marker", str(tmp_path)]) == 2
    assert "--user" in capsys.readouterr().err


# --- unit identity (final review: the marker must identify the scope) -------
CID = "150100444a5444423405ab12cd34ef00\n"
UNIT = hashlib.sha256(CID.strip().encode()).hexdigest()


class CidFake(MarkerFake):
    def __init__(self, cid=CID, **kw):
        super().__init__(**kw)
        self.cid = cid

    def run(self, argv, *, capture=True, binary_out=None, stdin_file=None):
        if " ".join(argv) == "cat /sys/block/mmcblk0/device/cid":
            self.calls.append(list(argv))
            if self.cid is None:
                return RunResult(1, b"", b"No such file\n")
            return RunResult(0, self.cid.encode(), b"")
        return super().run(argv, capture=capture, binary_out=binary_out, stdin_file=stdin_file)


def test_manifest_unit_id_round_trips_and_defaults_to_none():
    m = _manifest()
    assert m.unit_id is None
    m.unit_id = UNIT
    assert BackupManifest.from_json(m.to_json()).unit_id == UNIT
    legacy = json.loads(_manifest().to_json())
    legacy.pop("unit_id", None)
    assert BackupManifest.from_json(json.dumps(legacy)).unit_id is None


def test_ssh_backup_records_unit_id_in_manifest_and_marker(monkeypatch, tmp_path):
    fake = CidFake()
    assert _run_backup(monkeypatch, tmp_path, fake) == 0
    man = json.loads((tmp_path / "b" / cli.MANIFEST_NAME).read_text())
    assert man["unit_id"] == UNIT
    assert json.loads(fake.marker_writes[0][1])["unit_id"] == UNIT
    assert CID.strip() not in (tmp_path / "b" / cli.MANIFEST_NAME).read_text()  # hash only


def test_write_marker_refuses_another_scope(monkeypatch, tmp_path, capsys):
    b = _bundle(tmp_path)
    m = json.loads((b / "manifest.json").read_text())
    m["unit_id"] = "f" * 64
    (b / "manifest.json").write_text(json.dumps(m))
    fake = CidFake()
    monkeypatch.setattr(ssh, "SSHRunner", lambda host, user: fake)
    assert backup_main(["--write-marker", str(b), "--user", "pi"]) == 1
    assert "different scope" in capsys.readouterr().err
    assert fake.marker_writes == []


def test_write_marker_same_scope(monkeypatch, tmp_path):
    b = _bundle(tmp_path)
    m = json.loads((b / "manifest.json").read_text())
    m["unit_id"] = UNIT
    (b / "manifest.json").write_text(json.dumps(m))
    fake = CidFake()
    monkeypatch.setattr(ssh, "SSHRunner", lambda host, user: fake)
    assert backup_main(["--write-marker", str(b), "--user", "pi"]) == 0
    assert json.loads(fake.marker_writes[0][1])["unit_id"] == UNIT


def test_write_marker_usb_bundle_takes_unit_id_from_scope(monkeypatch, tmp_path, capsys):
    b = _bundle(tmp_path)  # no unit_id, like a USB bundle
    fake = CidFake()
    monkeypatch.setattr(ssh, "SSHRunner", lambda host, user: fake)
    assert backup_main(["--write-marker", str(b), "--user", "pi"]) == 0
    assert json.loads(fake.marker_writes[0][1])["unit_id"] == UNIT
    assert "can't confirm" in capsys.readouterr().err


def test_write_marker_refuses_when_scope_id_unreadable(monkeypatch, tmp_path, capsys):
    b = _bundle(tmp_path)
    fake = CidFake(cid=None)
    monkeypatch.setattr(ssh, "SSHRunner", lambda host, user: fake)
    assert backup_main(["--write-marker", str(b), "--user", "pi"]) == 1
    assert fake.marker_writes == []
