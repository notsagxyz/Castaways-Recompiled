"""Name and group the samples of castaway_profile.txt (written with CASTAWAY_PROFILE=1), or the slow
frame stacks of castaway_hitches.txt (CASTAWAY_HITCH_TRACE=1).

usage: python gameprof.py PROFILE [--exe CastawaysRecompiled.exe] [--symbols symbols.txt]
                          [--min-window N] [--top N] [--threads N]

The executable's symbols come from llvm-nm and ntdll's exports from llvm-readobj (both from the
llvm-mingw toolchain in toolchain/, or from PATH). --symbols takes the decomp's symbols.txt so that
translated functions (func_XXXXXXXX) also show the game's own name. Windows before --min-window
(the boot) are skipped. For the game thread it prints the share of samples per category (translated
game code, runtime and HLE, GX/Aurora, waiting) and its top functions; for the next busiest threads
(by samples not spent waiting) it prints their busy share and top functions, and at the end the busy
samples of all threads per module. The profiler keeps only the top 60 addresses per window for
threads other than the game thread, so their busy shares are lower bounds.
"""
import argparse
import bisect
import collections
import os
import re
import shutil
import subprocess

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


def tool(name):
    local = os.path.join(ROOT, 'toolchain', 'llvm-mingw', 'bin', name + '.exe')
    return local if os.path.exists(local) else shutil.which(name)


def run(args):
    return subprocess.run(args, capture_output=True, text=True, errors='replace', check=True).stdout


class Module:
    """Sorted (offset, name) table of one module, offsets relative to the image base."""

    def __init__(self, entries):
        self.entries = sorted(entries)
        self.keys = [e[0] for e in self.entries]

    def name(self, offset):
        i = bisect.bisect_right(self.keys, offset) - 1
        return self.entries[i][1] if i >= 0 else '?'


def load_exe(path):
    base = int(re.search(r'ImageBase: (0x[0-9A-Fa-f]+)', run([tool('llvm-readobj'), '--file-headers', path])).group(1), 16)
    entries = []
    for line in run([tool('llvm-nm'), '--defined-only', path]).splitlines():
        parts = line.split(' ', 2)
        if len(parts) == 3 and parts[1] in 'tT':
            entries.append((int(parts[0], 16) - base, parts[2]))
    return Module(entries)


def load_exports(path):
    text = run([tool('llvm-readobj'), '--coff-exports', path])
    entries = [(int(rva, 16), name) for name, rva in re.findall(r'Name: (\S+)\s+RVA: (0x[0-9A-Fa-f]+)', text)]
    return Module(entries)


def load_guest_names(path):
    names = {}
    if path:
        with open(path, encoding='utf-8', errors='replace') as f:
            for line in f:
                m = re.match(r'(\S+) = \.text:0x([0-9A-F]{8});', line)
                if m:
                    names[m.group(2)] = m.group(1)
    return names


def category(name):
    if name.startswith('func_'):
        return 'translated game code'
    # A thread blocked in the kernel shows the system call stub it entered: waits, sleeps, blocking
    # pipe reads and win32u's message waits.
    if (re.match(r'ntdll!(Zw|Nt)(Wait|Delay|RemoveIoCompletion|ReadFile)|ntdll!RtlSleepCond', name) or
            'Sleep' in name or name == 'win32u.dll'):
        return 'waiting'
    if re.match(r'ntdll!(Zw|Nt)(Alert|SetEvent|ReleaseSemaphore)', name):
        return 'waking other threads'
    if re.search(r'aurora|Aurora|GX|gx_|Gx|HleFifo|DisplayList|Texture|Vtx|wgpu|dawn|Dawn', name):
        return 'GX / Aurora'
    if name.startswith(('d3d12', 'D3D12', 'nvwgf', 'nvgpu', 'dxgi', 'win32u', 'gdi32', 'nvd3d')):
        return 'graphics driver / OS'
    if re.search(r'Invoke|Dispatch|Thunk|ppc|Ppc|PPC|Memory::|MemoryInline', name):
        return 'dispatch / memory glue'
    if name.startswith('ntdll!') or name.startswith(('KERNEL', 'kernel', 'ucrt', 'msvcrt')):
        return 'OS / C runtime'
    return 'runtime and HLE'


