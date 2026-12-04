"""Compare a kernel build against the stock S50 kernel.

Stock has no /proc/config.gz, so its config is reconstructed indirectly:
- modules.builtin lists the drivers built into the kernel image;
- /proc/kallsyms lists the image's symbols (module symbols, tagged
  "[module]", are excluded).
Our build gives modules.builtin and System.map. Missing built-ins and symbols
point at config options to enable; extras point at options to drop.
"""
from __future__ import annotations

import argparse
import re
import sys
from dataclasses import dataclass
from pathlib import Path

# Symbols that differ between builds for reasons unrelated to configuration.
_NOISE = re.compile(r"^(__ksymtab|__kstrtab|__kcrctab|__crc_|\.L|__UNIQUE_ID_|__initcall_"
                    r"|__param_|__setup_|__key\.|__func__\.|CSWTCH|\$[adt])")


_TEXT_TYPES = frozenset("tTwW")


def _symbols(text: str, *, skip_modules: bool, text_only: bool = False) -> set[str]:
    out: set[str] = set()
    for line in text.splitlines():
        parts = line.split()
        if len(parts) < 3:
            continue
        if skip_modules and len(parts) >= 4 and parts[3].startswith("["):
            continue
        name = parts[2]
        if text_only and parts[1] not in _TEXT_TYPES:
            continue
        if not _NOISE.match(name):
            out.add(name)
    return out


def parse_kallsyms(text: str) -> set[str]:
    return _symbols(text, skip_modules=True)


def parse_system_map(text: str, *, text_only: bool = False) -> set[str]:
    """System.map symbols. text_only keeps code symbols (t/T/w/W), matching a
    stock /proc/kallsyms built without CONFIG_KALLSYMS_ALL."""
    return _symbols(text, skip_modules=False, text_only=text_only)


def stock_has_data_symbols(kallsyms_text: str) -> bool:
    """True if the kallsyms dump lists data symbols (d/D/b/B), meaning the stock
    kernel was built with CONFIG_KALLSYMS_ALL. A heuristic: a kernel with
    KALLSYMS_ALL always has some, one without has none."""
    return any(len(p) >= 3 and p[1] in "dDbB"
               for p in (line.split() for line in kallsyms_text.splitlines()))


def parse_builtin(text: str) -> set[str]:
    """modules.builtin lines ('kernel/<path>.ko') → '<path>'."""
    out = set()
    for line in text.splitlines():
        line = line.strip()
        if not line:
            continue
        if line.startswith("kernel/"):
            line = line[len("kernel/"):]
        out.add(line[:-3] if line.endswith(".ko") else line)
    return out


_OBJ_LINE = re.compile(r"^obj-\$\(CONFIG_([A-Z0-9_]+)\)\s*[:+]?=\s*(.*)$")


def config_symbol_for(makefile_text: str, obj_name: str) -> str | None:
    """The CONFIG_ symbol (without prefix) that builds `<obj_name>.o` in this Makefile."""
    text = makefile_text.replace("\\\n", " ")
    for line in text.splitlines():
        m = _OBJ_LINE.match(line.strip())
        if m and f"{obj_name}.o" in m.group(2).split():
            return m.group(1)
    return None


def config_actions(src: Path, missing: set[str], extra: set[str],
                   stock_modules: set[str]) -> list[tuple[str, str | None, str]]:
    """(module path, CONFIG symbol or None, 'y'|'m'|'n') for each built-in difference.

    Missing built-ins become y. Extras become m if stock ships that module as a
    .ko, else n.
    """
    out = []
    for path, want in [(p, "y") for p in sorted(missing)] + [(p, None) for p in sorted(extra)]:
        d, _, name = path.rpartition("/")
        mk = src / d / "Makefile" if d else src / "Makefile"
        sym = config_symbol_for(mk.read_text(errors="replace"), name) if mk.is_file() else None
        if want is None:
            want = "m" if path in stock_modules else "n"
        out.append((path, sym, want))
    return out


@dataclass
class Report:
    missing_builtin: set[str]
    extra_builtin: set[str]
    missing_symbols: set[str]
    extra_symbols: set[str]

    def summary(self) -> str:
        return (f"missing built-ins: {len(self.missing_builtin)}, "
                f"extra built-ins: {len(self.extra_builtin)}, "
                f"missing symbols: {len(self.missing_symbols)}, "
                f"extra symbols: {len(self.extra_symbols)}")


def compare(stock_builtin: set[str], ours_builtin: set[str],
            stock_syms: set[str], ours_syms: set[str]) -> Report:
    return Report(stock_builtin - ours_builtin, ours_builtin - stock_builtin,
                  stock_syms - ours_syms, ours_syms - stock_syms)


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(prog="python -m freestar_kernel.configdiff")
    ap.add_argument("--stock-builtin", required=True)
    ap.add_argument("--stock-kallsyms", required=True)
    ap.add_argument("--ours-builtin", required=True)
    ap.add_argument("--ours-map", required=True)
    ap.add_argument("--limit", type=int, default=0, help="max symbols listed per section (0 = all)")
    ap.add_argument("--src", help="kernel tree: print config actions for built-in differences")
    ap.add_argument("--stock-modules", help="list of stock .ko paths (as in modules.builtin) for --src")
    ap.add_argument("--stock-kallsyms-all", choices=("auto", "yes", "no"), default="auto",
                    help="whether stock was built with CONFIG_KALLSYMS_ALL (auto: guess from "
                         "data symbols in the dump)")
    a = ap.parse_args(argv)
    rd = lambda p: Path(p).read_text(errors="replace")  # noqa: E731
    stock_text = rd(a.stock_kallsyms)
    # Without CONFIG_KALLSYMS_ALL, /proc/kallsyms has code symbols only: compare like with like.
    stock_has_data = (stock_has_data_symbols(stock_text) if a.stock_kallsyms_all == "auto"
                      else a.stock_kallsyms_all == "yes")
    r = compare(parse_builtin(rd(a.stock_builtin)), parse_builtin(rd(a.ours_builtin)),
                parse_kallsyms(stock_text),
                parse_system_map(rd(a.ours_map), text_only=not stock_has_data))
    print(r.summary())
    if a.src:
        mods = parse_builtin(rd(a.stock_modules)) if a.stock_modules else set()
        print("\n## config actions")
        for path, sym, want in config_actions(Path(a.src), r.missing_builtin, r.extra_builtin, mods):
            print(f"{want} {sym or '?'} {path}")
    for title, items in (("missing built-ins", r.missing_builtin), ("extra built-ins", r.extra_builtin),
                         ("missing symbols", r.missing_symbols), ("extra symbols", r.extra_symbols)):
        listed = sorted(items)
        if a.limit:
            listed = listed[:a.limit]
        print(f"\n## {title} ({len(items)})")
        for x in listed:
            print(x)
    return 0


if __name__ == "__main__":
    sys.exit(main())
