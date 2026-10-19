#!/usr/bin/env python3
"""Remap the runtime's MKWii-specific guest addresses to The Sims 2: Castaway (R42P69).

The wiicompiled runtime binds its HLE (OS/GX/DVD/AX/...) to guest addresses taken from
Mario Kart Wii. For Castaway those addresses point at unrelated code, so every hook is
remapped by symbol name:

    MKWii address -> name (projects/mkwii/MAP.txt) -> Castaway name -> address
                                                     (Castaway/config/R42P69/symbols.txt)

Rewritten in runtime/src and runtime/include:
  * registration macros (PPC_NATIVE_OVERRIDE[_VOID], REGISTER_NATIVE_FUNCTION[_AS],
    REGISTER_TRANSLATED_FUNCTION, GX_FATAL_STUB): remapped when the target maps; otherwise
    renamed to a *_UNMAPPED no-op macro so the translator no longer excludes (and replaces)
    whatever Castaway code happens to live at the MKWii address.
  * func_XXXXXXXX / gx_stub_XXXXXXXX identifiers and 0xXXXXXXXX constants that map.
Anything that cannot be mapped is listed in remap_report.txt.

Lines containing "castaway-native" are left untouched. Run once on a clean MKWii tree:
the script refuses to run twice (Castaway addresses could collide with MKWii ones).
"""
import argparse
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
STAMP = HERE / ".remap_applied"

# MAP.txt uses "Module::name"; the Castaway decomp uses the SDK's C names.
SDK_PREFIXES = {
    "AI", "AR", "ARQ", "AX", "AXFX", "BTE", "CARD", "DB", "DSP", "DVD", "ESP", "EXI", "GX",
    "HBM", "IPC", "ISFS", "KPAD", "MEM", "MTX", "NAND", "NWC24", "OS", "PAD", "PPC", "SC",
    "SI", "STM", "TPL", "USB", "VI", "WENC", "WPAD", "WUD", "VF", "CX", "NET", "SO",
}

MACRO_RE = re.compile(
    r"\b(?P<macro>PPC_NATIVE_OVERRIDE(?:_VOID)?|GX_FATAL_STUB)\s*\(\s*(?P<addr>[0-9A-Fa-f]{8})\b"
    r"|\b(?P<macro2>REGISTER_NATIVE_FUNCTION(?:_AS)?|REGISTER_TRANSLATED_FUNCTION)\s*\(\s*0x(?P<addr2>[0-9A-Fa-f]{8})\b")
IDENT_RE = re.compile(r"\b(?P<pre>func_|gx_stub_)(?P<addr>[0-9A-Fa-f]{8})\b")
CONST_RE = re.compile(r"\b0x(?P<addr>8[0-9A-Fa-f]{7})(?P<suf>u|U)?\b")
MACRO_DEFINE_RE = re.compile(r"^\s*#\s*define\b")


def load_mkw_map(path):
    names = {}
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        parts = line.split(None, 1)
        if len(parts) != 2 or parts[1].startswith("0x"):
            continue
        names[int(parts[0], 16)] = parts[1].strip()
    return names


def load_castaway_symbols(path):
    by_name, by_addr = {}, {}
    sym_re = re.compile(r"^(\S+) = \.?(\w+):0x([0-9A-Fa-f]+);(?:\s*//\s*(.*))?")
    for line in path.read_text(encoding="utf-8").splitlines():
        m = sym_re.match(line)
        if not m:
            continue
        name, addr, meta = m.group(1), int(m.group(3), 16), m.group(4) or ""
        kind = "function" if "type:function" in meta else "object"
        by_name.setdefault(name, (addr, kind))
        by_addr.setdefault(addr, name)
    return by_name, by_addr


def candidates(mkw_name):
    """Castaway spellings of a MAP.txt name, most specific first."""
    out = [mkw_name]
    if "::" in mkw_name:
        parts = mkw_name.split("::")
        if parts[0] == "RVL" and len(parts) > 1:
            parts = parts[1:]
            out.append("::".join(parts))
        if len(parts) > 2:  # NAND::Private::CreateAsync -> NANDPrivateCreateAsync
            out.append("".join(parts))
        ns, leaf = parts[0], parts[-1]
        if ns in SDK_PREFIXES or ns.startswith("__"):
            if leaf.startswith("__"):
                out.append("__" + ns + leaf[2:])
                out.append(ns + leaf)
            else:
                out.append(ns + leaf)
                out.append("__" + ns + leaf)
            out.append(leaf)
        out.append("_".join(parts))
    return out


class Remapper:
    def __init__(self, mkw_names, cw_by_name):
        self.mkw_names = mkw_names
        self.cw_by_name = cw_by_name
        self.cache = {}
        self.claims = {}  # castaway addr -> first MKWii addr hooked there

    def hook_target(self, mkw_addr):
        """Like lookup(), but a Castaway address may back only one hook: MAP.txt
        has duplicate names (inlined GXEnd copies, ...), and two registrations
        at one address would collide."""
        cw, mkw_name, cw_name = self.lookup(mkw_addr)
        if cw is not None and self.claims.setdefault(cw, mkw_addr) != mkw_addr:
            return None, mkw_name, None
        return cw, mkw_name, cw_name

    def lookup(self, mkw_addr):
        """Return (castaway_addr, mkw_name, castaway_name) or (None, mkw_name, None)."""
        if mkw_addr in self.cache:
            return self.cache[mkw_addr]
        mkw_name = self.mkw_names.get(mkw_addr)
        result = (None, mkw_name, None)
        if mkw_name:
            for cand in candidates(mkw_name):
                if cand in self.cw_by_name:
                    result = (self.cw_by_name[cand][0], mkw_name, cand)
                    break
        self.cache[mkw_addr] = result
        return result


