"""Makes the solver's star table (`daemons/solver/data/stars.csv`) from the HYG database: the stars with a proper name, Bayer letter or
Flamsteed number down to magnitude 7, named as stock's labels name them.

    python -m solver.build_stars hyg_v44.csv[.gz] ../daemons/solver/data/stars.csv
"""
import csv
import gzip
import sys

LIMIT_MAG = 7.0
GREEK = dict(zip("Alp Bet Gam Del Eps Zet Eta The Iot Kap Lam Mu Nu Xi Omi Pi Rho Sig Tau Ups Phi Chi Psi Ome".split(), "αβγδεζηθικλμνξοπρστυφχψω"))


def designation(row):
    """`ι Ori / 44 Ori`: the Bayer letter and the Flamsteed number, whichever the star has."""
    parts = []
    if row["bayer"]:
        letter, _, number = row["bayer"].partition("-")
        # Stock numbers components as θ1, not superscript
        parts.append(f"{GREEK.get(letter, letter)}{number} {row['con']}")
    if row["flam"]:
        parts.append(f"{row['flam']} {row['con']}")
    return " / ".join(parts)


def table(rows):
    """(proper, designation, ra_deg, dec_deg, mag), brightest first, one row per name."""
    out, seen = [], set()
    for row in sorted(rows, key=lambda r: float(r["mag"])):
        name = (row["proper"], designation(row))
        mag = float(row["mag"])
        if row["id"] == "0" or mag > LIMIT_MAG or not any(name) or name in seen:
            continue
        seen.add(name)
        out.append((*name, f"{float(row['ra']) * 15:.5f}", f"{float(row['dec']):.5f}", f"{mag:.2f}"))
    return out


def main(source, dest):
    opener = gzip.open if source.endswith(".gz") else open
    with opener(source, "rt", encoding="utf-8", newline="") as f:
        rows = table(csv.DictReader(f))
    with open(dest, "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f, delimiter=";", lineterminator="\n")
        w.writerow(("Proper", "Designation", "RA", "Dec", "Mag"))
        w.writerows(rows)
    print(f"{len(rows)} stars")


if __name__ == "__main__":
    main(*sys.argv[1:])
