# SPDX-License-Identifier: GPL-3.0-or-later
"""The report generators' main(): they read a spec catalog and a firmware tree, and write one markdown file.

`strings` is replaced by a fake that answers per binary, so no firmware is needed and no ZWO content is involved."""
import io
import zipfile

import pytest

from research import command_usage as cu
from research import imager_requests as ir
from test_command_usage import make_dex


@pytest.fixture
def tree(tmp_path):
    spec = tmp_path / "spec"
    for group, methods in {"control": ["scope_park", "set_wheel_position", "never_sent"], "guider": ["loop", "dither"]}.items():
        d = spec / "catalog" / group / "methods"
        d.mkdir(parents=True)
        for m in methods:
            (d / f"{m}.yaml").write_text("x: 1\n")
        (d / "README.txt").write_text("not a method")
    (spec / "catalog" / "empty_group").mkdir()
    bin_dir = tmp_path / "fw" / "iscope/deb/out/home/pi/ASIAIR/bin"
    bin_dir.mkdir(parents=True)
    (bin_dir / "zwoair_imager").write_bytes(b"imager-bytes")
    (bin_dir / "zwoair_guider").write_bytes(b"guider-bytes")
    strings = {
        "zwoair_imager": ['{"id":1,"method":"scope_park"}', '{"method":"loop","params":[]}', '{"method":"private_call"}'],
        "zwoair_guider": ["loop", "dither", "unrelated"],
    }
    fake = lambda binary: strings[binary.name]
    return tmp_path, spec, tmp_path / "fw", fake


def test_imager_requests_main_writes_one_row_per_request_name(tree, monkeypatch, capsys):
    tmp, spec, fw, fake = tree
    monkeypatch.setattr(ir, "_strings", fake)
    out = tmp / "requests.md"
    assert ir.main(["--spec", str(spec), "--firmware", str(fw), "--out", str(out)]) == 0
    text = out.read_text()
    assert "3 request names the stock imager builds itself; 1 are registered by the stock guider" in text
    assert "| `loop` | guider (catalogued) | guider |" in text
    assert "| `scope_park` | imager or elsewhere | control |" in text
    assert "| `private_call` | imager or elsewhere | none |" in text
    assert "sha256" in text and "wrote" in capsys.readouterr().out


def test_command_usage_main_marks_the_methods_nobody_sends(tree, monkeypatch, capsys):
    tmp, spec, fw, fake = tree
    monkeypatch.setattr(cu, "_strings", fake)
    apk = tmp / "app.apk"
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        z.writestr("classes.dex", make_dex(["set_wheel_position", "dither"]))
    apk.write_bytes(buf.getvalue())
    out = tmp / "usage.md"
    assert cu.main(["--spec", str(spec), "--firmware", str(fw), "--apk", str(apk), "--out", str(out)]) == 0
    text = out.read_text()
    assert "**1 of 5**" in text, "only never_sent has no sender in either"
    assert "Unused (no sender found):" in text and "`never_sent`" in text
    assert "| `loop` | yes |  | used by the imager |" in text
    assert "| `dither` |  | yes | string in the app |" in text
    assert "control 1/3 unused" in capsys.readouterr().out
