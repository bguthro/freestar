"""Test utility: build a minimal external-data FIT boot image with an RSCE resource.

Mirrors the stock S50 boot.img layout (docs/validation/secure-boot.md): a small
FDT header with /images/{fdt,kernel,resource} (data-position, data-size,
hash { algo = "sha256"; value }) and an unsigned /configurations/conf/signature,
followed by 512-aligned payloads. The resource is RSCE: a 512-byte header, then
512-byte ENTR records (name @4, SHA-1 @224, block @260, size @264), then data.
"""
from __future__ import annotations

import hashlib
import struct

FDT_MAGIC = 0xD00DFEED


def _align(n: int, a: int = 512) -> int:
    return (n + a - 1) // a * a


def build_fdt(tree: dict) -> bytes:
    """Serialize {name: subtree-dict | bytes-value} into a flattened device tree."""
    strings = bytearray()
    str_off: dict[str, int] = {}
    struct_blk = bytearray()

    def name_off(name: str) -> int:
        if name not in str_off:
            str_off[name] = len(strings)
            strings.extend(name.encode() + b"\0")
        return str_off[name]

    def node(name: str, body: dict) -> None:
        struct_blk.extend(struct.pack(">I", 1))
        nb = name.encode() + b"\0"
        struct_blk.extend(nb + b"\0" * (_align(len(nb), 4) - len(nb)))
        for k, v in body.items():
            if isinstance(v, bytes):
                struct_blk.extend(struct.pack(">III", 3, len(v), name_off(k)))
                struct_blk.extend(v + b"\0" * (_align(len(v), 4) - len(v)))
        for k, v in body.items():
            if isinstance(v, dict):
                node(k, v)
        struct_blk.extend(struct.pack(">I", 2))

    node("", tree)
    struct_blk.extend(struct.pack(">I", 9))
    off_rsv = 40
    off_struct = off_rsv + 16
    off_strings = off_struct + len(struct_blk)
    total = off_strings + len(strings)
    hdr = struct.pack(">10I", FDT_MAGIC, total, off_struct, off_strings, off_rsv,
                      17, 16, 0, len(strings), len(struct_blk))
    return hdr + b"\0" * 16 + bytes(struct_blk) + bytes(strings)


def build_rsce(entries: list[tuple[str, bytes]]) -> bytes:
    n = len(entries)
    hdr = b"RSCE" + b"\0" * 4 + bytes([1, 1, 1, 0]) + struct.pack("<I", n)
    out = bytearray(hdr.ljust(512, b"\0"))
    blk = 1 + n
    recs, datas = [], []
    for name, data in entries:
        rec = bytearray(512)
        rec[0:4] = b"ENTR"
        rec[4:4 + len(name)] = name.encode()
        rec[224:244] = hashlib.sha1(data).digest()
        struct.pack_into("<II", rec, 260, blk, len(data))
        recs.append(bytes(rec))
        datas.append(data.ljust(_align(len(data)), b"\0"))
        blk += _align(len(data)) // 512
    for r in recs:
        out.extend(r)
    for d in datas:
        out.extend(d)
    return bytes(out)


def make_boot_image(dtb: bytes, kernel: bytes, logo: bytes, *, header_size: int = 0x600,
                    extra_images: dict | None = None) -> bytes:
    """extra_images: additional /images/<name> nodes, added to the header as given
    (for example an embedded-data image with a `data` property)."""
    resource = build_rsce([("rk-kernel.dtb", dtb), ("logo.bmp", logo)])
    payloads = [("fdt", dtb), ("kernel", kernel), ("resource", resource)]
    pos, layout = _align(header_size), []
    for name, data in payloads:
        layout.append((name, data, pos))
        pos = _align(pos + len(data))
    images = {
        name: {
            "data-size": struct.pack(">I", len(data)),
            "data-position": struct.pack(">I", p),
            "type": b"flat_dt\0" if name == "fdt" else b"kernel\0" if name == "kernel" else b"multi\0",
            "hash": {"value": hashlib.sha256(data).digest(), "algo": b"sha256\0"},
        }
        for name, data, p in layout
    }
    images.update(extra_images or {})
    tree = {
        "timestamp": struct.pack(">I", 0x650ACFF2),
        "images": images,
        "configurations": {
            "default": b"conf\0",
            "conf": {
                "fdt": b"fdt\0", "kernel": b"kernel\0", "multi": b"resource\0",
                "signature": {"algo": b"sha256,rsa2048\0", "padding": b"pss\0",
                              "key-name-hint": b"dev\0",
                              "sign-images": b"fdt\0kernel\0multi\0"},
            },
        },
    }
    header = build_fdt(tree)
    assert len(header) <= header_size, "header_size too small for test FIT"
    img = bytearray(pos)
    img[:len(header)] = header
    for _, data, p in layout:
        img[p:p + len(data)] = data
    return bytes(img)
