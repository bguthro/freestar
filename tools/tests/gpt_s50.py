"""The S50 eMMC GPT, built in code: the stock partition layout, no captured image.

Only the uboot and rootfs PARTUUIDs are the unit values (the tests assert them); the other GUIDs are made up.
"""
import struct
import uuid
import zlib

_LAYOUT = [("uboot", 16384, 24575), ("misc", 24576, 32767), ("boot", 32768, 163839),
           ("recovery", 163840, 229375), ("pi", 229376, 1277951), ("rootfs", 1277952, 11763711),
           ("swap", 11763712, 15958015), ("seestar\0grow", 15958016, 122159040)]
_UUIDS = {"uboot": "b750e44e-833f-4a30-c38c-b117241d84d4", "rootfs": "614e0000-0000-4b53-8000-1d2800005999"}


def _build() -> bytes:
    entries = bytearray(128 * 128)
    for i, (name, first, last) in enumerate(_LAYOUT):
        unique = uuid.UUID(_UUIDS[name]) if name in _UUIDS else uuid.UUID(int=i + 1)
        struct.pack_into("<16s16sQQQ72s", entries, i * 128, uuid.UUID(int=0x100).bytes_le, unique.bytes_le,
                         first, last, 0, name.encode("utf-16-le"))
    header = bytearray(struct.pack("<8sIIIIQQQQ16sQIII", b"EFI PART", 0x10000, 92, 0, 0, 1, 122159103, 34,
                                   122159070, uuid.UUID(int=0x200).bytes_le, 2, 128, 128, zlib.crc32(entries)))
    struct.pack_into("<I", header, 16, zlib.crc32(header))
    mbr = bytearray(512)
    struct.pack_into("<B3sB3sII", mbr, 446, 0, b"\0\0\0", 0xEE, b"\0\0\0", 1, 0xFFFFFFFF)
    mbr[510:] = b"\x55\xaa"
    return bytes(mbr + header.ljust(512, b"\0") + entries)


GPT = _build()
