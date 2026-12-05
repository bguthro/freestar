# SPDX-License-Identifier: GPL-3.0-or-later
"""A release's manifest.json and its Ed25519 signature (manifest.sig)."""
from __future__ import annotations

import json
from dataclasses import dataclass, field

FORMAT = 1


@dataclass(frozen=True)
class Manifest:
    version: str
    files: dict[str, str] = field(default_factory=dict)
    model: str = "Seestar S50"
    arch: str = "armhf"
    kernel_release: str = "4.19.111"
    format: int = FORMAT

    def to_bytes(self) -> bytes:
        """Canonical JSON: sorted keys, no spaces, one trailing newline."""
        d = {"format": self.format, "version": self.version, "model": self.model,
             "arch": self.arch, "kernel_release": self.kernel_release,
             "files": dict(sorted(self.files.items()))}
        return (json.dumps(d, sort_keys=True, separators=(",", ":")) + "\n").encode()

    @classmethod
    def from_bytes(cls, b: bytes) -> "Manifest":
        try:
            d = json.loads(b)
        except (ValueError, UnicodeDecodeError) as e:
            raise ValueError(f"manifest is not JSON: {e}") from None
        if not isinstance(d, dict) or d.get("format") != FORMAT:
            raise ValueError("manifest: not format 1")
        try:
            files = d["files"]
            m = cls(version=d["version"], files=dict(files), model=d["model"], arch=d["arch"],
                    kernel_release=d["kernel_release"], format=d["format"])
        except (KeyError, TypeError, ValueError) as e:
            raise ValueError(f"manifest: missing or bad field {e}") from None
        if not all(isinstance(x, str) for x in (m.version, m.model, m.arch, m.kernel_release)) or \
                not all(isinstance(k, str) and isinstance(v, str) for k, v in m.files.items()):
            raise ValueError("manifest: bad field types")
        return m


def sign(data: bytes, key_pem: bytes) -> bytes:
    from cryptography.hazmat.primitives import serialization
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
    key = serialization.load_pem_private_key(key_pem, password=None)
    if not isinstance(key, Ed25519PrivateKey):
        raise ValueError("release key is not Ed25519")
    return key.sign(data)


def verify(data: bytes, sig: bytes, pub_pem: bytes) -> bool:
    from cryptography.exceptions import InvalidSignature
    from cryptography.hazmat.primitives import serialization
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
    try:
        key = serialization.load_pem_public_key(pub_pem)
    except (ValueError, TypeError):
        return False
    if not isinstance(key, Ed25519PublicKey):
        return False
    try:
        key.verify(sig, data)
    except InvalidSignature:
        return False
    return True
