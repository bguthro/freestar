"""Patch 0005: the bq25890 `temp` conversion is the 128-entry table the stock kernel uses, so the file reads as it does on stock.

The header is rebuilt on the host (0003's header, then 0005 applied over it), compiled and run. The expected values are the stock table's
entries at a spread of register values, including both ends.
"""
import pathlib
import subprocess
import textwrap

import pytest

ROOT = pathlib.Path(__file__).resolve().parents[2]
P3 = ROOT / "tools/kernel/patches/0003-power-bq25890-expose-temp-from-tspct.patch"
P5 = ROOT / "tools/kernel/patches/0005-power-bq25890-temp-table-as-on-stock.patch"
HEADER = "drivers/power/supply/bq25890_temp.h"


def run(tmp_path, regs):
    subprocess.run(["git", "init", "-q", str(tmp_path)], check=True)
    subprocess.run(["git", "-C", str(tmp_path), "apply", "--include=" + HEADER, str(P3)], check=True)
    subprocess.run(["git", "-C", str(tmp_path), "apply", str(P5)], check=True)
    (tmp_path / "t.c").write_text(textwrap.dedent("""
        #include <stdio.h>
        #include <stdlib.h>
        #include "drivers/power/supply/bq25890_temp.h"
        int main(int argc, char **argv) {
            for (int i = 1; i < argc; i++) {
                int c = 12345, reg = atoi(argv[i]);
                int r = bq25890_tspct_to_celsius(reg, &c);
                printf("%d %d %d\\n", reg, r, c);
            }
            return 0;
        }
    """))
    subprocess.run(["cc", "-Wall", "-Werror", "-I", str(tmp_path), "-o", str(tmp_path / "t"), str(tmp_path / "t.c")], check=True)
    out = subprocess.run([str(tmp_path / "t")] + [str(r) for r in regs], check=True, capture_output=True, text=True).stdout
    return {int(a): (int(b), int(c)) for a, b, c in (l.split() for l in out.splitlines())}


@pytest.mark.parametrize("reg,celsius", [(1, 83), (25, 62), (60, 39), (77, 28), (90, 20), (112, 2), (127, -18)])
def test_register_reads_as_on_stock(tmp_path, reg, celsius):
    assert run(tmp_path, [reg])[reg] == (0, celsius)


@pytest.mark.parametrize("reg", [0, 128, 200])
def test_no_reading_and_out_of_range_leave_the_output_alone(tmp_path, reg):
    assert run(tmp_path, [reg])[reg] == (-1, 12345)
