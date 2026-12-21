"""Verify and same-length patch a Rockchip FIT boot image (S50 boot.img layout).

The stock boot.img is an external-data FIT: a small FDT header lists
/images/{fdt,kernel,resource}, each with data-position, data-size and a
hash { algo = "sha256"; value } node; the payloads follow. `resource` is an
RSCE image whose 512-byte ENTR records each carry a SHA-1 of their data at
+224. See docs/validation/secure-boot.md.

Patching never re-serializes anything: the edit is same-length, and hash
values are fixed-size, so every change is an in-place byte overwrite.
"""
from __future__ import annotations

import argparse
import hashlib
import struct
import sys
from dataclasses import dataclass
from pathlib import Path

FDT_MAGIC = 0xD00DFEED
_BEGIN, _END, _PROP, _NOP, _FDT_END = 1, 2, 3, 4, 9
_ENTR_SIZE = 512
_SHA1_AT, _BLOCK_AT, _SIZE_AT = 224, 260, 264
_DTB_ENTRY = "rk-kernel.dtb"
_ZIMAGE_MAGIC_AT, _ZIMAGE_MAGIC = 0x24, 0x016F2818  # ARM zImage header (little-endian)


@dataclass
class FitImage:
    name: str
    data_position: int
    data_size: int
    hash_algo: str
    hash_value_offset: int  # absolute file offset of hash/value bytes
    hash_value_size: int = 0
    position_offset: int = -1  # absolute file offset of the data-position value
    size_offset: int = -1  # absolute file offset of the data-size value


@dataclass
class RsceEntry:
    name: str
    data_offset: int  # relative to the resource blob
    size: int
    sha1_offset: int  # relative to the resource blob


def _walk(img: bytes):
    """Yield (path, prop_name, value_offset, value_len) for every property.

    Any malformation (bad offsets, truncation, unbalanced nodes) raises ValueError.
    """
    try:
        yield from _walk_unchecked(img)
    except (struct.error, IndexError) as e:
        raise ValueError(f"malformed FIT header: {e}") from None


def _walk_unchecked(img: bytes):
    if len(img) < 40 or struct.unpack_from(">I", img, 0)[0] != FDT_MAGIC:
        raise ValueError("not a FIT image (no FDT magic at offset 0)")
    _, total, off_struct, off_strings = struct.unpack_from(">IIII", img, 0)
    if total > len(img):
        raise ValueError("FIT header truncated")
    if not (40 <= off_struct < total and 40 <= off_strings <= total):
        raise ValueError("malformed FIT header: offsets outside the header")
    img = img[:total]  # never let the walker read into the payloads
    p, path = off_struct, []
    while True:
        tok = struct.unpack_from(">I", img, p)[0]
        p += 4
        if tok == _BEGIN:
            end = img.find(b"\0", p)
            if end < 0:
                raise ValueError("malformed FIT header: unterminated node name")
            path.append(img[p:end].decode(errors="replace"))
            p = (end + 4) & ~3
        elif tok == _END:
            if not path:
                raise ValueError("malformed FIT header: unbalanced END_NODE")
            path.pop()
        elif tok == _PROP:
            ln, nameoff = struct.unpack_from(">II", img, p)
            p += 8
            s = off_strings + nameoff
            e = img.find(b"\0", s)
            if e < 0 or p + ln > len(img):
                raise ValueError("malformed FIT header: bad property")
            yield "/".join(path), img[s:e].decode(errors="replace"), p, ln
            p = (p + ln + 3) & ~3
        elif tok == _NOP:
            continue
        elif tok == _FDT_END:
            return
        else:
            raise ValueError(f"bad FDT token {tok} at {p - 4:#x}")


def _image_nodes(img: bytes) -> set[str]:
    """Names of every /images/<name> node, whatever form its data takes."""
    return {path.split("/")[2] for path, _, _, _ in _walk(img)
            if len(path.split("/")) == 3 and path.split("/")[1] == "images"}


def fit_images(img: bytes) -> dict[str, FitImage]:
    """External-data images (data-position + data-size) by name. Images with
    embedded `data` or `data-offset` are not listed; see _image_nodes."""
    props: dict[str, dict[str, tuple[int, int]]] = {}
    for path, name, off, ln in _walk(img):
        props.setdefault(path, {})[name] = (off, ln)
    out: dict[str, FitImage] = {}
    for path, pr in props.items():
        parts = path.split("/")
        if len(parts) != 3 or parts[1] != "images":
            continue
        nm = parts[2]
        if "data-position" not in pr or "data-size" not in pr:
            continue
        pos = struct.unpack_from(">I", img, pr["data-position"][0])[0]
        size = struct.unpack_from(">I", img, pr["data-size"][0])[0]
        h = props.get(f"{path}/hash", {})
        algo = ""
        if "algo" in h:
            o, ln = h["algo"]
            algo = img[o:o + ln].rstrip(b"\0").decode(errors="replace")
        vo, vl = h.get("value", (-1, 0))
        if pr["data-position"][1] != 4 or pr["data-size"][1] != 4:
            raise ValueError(f"{nm}: data-position/data-size are not 32-bit")
        out[nm] = FitImage(nm, pos, size, algo, vo, vl, pr["data-position"][0], pr["data-size"][0])
    if not out:
        raise ValueError("FIT has no /images with external data")
    return out