def report_hitches(text, name, top):
    """castaway_hitches.txt: per slow frame, the functions on most sampled stacks and the last stack."""
    for block in text.split('=== HITCH ')[1:]:
        frame = block.split()[0].split('=')[1]
        samples = []
        for sample in block.split('--- SAMPLE ')[1:]:
            lines = sample.splitlines()
            at_ms = float(re.search(r'at_ms=([\d.]+)', lines[0]).group(1))
            samples.append((at_ms, [name(line.split(' ', 1)[1]) for line in lines[1:] if ' ' in line]))
        if not samples:
            continue
        inclusive = collections.Counter()
        for _, stack in samples:
            inclusive.update(set(stack))
        print(f'\n=== hitch at frame {frame} (frametimes.csv data row): {len(samples)} samples, '
              f'stuck for at least {samples[-1][0]:.0f} ms')
        print('  functions on the most samples:')
        for n, c in inclusive.most_common(top):
            print(f'  {c:4d}/{len(samples)} {n[:120]}')
        print('  last sample, innermost first:')
        for n in samples[-1][1]:
            print(f'    {n[:120]}')


def main():
    parser = argparse.ArgumentParser(description='Summarize castaway_profile.txt or castaway_hitches.txt.')
    parser.add_argument('profile')
    parser.add_argument('--exe', default=os.path.join(ROOT, 'native-build', 'CastawaysRecompiled.exe'))
    parser.add_argument('--symbols', help="the decomp's config/R42P69/symbols.txt")
    parser.add_argument('--min-window', type=int, default=6)
    parser.add_argument('--top', type=int, default=20)
    parser.add_argument('--threads', type=int, default=4)
    args = parser.parse_args()

    exe = load_exe(args.exe)
    ntdll = load_exports(os.path.join(os.environ.get('SystemRoot', r'C:\Windows'), 'System32', 'ntdll.dll'))
    guest = load_guest_names(args.symbols)
    exe_name = os.path.basename(args.exe)

    def name(address):
        module, offset = address.rsplit('+', 1)
        offset = int(offset, 16)
        if module == exe_name:
            n = exe.name(offset)
            m = re.match(r'func_([0-9A-F]{8})', n)
            if m and m.group(1) in guest:
                n += ' ' + guest[m.group(1)][:70]
            return n
        if module.lower() == 'ntdll.dll':
            return 'ntdll!' + ntdll.name(offset)
        return module

    with open(args.profile, encoding='utf-8', errors='replace') as f:
        text = f.read()
    if '=== HITCH ' in text:
        report_hitches(text, name, args.top)
        return
    windows = text.split('=== WINDOW ')[1:]
    windows = [w for w in windows if int(w.split()[0]) >= args.min_window]

    threads = collections.defaultdict(lambda: {'samples': 0, 'functions': collections.Counter(), 'game': False})
    for window in windows:
        for block in window.split('--- THREAD ')[1:]:
            lines = block.splitlines()
            header = lines[0]
            tid = header.split()[0]
            thread = threads[tid]
            thread['game'] = thread['game'] or ' game' in header
            thread['samples'] += int(re.search(r'samples=(\d+)', header).group(1))
            for line in lines[1:]:
                count, address = line.split(' ', 1)
                thread['functions'][name(address)] += int(count)

    def busy(thread):
        return sum(c for n, c in thread['functions'].items() if category(n) != 'waiting')

    def module_of(n):
        if n.startswith('ntdll!'):
            return 'ntdll.dll'
        return n if n.lower().endswith('.dll') else exe_name

    print(f'{len(windows)} windows of 10 s')
    ordered = sorted(threads.items(), key=lambda item: (not item[1]['game'], -busy(item[1])))
    for tid, thread in ordered[:args.threads]:
        total = thread['samples']
        label = 'game thread' if thread['game'] else 'thread'
        print(f'\n=== {label} {tid}: {total} samples, {100 * busy(thread) / total:.1f}% not waiting')
        if thread['game']:
            categories = collections.Counter()
            for n, c in thread['functions'].items():
                categories[category(n)] += c
            for cat, c in categories.most_common():
                print(f'  {100 * c / total:5.1f}% {cat}')
        print('  --- top functions:')
        for n, c in thread['functions'].most_common(args.top):
            print(f'  {100 * c / total:5.2f}% {n[:120]}')

    modules = collections.Counter()
    for thread in threads.values():
        for n, c in thread['functions'].items():
            if category(n) != 'waiting':
                modules[module_of(n)] += c
    period = max(t['samples'] for t in threads.values())
    print('\n=== busy samples per module, all threads (1.00 = one core busy the whole time)')
    for module, c in modules.most_common(12):
        print(f'  {c / period:5.2f} {module}')


if __name__ == '__main__':
    main()
