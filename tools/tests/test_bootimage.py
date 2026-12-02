import hashlib

import pytest

from seestar_recovery.bootimage import (fit_images, main, patch_bootargs, rsce_entries,
                                        verify_boot_image)
from tests.fitbuilder import build_fdt, make_boot_image

OLD = b"earlycon=uart8250,mmio32,0xff570000"
NEW = b"earlycon=uart8250,mmio32,0xFF570000"


def _dtb(bootargs=OLD + b" console=ttyFIQ0 ro rootwait"):
    return build_fdt({"model": b"test\0", "chosen": {"bootargs": bootargs + b"\0"}})


def _img(kernel=b"K" * 3000, dtb=None):
    return make_boot_image(dtb or _dtb(), kernel, b"L" * 700)


def _flip(img: bytes, at: int) -> bytes:
    b = bytearray(img)
    b[at] ^= 0xFF
    return bytes(b)


def test_fit_images_reads_positions_and_hashes():
    img = _img()
    imgs = fit_images(img)
    assert set(imgs) == {"fdt", "kernel", "resource"}
    k = imgs["kernel"]
    assert img[k.data_position:k.data_position + k.data_size] == b"K" * 3000
    assert all(i.hash_algo == "sha256" for i in imgs.values())
    assert img[k.hash_value_offset:k.hash_value_offset + 32] == hashlib.sha256(b"K" * 3000).digest()


def test_rsce_entries_layout():
    img = _img()
    r = fit_images(img)["resource"]
    res = img[r.data_position:r.data_position + r.data_size]
    ents = rsce_entries(res)
    assert [e.name for e in ents] == ["rk-kernel.dtb", "logo.bmp"]
    d = ents[0]
    assert res[d.data_offset:d.data_offset + d.size] == _dtb()
    assert res[d.sha1_offset:d.sha1_offset + 20] == hashlib.sha1(_dtb()).digest()


def test_verify_clean_image():
    assert verify_boot_image(_img()) == []


def test_verify_detects_payload_change():
    img = _img()
    k = fit_images(img)["kernel"]
    problems = verify_boot_image(_flip(img, k.data_position + 10))
    assert len(problems) == 1 and "kernel" in problems[0]


def test_verify_detects_rsce_sha1_mismatch():
    img = _img()
    r = fit_images(img)["resource"]
    d = rsce_entries(img[r.data_position:r.data_position + r.data_size])[0]
    problems = verify_boot_image(_flip(img, r.data_position + d.data_offset + 5))
    joined = " ".join(problems)
    assert "rk-kernel.dtb" in joined and "resource" in joined


def test_verify_flags_non_sha256_algo():
    img = _img()
    i = img.index(b"sha256\0")  # first hash/algo value in the header
    bad = img[:i] + b"sha1\0\0\0" + img[i + 7:]
    assert any("sha256" in p for p in verify_boot_image(bad))


def test_patch_bootargs_roundtrip():
    img = _img()
    out = patch_bootargs(img, OLD, NEW)
    assert verify_boot_image(out) == []
    assert len(out) == len(img)
    assert out.count(NEW) == 2 and out.count(OLD) == 0
    imgs = fit_images(img)
    f, r = imgs["fdt"], imgs["resource"]
    d = rsce_entries(img[r.data_position:r.data_position + r.data_size])[0]
    allowed = set()
    for start in (img.index(OLD), img.index(OLD, img.index(OLD) + 1)):
        allowed |= set(range(start, start + len(OLD)))
    allowed |= set(range(r.data_position + d.sha1_offset, r.data_position + d.sha1_offset + 20))
    for h in (f, r):
        allowed |= set(range(h.hash_value_offset, h.hash_value_offset + 32))
    diffs = {i for i in range(len(img)) if img[i] != out[i]}
    assert diffs and diffs <= allowed


def test_patch_refuses_length_change():
    with pytest.raises(ValueError, match="same length"):
        patch_bootargs(_img(), OLD, NEW + b" ")


def test_patch_refuses_extra_occurrence():
    with pytest.raises(ValueError, match="exactly"):
        patch_bootargs(_img(kernel=b"K" * 100 + OLD + b"K" * 100), OLD, NEW)


def test_patch_refuses_unverified_input():
    img = _img()
    k = fit_images(img)["kernel"]
    with pytest.raises(ValueError, match="does not verify"):
        patch_bootargs(_flip(img, k.data_position + 1), OLD, NEW)


def test_cli_verify_exit_codes(tmp_path):
    good = tmp_path / "good.img"
    good.write_bytes(_img())
    bad = tmp_path / "bad.img"
    img = _img()
    bad.write_bytes(_flip(img, fit_images(img)["kernel"].data_position))
    assert main(["verify", str(good)]) == 0
    assert main(["verify", str(bad)]) == 1


def test_cli_patch(tmp_path):
    src, dst = tmp_path / "in.img", tmp_path / "out.img"
    src.write_bytes(_img())
    assert main(["patch", str(src), str(dst), "--old", OLD.decode(), "--new", NEW.decode()]) == 0
    assert verify_boot_image(dst.read_bytes()) == [] and NEW in dst.read_bytes()


@pytest.mark.parametrize("damage", ["truncated", "bad_struct_offset", "stray_end", "missing"])
def test_cli_malformed_input_is_a_clean_error(tmp_path, capsys, damage):
    img = bytearray(_img())
    path = tmp_path / "x.img"
    if damage == "truncated":
        img = img[:44]
    elif damage == "bad_struct_offset":
        import struct as _s
        _s.pack_into(">I", img, 8, 0x7FFFFFF0)
    elif damage == "stray_end":
        import struct as _s
        off_struct = _s.unpack_from(">I", img, 8)[0]
        _s.pack_into(">I", img, off_struct, 2)  # END_NODE where root BEGIN_NODE belongs
    if damage != "missing":
        path.write_bytes(bytes(img))
    assert main(["verify", str(path)]) == 1
    assert "error:" in capsys.readouterr().err