def rsce_entries(res: bytes) -> list[RsceEntry]:
    if res[:4] != b"RSCE":
        raise ValueError("resource is not an RSCE image")
    out, off = [], _ENTR_SIZE
    while off + _ENTR_SIZE <= len(res) and res[off:off + 4] == b"ENTR":
        name = res[off + 4:off + _SHA1_AT].split(b"\0")[0].decode(errors="replace")
        blk, size = struct.unpack_from("<II", res, off + _BLOCK_AT)
        out.append(RsceEntry(name, blk * 512, size, off + _SHA1_AT))
        off += _ENTR_SIZE
    return out


def _resource(img: bytes, imgs: dict[str, FitImage]) -> tuple[int, bytes] | None:
    r = imgs.get("resource")
    if r is None:
        return None
    return r.data_position, img[r.data_position:r.data_position + r.data_size]


def verify_boot_image(img: bytes) -> list[str]:
    """Return problems (empty list = every FIT hash and RSCE SHA-1 matches)."""
    problems: list[str] = []
    imgs = fit_images(img)
    for im in imgs.values():
        end = im.data_position + im.data_size
        if end > len(img):
            problems.append(f"{im.name}: data runs past end of file")
            continue
        if im.hash_algo != "sha256" or im.hash_value_size != 32:
            problems.append(f"{im.name}: hash algo {im.hash_algo!r} is not sha256")
            continue
        want = img[im.hash_value_offset:im.hash_value_offset + 32]
        if hashlib.sha256(img[im.data_position:end]).digest() != want:
            problems.append(f"{im.name}: sha256 mismatch")
    rs = _resource(img, imgs)
    if rs is not None:
        _, res = rs
        for e in rsce_entries(res):
            data = res[e.data_offset:e.data_offset + e.size]
            if len(data) != e.size:
                problems.append(f"resource/{e.name}: data runs past resource end")
            elif hashlib.sha1(data).digest() != res[e.sha1_offset:e.sha1_offset + 20]:
                problems.append(f"resource/{e.name}: sha1 mismatch")
    return problems


def patch_bootargs(img: bytes, old: bytes, new: bytes) -> bytes:
    """Same-length replace `old` in the FIT fdt and the RSCE rk-kernel.dtb,
    then rewrite the RSCE SHA-1 and the fdt/resource sha256 values."""
    bad = verify_boot_image(img)
    if bad:
        raise ValueError("input image does not verify: " + "; ".join(bad))
    if len(old) != len(new):
        raise ValueError("old and new must be the same length")
    if not old:
        raise ValueError("old must not be empty")
    imgs = fit_images(img)
    if "fdt" not in imgs or "resource" not in imgs:
        raise ValueError("FIT lacks an fdt or resource image")
    f = imgs["fdt"]
    r_pos, res = _resource(img, imgs)
    dtb = next((e for e in rsce_entries(res) if e.name == _DTB_ENTRY), None)
    if dtb is None:
        raise ValueError(f"resource has no {_DTB_ENTRY} entry")

    def count(lo: int, hi: int) -> int:
        return img[lo:hi].count(old)

    d_lo = r_pos + dtb.data_offset
    in_fdt = count(f.data_position, f.data_position + f.data_size)
    in_dtb = count(d_lo, d_lo + dtb.size)
    total = img.count(old)
    if in_fdt != 1 or in_dtb != 1 or total != 2:
        raise ValueError(
            f"old must occur exactly once in fdt and once in {_DTB_ENTRY} and nowhere else "
            f"(found fdt={in_fdt}, {_DTB_ENTRY}={in_dtb}, whole file={total})")

    out = bytearray(img)
    for lo, hi in ((f.data_position, f.data_position + f.data_size), (d_lo, d_lo + dtb.size)):
        i = img.index(old, lo, hi)
        out[i:i + len(old)] = new
    new_dtb = bytes(out[d_lo:d_lo + dtb.size])
    out[r_pos + dtb.sha1_offset:r_pos + dtb.sha1_offset + 20] = hashlib.sha1(new_dtb).digest()
    for im in (f, imgs["resource"]):
        data = bytes(out[im.data_position:im.data_position + im.data_size])
        out[im.hash_value_offset:im.hash_value_offset + 32] = hashlib.sha256(data).digest()
    result = bytes(out)
    after = verify_boot_image(result)
    if after:  # pragma: no cover - internal consistency guard
        raise ValueError("patched image failed verification: " + "; ".join(after))
    return result