def fmt_like(template, value):
    s = f"{value:08X}"
    return s.lower() if template == template.lower() and any(c.isalpha() for c in template) else s


def process(text, rel, remap, report):
    out_lines = []
    changed = False
    for lineno, line in enumerate(text.splitlines(keepends=True), 1):
        if "castaway-native" in line or MACRO_DEFINE_RE.match(line):
            out_lines.append(line)
            continue
        new = line
        unmapped_macro_addrs = set()
        produced = set()  # Castaway addresses written on this line; never remap them again

        # Registration macros first: decide per address whether the line is kept.
        for m in MACRO_RE.finditer(line):
            addr_s = m.group("addr") or m.group("addr2")
            macro = m.group("macro") or m.group("macro2")
            cw, mkw_name, cw_name = remap.hook_target(int(addr_s, 16))
            key = (rel, lineno, macro, addr_s)
            if cw is None:
                unmapped_macro_addrs.add(addr_s.lower())
                report["unmapped_hooks"].append((*key, mkw_name))
            else:
                report["mapped_hooks"].append((*key, mkw_name, cw_name, cw))

        def sub_macro(m):
            addr_s = m.group("addr") or m.group("addr2")
            macro = m.group("macro") or m.group("macro2")
            cw, _, _ = remap.hook_target(int(addr_s, 16))
            text_ = m.group(0)
            if cw is None:
                return text_.replace(macro, macro + "_UNMAPPED", 1)
            produced.add(cw)
            return text_[: len(text_) - len(addr_s)] + fmt_like(addr_s, cw)

        new = MACRO_RE.sub(sub_macro, new)

        def sub_ident(m):
            addr_s = m.group("addr")
            cw, mkw_name, _ = remap.lookup(int(addr_s, 16))
            if cw is None:
                if addr_s.lower() not in unmapped_macro_addrs:
                    report["unmapped_refs"].add((rel, m.group(0), mkw_name))
                return m.group(0)
            produced.add(cw)
            return m.group("pre") + fmt_like(addr_s, cw)

        new = IDENT_RE.sub(sub_ident, new)

        def sub_const(m):
            addr_s = m.group("addr")
            if int(addr_s, 16) in produced:
                return m.group(0)
            cw, mkw_name, _ = remap.lookup(int(addr_s, 16))
            if cw is None:
                report["unmapped_consts"].add((rel, "0x" + addr_s, mkw_name))
                return m.group(0)
            return "0x" + fmt_like(addr_s, cw) + (m.group("suf") or "")

        new = CONST_RE.sub(sub_const, new)

        if new != line:
            changed = True
        out_lines.append(new)
    return "".join(out_lines), changed


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--castaway-symbols", default=str(ROOT.parent / "Castaway/config/R42P69/symbols.txt"))
    ap.add_argument("--mkw-map", default=str(ROOT / "projects/mkwii/MAP.txt"))
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--force", action="store_true", help="ignore the already-applied stamp")
    args = ap.parse_args()

    if STAMP.exists() and not args.force and not args.dry_run:
        sys.exit(f"remap already applied ({STAMP}); restore runtime/ from git before re-running")

    remap = Remapper(load_mkw_map(Path(args.mkw_map)), load_castaway_symbols(Path(args.castaway_symbols))[0])
    report = {"mapped_hooks": [], "unmapped_hooks": [], "unmapped_refs": set(), "unmapped_consts": set()}

    files = [p for d in ("runtime/src", "runtime/include") for p in (ROOT / d).rglob("*")
             if p.suffix in (".cpp", ".h", ".inc", ".hpp", ".c")]
    touched = 0
    for path in sorted(files):
        rel = path.relative_to(ROOT).as_posix()
        raw = path.read_bytes()
        text = raw.decode("utf-8")
        new, changed = process(text, rel, remap, report)
        if changed:
            touched += 1
            if not args.dry_run:
                path.write_bytes(new.encode("utf-8"))

    lines = []
    mh, uh = report["mapped_hooks"], report["unmapped_hooks"]
    lines.append(f"hooks mapped: {len(mh)}  hooks disabled (no Castaway match): {len(uh)}  files changed: {touched}")
    lines.append("")
    lines.append("== MAPPED HOOKS (file:line macro mkw_addr mkw_name -> castaway_name @ addr) ==")
    for rel, ln, macro, a, mn, cn, cw in mh:
        lines.append(f"{rel}:{ln} {macro} {a} {mn} -> {cn} @ {cw:08X}")
    lines.append("")
    lines.append("== DISABLED HOOKS (no Castaway equivalent found) ==")
    for rel, ln, macro, a, mn in uh:
        lines.append(f"{rel}:{ln} {macro} {a} {mn}")
    lines.append("")
    lines.append("== UNMAPPED func_/gx_stub_ REFERENCES (still MKWii addresses) ==")
    for rel, ident, mn in sorted(report["unmapped_refs"]):
        lines.append(f"{rel} {ident} {mn}")
    lines.append("")
    lines.append("== UNMAPPED 0x8xxxxxxx CONSTANTS (MKWii data/code; review by hand) ==")
    for rel, c, mn in sorted(report["unmapped_consts"]):
        lines.append(f"{rel} {c} {mn or '?'}")
    (HERE / "remap_report.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(lines[0])
    print(f"unmapped refs: {len(report['unmapped_refs'])}  unmapped consts: {len(report['unmapped_consts'])}")
    print(f"report: {HERE / 'remap_report.txt'}")
    if not args.dry_run:
        STAMP.write_text("applied\n", encoding="utf-8")


if __name__ == "__main__":
    main()
