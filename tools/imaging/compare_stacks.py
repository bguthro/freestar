"""Compares a Freestar stack with stock's stack of the same sub-frames.

    python -m imaging.compare_stacks OURS.fit STOCK.fit

Prints one JSON object: shapes, per-plane level and noise, the red-to-green and blue-to-green ratios, how many stars each
has, how many match, the median offset of matched stars in pixels, and the signal-to-noise ratio ours/stock on the
brightest matched stars; and, when the frames differ in rotation or framing, an `aligned` block with the rotation,
shift, matches and residual after a rigid fit. Needs numpy and sep (the solver extra). Reads the 16-bit, three-plane FITS both write.
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

import numpy as np

MATCH_PX = 3.0
BRIGHTEST = 50
APERTURE_PX = 4.0
DETECT_SIGMAS = 5.0
# The signal-to-noise ratio is taken on mid-brightness stars: stock's flux in this band (the aperture sum, background removed)
# and a peak below the second number. Brighter stars are left out because stock's stacks are not linear there (on the
# same sub-frames, stock's bright stars come out several times brighter than a linear debayer and mean gives; the faint
# ones agree within about 15%), and saturated cores are split into pieces by the detector.
FLUX_BAND = (300.0, 5000.0)
UNSATURATED_PEAK = 40000.0


def _usable(fb_i, pb_i, pa_j) -> bool:
    return FLUX_BAND[0] <= fb_i <= FLUX_BAND[1] and pb_i < UNSATURATED_PEAK and pa_j < UNSATURATED_PEAK


class FitsError(ValueError):
    pass


def read_planes(path: Path):
    """(header dict, float32 array shaped planes by rows by columns); a two-axis file is one plane."""
    raw = Path(path).read_bytes()
    if not raw.startswith(b"SIMPLE"):
        raise FitsError(f"{path}: not FITS")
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
    try:
        bitpix, w, h = int(header["BITPIX"]), int(header["NAXIS1"]), int(header["NAXIS2"])
        n = int(header.get("NAXIS3", 1))
        bzero = float(header.get("BZERO", 0))
    except (KeyError, ValueError) as e:
        raise FitsError(f"{path}: bad header ({e})") from e
    if bitpix != 16:
        raise FitsError(f"{path}: BITPIX {bitpix}, not 16")
    data = np.frombuffer(raw, dtype=">i2", count=w * h * n, offset=pos)
    if data.size != w * h * n:
        raise FitsError(f"{path}: short data")
    planes = (data.astype(np.float32) + bzero).reshape(n, h, w)
    return header, planes


def _plane_stats(p: np.ndarray) -> dict:
    median = float(np.median(p))
    return {"median": median, "robust_sigma": float(1.4826 * np.median(np.abs(p - median)))}


def _stars(img: np.ndarray):
    """Star centers and signal-to-noise on a luma image: (x, y, flux, snr, peak) arrays, brightest first."""
    import sep

    img = np.ascontiguousarray(img, dtype=np.float32)
    bkg = sep.Background(img, bw=64, bh=64)
    sub = img - bkg.back()
    rms = float(np.median(bkg.rms()))
    found = sep.extract(sub, DETECT_SIGMAS, err=bkg.rms(), minarea=5)
    x, y = found["x"], found["y"]
    flux, _, _ = sep.sum_circle(sub, x, y, APERTURE_PX)
    snr = flux / (rms * np.sqrt(np.pi * APERTURE_PX**2))
    order = np.argsort(-flux)
    return x[order], y[order], flux[order], snr[order], found["peak"][order]


def align(xa, ya, xb, yb, tol=2.0, top=40, near=200):
    """The rotation and shift that carry stock's stars (xb, yb) onto ours (xa, ya), or None.

    Tries every pair of stock's brightest `top` stars against every pair of ours with the same separation, scores each by
    how many of the brightest `near` stars land within `tol` pixels, and refines the best by a least-squares fit over
    its matches. Lists are brightest first. Returns rotation (degrees), shift (pixels), the match count and the
    median residual after the fit."""
    na, nb = min(xa.size, near), min(xb.size, near)
    if na < 3 or nb < 3:
        return None
    A = np.stack([xa[:na], ya[:na]], axis=1)
    B = np.stack([xb[:nb], yb[:nb]], axis=1)
    ta, tb = min(top, na), min(top, nb)
    best = (0, None)
    for i in range(tb):
        for j in range(i + 1, tb):
            vb = B[j] - B[i]
            sep = float(np.hypot(*vb))
            if sep < 20:
                continue
            for k in range(ta):
                for l in range(ta):
                    if k == l:
                        continue
                    va = A[l] - A[k]
                    if abs(float(np.hypot(*va)) - sep) > tol:
                        continue
                    th = np.arctan2(va[1], va[0]) - np.arctan2(vb[1], vb[0])
                    c, s = np.cos(th), np.sin(th)
                    R = np.array([[c, -s], [s, c]])
                    t = A[k] - R @ B[i]
                    moved = B @ R.T + t
                    d = np.hypot(moved[:, None, 0] - A[None, :, 0], moved[:, None, 1] - A[None, :, 1])
                    score = int((d.min(axis=1) <= tol).sum())
                    if score > best[0]:
                        best = (score, (R, t))
    if best[1] is None or best[0] < 3:
        return None
    R, t = best[1]
    for _ in range(3):  # refine on the matches, then match again
        moved = B @ R.T + t
        d = np.hypot(moved[:, None, 0] - A[None, :, 0], moved[:, None, 1] - A[None, :, 1])
        jj = d.argmin(axis=1)
        keep = d[np.arange(nb), jj] <= tol
        if keep.sum() < 3:
            return None
        P, Q = B[keep], A[jj[keep]]
        pm, qm = P.mean(axis=0), Q.mean(axis=0)
        u, _, vt = np.linalg.svd((P - pm).T @ (Q - qm))
        R = (u @ vt).T
        if np.linalg.det(R) < 0:
            return None
        t = qm - R @ pm
    moved = B @ R.T + t
    d = np.hypot(moved[:, None, 0] - A[None, :, 0], moved[:, None, 1] - A[None, :, 1])
    jj = d.argmin(axis=1)
    keep = d[np.arange(nb), jj] <= tol
    return {
        "rotation_deg": float(np.degrees(np.arctan2(R[1, 0], R[0, 0]))),
        "shift_px": [float(t[0]), float(t[1])],
        "matched": int(keep.sum()),
        "residual_median_px": float(np.median(d[np.arange(nb), jj][keep])),
        "pairs": [(int(i), int(jj[i])) for i in np.nonzero(keep)[0]],
    }


def compare(ours: Path, stock: Path) -> dict:
    ho, a = read_planes(ours)
    hs, b = read_planes(stock)
    if a.shape != b.shape:
        return {"comparable": False, "reason": "shape", "ours": list(a.shape), "stock": list(b.shape)}
    out: dict = {"comparable": True, "shape": list(a.shape)}
    out["stack_count"] = {"ours": ho.get("STACKCNT"), "stock": hs.get("STACKCNT")}
    for name, p in (("ours", a), ("stock", b)):
        planes = [_plane_stats(q) for q in p]
        out[name] = {"planes": planes}
        if len(planes) == 3 and planes[1]["median"]:
            out[name]["r_over_g"] = planes[0]["median"] / planes[1]["median"]
            out[name]["b_over_g"] = planes[2]["median"] / planes[1]["median"]
    luma_a, luma_b = a.mean(axis=0), b.mean(axis=0)
    xa, ya, fa, sa, pa = _stars(luma_a)
    xb, yb, fb, sb, pb = _stars(luma_b)
    out["stars"] = {"ours": int(xa.size), "stock": int(xb.size)}
    pairs = []
    if xa.size and xb.size:
        for i in range(min(xb.size, 400)):  # stock's brightest first
            d = np.hypot(xa - xb[i], ya - yb[i])
            j = int(np.argmin(d))
            if d[j] <= MATCH_PX:
                pairs.append((i, j))
    out["matched"] = len(pairs)
    if pairs:
        dx = np.array([xa[j] - xb[i] for i, j in pairs])
        dy = np.array([ya[j] - yb[i] for i, j in pairs])
        out["offset_px"] = {"dx": float(np.median(dx)), "dy": float(np.median(dy)), "median_abs": float(np.median(np.hypot(dx, dy)))}
        top = [(i, j) for i, j in pairs if _usable(fb[i], pb[i], pa[j])][:BRIGHTEST]
        out["snr_ratio"] = float(np.median([sa[j] / sb[i] for i, j in top if sb[i] > 0])) if top else None
        out["flux_ratio"] = float(np.median([fa[j] / fb[i] for i, j in top if fb[i] > 0])) if top else None
    # Where the two stacks are framed differently (another reference frame, the sky turned between them) the plain match
    # finds few stars; the aligned match finds the rotation and shift and compares on the stars that line up.
    fit = align(xa, ya, xb, yb)
    if fit is None:
        out["aligned"] = None
    else:
        fit.pop("pairs")
        th = np.radians(fit["rotation_deg"])
        R = np.array([[np.cos(th), -np.sin(th)], [np.sin(th), np.cos(th)]])
        moved = np.stack([xb, yb], axis=1) @ R.T + np.array(fit["shift_px"])
        d = np.hypot(moved[:, None, 0] - xa[None, :], moved[:, None, 1] - ya[None, :])
        nearest = d.argmin(axis=1)
        pairs_al = [(int(i), int(nearest[i])) for i in range(xb.size) if d[i, nearest[i]] <= 2.0]
        good = [(i, j) for i, j in pairs_al if _usable(fb[i], pb[i], pa[j])][:BRIGHTEST]
        fit["snr_ratio"] = float(np.median([sa[j] / sb[i] for i, j in good if sb[i] > 0])) if good else None
        fit["flux_ratio"] = float(np.median([fa[j] / fb[i] for i, j in good if fb[i] > 0])) if good else None
        out["aligned"] = fit
    return out


def main(argv=None) -> int:
    argv = sys.argv[1:] if argv is None else argv
    if len(argv) != 2:
        print("usage: python -m imaging.compare_stacks OURS.fit STOCK.fit", file=sys.stderr)
        return 1
    try:
        print(json.dumps(compare(Path(argv[0]), Path(argv[1])), indent=1))
    except (FitsError, OSError) as e:
        print(f"error: {e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
