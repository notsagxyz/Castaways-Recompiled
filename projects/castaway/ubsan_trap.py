"""Explain a UndefinedBehaviorSanitizer trap from a MKW_UBSAN build crash report.

usage: python ubsan_trap.py [BUILD_DIR]   (default native-build-ubsan)

Reads BUILD_DIR/run.err, takes the "Fault address" frame (module offset of the ud1 trap), and
prints the function, the sanitizer check the trap encodes and the source lines of the branches
that jump to it (trap mode leaves no message, only the faulting instruction).
"""
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
BIN = os.path.join(ROOT, 'toolchain', 'llvm-mingw', 'bin')
# clang's SanitizerHandler order (the ud1 displacement in trap mode).
CHECKS = ['add-overflow', 'builtin-unreachable', 'cfi-check-fail', 'divrem-overflow',
          'dynamic-type-cache-miss', 'float-cast-overflow', 'function-type-mismatch',
          'implicit-conversion', 'invalid-builtin', 'invalid-objc-cast', 'load-invalid-value',
          'missing-return', 'mul-overflow', 'negate-overflow', 'nullability-arg',
          'nullability-return', 'nonnull-arg', 'nonnull-return', 'out-of-bounds',
          'pointer-overflow', 'shift-out-of-bounds', 'sub-overflow', 'type-mismatch',
          'alignment-assumption', 'vla-bound-not-positive', 'bounds-safety']


def tool(name, *args):
    return subprocess.run([os.path.join(BIN, name + '.exe'), *args], capture_output=True, text=True,
                          errors='replace').stdout


def main():
    build = os.path.join(ROOT, sys.argv[1] if len(sys.argv) > 1 else 'native-build-ubsan')
    exe = os.path.join(build, 'CastawaysRecompiled.exe')
    report = open(os.path.join(build, 'run.err'), encoding='utf-8', errors='replace').read()
    match = re.search(r'!\? \+ 0x0 \(0x[0-9A-F]+, module\+0x([0-9A-F]+)\)', report)
    if not match:
        print('no trap frame in run.err')
        return
    base = int(re.search(r'ImageBase: (0x[0-9A-Fa-f]+)', tool('llvm-readobj', '--file-headers', exe)).group(1), 16)
    trap = base + int(match.group(1), 16)
    print(tool('llvm-symbolizer', f'--obj={exe}', hex(trap)).strip().splitlines()[0])
    function = [line for line in tool('llvm-nm', '-n', exe).splitlines()
                if line[:16].strip() and int(line.split()[0], 16) <= trap][-1].split()
    start = int(function[0], 16)
    listing = tool('llvm-objdump', '-d', '--line-numbers', f'--start-address={hex(start)}',
                   f'--stop-address={hex(trap + 8)}', exe).splitlines()
    for line in listing:
        if line.strip().startswith(f'{trap:x}:'):
            ud1 = re.search(r'ud1l\s+0x([0-9a-f]+)\(', line)
            if ud1:
                code = int(ud1.group(1), 16)
                print('check:', CHECKS[code] if code < len(CHECKS) else code)
    source = None
    sites = set()
    for line in listing:
        if line.startswith('; ') and re.search(r':\d+$', line):
            source = line[2:]
        elif re.search(rf'\bj\w+\s+0x{trap:x}\b', line) and source:
            sites.add(source)
    for site in sorted(sites):
        print('branch from', site)


if __name__ == '__main__':
    main()
