"""Statistics of a bias or dark FITS frame and the comparison of Freestar's frame against stock's.

    python -m camera.compare_darks OURS.fit STOCK.fit

Prints one JSON object. Reads 16-bit FITS with BZERO, as both stock and freestar-capture write them. Needs numpy.
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

import numpy as np

HOT_SIGMAS = 6.0  # a pixel this many robust sigmas above the median is hot


class FitsError(ValueError):
    pass


def read_fits(path: Path):
    """(header dict, uint16 pixels shaped rows by columns)."""
    raw = Path(path).read_bytes()
    header, pos, done = {}, 0, False
    while not done:
        block = raw[pos : pos + 2880]
        if len(block) < 2880:
            raise FitsError(f"{path}: no END card")
        for i in range(0, 2880, 80):
            card = block[i : i + 80].decode("latin1")
            key = card[:8].strip()
            if key == "END":
                done = True
                break
            if card[8:10] == "= ":
                header[key] = card[10:].split("/")[0].strip().strip("'").strip()
        pos += 2880
    if not raw.startswith(b"SIMPLE"):
        raise FitsError(f"{path}: not FITS")
    try:
        bitpix, w, h = int(header["BITPIX"]), int(header["NAXIS1"]), int(header["NAXIS2"])
        bzero = float(header.get("BZERO", 0))
    except (KeyError, ValueError) as e:
        raise FitsError(f"{path}: bad header ({e})") from e
    if bitpix != 16:
        raise FitsError(f"{path}: BITPIX {bitpix}, not 16")
    data = np.frombuffer(raw, dtype=">i2", count=w * h, offset=pos)
    if data.size != w * h:
        raise FitsError(f"{path}: short data")
    pixels = (data.astype(np.int64) + int(bzero)).clip(0, 65535).astype(np.uint16)
    return header, pixels.reshape(h, w)


def stats(path: Path) -> dict:
    header, px = read_fits(path)
    values = px.astype(np.float64)
    median = float(np.median(values))
    robust_sigma = float(1.4826 * np.median(np.abs(values - median)))
    return {
        "shape": [int(px.shape[0]), int(px.shape[1])],
        "mean": float(values.mean()),
        "std": float(values.std()),
        "black_level": median,
        "robust_sigma": robust_sigma,
        "hot_pixels": int((values > median + HOT_SIGMAS * robust_sigma).sum()),
        "bayer": header.get("BAYERPAT"),
    }


def compare(ours: Path, stock: Path) -> dict:
    a, b = stats(ours), stats(stock)
    if a["shape"] != b["shape"]:
        return {"comparable": False, "reason": "shape", "ours": a["shape"], "stock": b["shape"]}
    return {
        "comparable": True,
        "ours": a,
        "stock": b,
        "mean_diff": a["mean"] - b["mean"],
        "black_diff": a["black_level"] - b["black_level"],
        "noise_ratio": a["robust_sigma"] / b["robust_sigma"] if b["robust_sigma"] else None,
        "hot_ours": a["hot_pixels"],
        "hot_stock": b["hot_pixels"],
    }


def main(argv=None) -> int:
    argv = sys.argv[1:] if argv is None else argv
    if len(argv) != 2:
        print("usage: python -m camera.compare_darks OURS.fit STOCK.fit", file=sys.stderr)
        return 1
    try:
        print(json.dumps(compare(Path(argv[0]), Path(argv[1])), indent=1))
    except (FitsError, OSError) as e:
        print(f"error: {e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