def replace_image(img: bytes, name: str, data: bytes, *, total_size: int | None = None,
                  check_format: bool = True) -> bytes:
    """Replace one FIT image's payload, re-laying out the payloads (in their
    original order, 512-byte aligned) and rewriting every data-position,
    data-size and sha256 in place. Pads with zeros to `total_size` if given.

    Refuses: a `kernel` payload that isn't an ARM zImage (unless check_format
    is False); images with embedded or data-offset data, which the re-layout
    would not move; and non-zero bytes after the last payload, which the
    re-layout would drop."""
    bad = verify_boot_image(img)
    if bad:
        raise ValueError("input image does not verify: " + "; ".join(bad))
    imgs = fit_images(img)
    if name not in imgs:
        raise ValueError(f"FIT has no image named {name!r} (has: {', '.join(sorted(imgs))})")
    other = _image_nodes(img) - set(imgs)
    if other:
        raise ValueError("FIT has images without external data (data-position), which a "
                         f"re-layout could overwrite: {', '.join(sorted(other))}")
    if check_format and name == "kernel":
        magic = (struct.unpack_from("<I", data, _ZIMAGE_MAGIC_AT)[0]
                 if len(data) >= _ZIMAGE_MAGIC_AT + 4 else None)
        if magic != _ZIMAGE_MAGIC:
            raise ValueError("kernel payload is not an ARM zImage (no magic 0x016F2818 at 0x24)")
    last_end = max(i.data_position + i.data_size for i in imgs.values())
    if img[last_end:].strip(b"\0"):
        raise ValueError(f"non-zero data after the last payload (from {last_end:#x}); "
                         "a re-layout would drop it")
    order = sorted(imgs.values(), key=lambda i: i.data_position)
    start = order[0].data_position
    out = bytearray(img[:start])
    for im in order:
        payload = data if im.name == name else img[im.data_position:im.data_position + im.data_size]
        pos = len(out)
        out.extend(payload)
        out.extend(b"\0" * (-len(out) % 512))
        struct.pack_into(">I", out, im.position_offset, pos)
        struct.pack_into(">I", out, im.size_offset, len(payload))
        out[im.hash_value_offset:im.hash_value_offset + 32] = hashlib.sha256(payload).digest()
    if total_size is not None:
        if len(out) > total_size:
            raise ValueError(f"result ({len(out)} bytes) exceeds total size {total_size}")
        out.extend(b"\0" * (total_size - len(out)))
    result = bytes(out)
    after = verify_boot_image(result)
    if after:  # pragma: no cover - internal consistency guard
        raise ValueError("replaced image failed verification: " + "; ".join(after))
    return result


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(prog="python -m freestar_recovery.bootimage")
    sub = ap.add_subparsers(dest="cmd", required=True)
    v = sub.add_parser("verify", help="check every FIT sha256 and RSCE SHA-1")
    v.add_argument("image")
    p = sub.add_parser("patch", help="same-length bootargs edit with hashes recomputed")
    p.add_argument("src")
    p.add_argument("dst")
    p.add_argument("--old", required=True)
    p.add_argument("--new", required=True)
    r = sub.add_parser("replace", help="replace one image's payload, re-laying out the rest")
    r.add_argument("src")
    r.add_argument("dst")
    r.add_argument("--image", required=True)
    r.add_argument("--data", required=True)
    r.add_argument("--total-size", type=int,
                   help="pad the result to this many bytes, and refuse to exceed it "
                        "(default: the input's length; 0 = no padding or limit)")
    r.add_argument("--no-format-check", action="store_true",
                   help="accept a kernel payload that isn't an ARM zImage")
    a = ap.parse_args(argv)
    try:
        if a.cmd == "verify":
            problems = verify_boot_image(Path(a.image).read_bytes())
            for pr in problems:
                print(pr, file=sys.stderr)
            print("OK" if not problems else f"{len(problems)} problem(s)")
            return 0 if not problems else 1
        if a.cmd == "replace":
            src = Path(a.src).read_bytes()
            total = len(src) if a.total_size is None else (a.total_size or None)
            out = replace_image(src, a.image, Path(a.data).read_bytes(), total_size=total,
                                check_format=not a.no_format_check)
        else:
            out = patch_bootargs(Path(a.src).read_bytes(), a.old.encode(), a.new.encode())
        Path(a.dst).write_bytes(out)
        print(f"wrote {a.dst} ({len(out)} bytes), sha256 {hashlib.sha256(out).hexdigest()}")
        return 0
    except (ValueError, OSError) as e:
        print(f"error: {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
