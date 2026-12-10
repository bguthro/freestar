"""Compare the stock imager's request handlers with the seestar-spec control catalog.
Usage: imager_handlers.py <decompiled zwoair_imager dir> <catalog/control>. Reads only file NAMES (<addr>_<mangled symbol>.c):
a handler is a file-static function `_ZL<len><name>R4JSeq...`. No function body is read or copied."""
import re, sys
from pathlib import Path

def handlers(d):
    out = {}
    for f in Path(d).iterdir():
        m = re.match(r"^[0-9a-f]+__ZL(\d+)([A-Za-z0-9_]+?)R4JSeq", f.name)
        if m and len(m.group(2)) == int(m.group(1)): out[m.group(2)] = f.name[:8]
    return out

def main(dec, cat):
    h = handlers(dec)
    c = {p.stem for p in Path(cat, "methods").glob("*.yaml")}
    both, only_c, only_h = sorted(c & set(h)), sorted(c - set(h)), sorted(set(h) - c)
    print(f"handlers {len(h)}; catalog {len(c)}; in both {len(both)}; catalog only {len(only_c)}; handler only {len(only_h)}\n")
    print("Catalog methods with no imager handler (relayed to the guider, or built under another name):\n" + ", ".join(f"`{n}`" for n in only_c) + "\n")
    print("Imager handlers with no catalog method (undocumented in the spec):\n" + ", ".join(f"`{n}` @0x{h[n]}" for n in only_h))

if __name__ == "__main__": main(*sys.argv[1:3])
