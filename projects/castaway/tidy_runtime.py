"""Run clang-tidy over the runtime's own sources (runtime/src, without third_party).

usage: python tidy_runtime.py [--jobs N] [--out DIR] [files...]

The runtime is built as unity files, so compile_commands.json (configure with
-DCMAKE_EXPORT_COMPILE_COMMANDS=ON) has no entry per source; this takes the flags of a runtime
unity entry, drops the precompiled-header options and checks each source on its own. Checks are
limited to likely bugs (bugprone, the static analyzer, performance), not style. Per-file output
goes to DIR (default native-build/tidy), and a summary of warnings per check is printed.
"""
import argparse
import collections
import concurrent.futures
import json
import os
import re
import shlex
import subprocess

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
CHECKS = ','.join([
    '-*',
    'bugprone-*',
    'clang-analyzer-*',
    'performance-*',
    '-bugprone-easily-swappable-parameters',
    '-bugprone-narrowing-conversions',
    '-bugprone-implicit-widening-of-multiplication-result',
    '-bugprone-reserved-identifier',
    '-bugprone-macro-parentheses',
    '-bugprone-branch-clone',
    '-performance-avoid-endl',
    '-performance-enum-size',
    '-clang-analyzer-security.insecureAPI.*',
    '-clang-analyzer-optin.performance.Padding',
    # Guest memory is addressed by computing host pointers from guest addresses by design.
    '-performance-no-int-to-ptr',
])


def runtime_flags():
    with open(os.path.join(ROOT, 'native-build', 'compile_commands.json'), encoding='utf-8') as f:
        entries = json.load(f)
    entry = next(e for e in entries if 'unity_runtime_' in e['file'])
    # POSIX splitting turns the command's \" escapes back into plain quotes; the include paths use
    # forward slashes, so no backslash is lost.
    args = (entry.get('arguments') or shlex.split(entry['command'], posix=True))[1:]
    flags = []
    i = 0
    while i < len(args):
        arg = args[i]
        following = args[i + 1] if i + 1 < len(args) else ''
        if arg in ('-o', '-MF', '-MT', '-MQ') or (arg == '-include' and 'pch' in following):
            i += 2
            continue
        if arg == '-Xclang' and following in ('-include-pch', '-include'):
            i += 4  # -Xclang -include-pch -Xclang <file>
            continue
        if arg in ('-c', '-MD', '-Winvalid-pch') or arg.endswith('.cxx'):
            i += 1
            continue
        flags.append(arg)
        i += 1
    return flags


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--jobs', type=int, default=8)
    parser.add_argument('--out', default=os.path.join(ROOT, 'native-build', 'tidy'))
    parser.add_argument('files', nargs='*')
    args = parser.parse_args()
    os.makedirs(args.out, exist_ok=True)
    files = args.files or sorted(
        os.path.join(dirpath, name)
        for dirpath, _, names in os.walk(os.path.join(ROOT, 'runtime', 'src'))
        if 'third_party' not in dirpath
        for name in names if name.endswith('.cpp'))
    flags = runtime_flags()
    tidy = os.path.join(ROOT, 'toolchain', 'llvm-mingw', 'bin', 'clang-tidy.exe')

    def check(path):
        name = os.path.relpath(path, ROOT).replace(os.sep, '_').replace('/', '_')
        result = subprocess.run([tidy, f'--checks={CHECKS}', '--quiet',
                                 '--header-filter=.*runtime[/\\](src|include)[/\\].*', path, '--', *flags],
                                capture_output=True, text=True, errors='replace')
        with open(os.path.join(args.out, name + '.txt'), 'w', encoding='utf-8') as out:
            out.write(result.stdout)
        return result.stdout

    # Header warnings repeat for every file that includes the header: count each location once.
    seen = set()
    counts = collections.Counter()
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        for output in pool.map(check, files):
            for match in re.finditer(r'^(\S+:\d+:\d+): (?:warning|error): .*\[([\w.,-]+)\]$', output, re.MULTILINE):
                if match.group(1) not in seen:
                    seen.add(match.group(1))
                    counts[match.group(2)] += 1
    print(f'{len(files)} files')
    for check_name, count in counts.most_common():
        print(f'{count:5d} {check_name}')


if __name__ == '__main__':
    main()
