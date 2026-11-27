"""Compare the builds of a perf_batch.ps1 session.

usage: python perf_compare.py BATCH

Reads perf_runs/BATCH-<config>-<round>/frametimes.csv (heavy island view: frames with 1500+
draws) and prints, per config, the average FPS of each round, their mean and the change against
the first config, plus mean 1% low, mean p99 and the worst frame. Runs whose island part is shorter
than 60 s are listed as invalid (the scene left the benchmark view). A BATCH-soak run, if present,
is summarized from its resources.csv: private bytes and dedicated VRAM at the start and the end.
"""
import csv
import glob
import os
import re
import statistics
import sys

from frametimes import load, summarize

HERE = os.path.dirname(os.path.abspath(__file__))


def island_frames(path):
    return [row[1] for row in load(path) if row[2] >= 1500]


def main():
    batch = sys.argv[1]
    runs = {}
    order = []
    for path in sorted(glob.glob(os.path.join(HERE, 'perf_runs', f'{batch}-*-*', 'frametimes.csv'))):
        tag = os.path.basename(os.path.dirname(path))
        match = re.fullmatch(re.escape(batch) + r'-(.+)-(\d+)', tag)
        if not match:
            continue
        config = match.group(1)
        if config not in runs:
            runs[config] = []
            order.append(config)
        runs[config].append((int(match.group(2)), path))

    baseline = None
    print(f'{"config":>10}  {"rounds (avg fps)":<28} {"mean":>7} {"vs first":>9} {"1% low":>7} {"p99 ms":>7} {"worst ms":>9}')
    for config in order:
        results, invalid = [], []
        for round_number, path in sorted(runs[config]):
            dts = island_frames(path)
            if sum(dts) < 60000:
                invalid.append(round_number)
                continue
            results.append(summarize(dts))
        if not results:
            print(f'{config:>10}  no valid runs (invalid rounds: {invalid})')
            continue
        mean = statistics.fmean(r['avg_fps'] for r in results)
        baseline = baseline or mean
        rounds = ' '.join(f'{r["avg_fps"]:.1f}' for r in results)
        print(f'{config:>10}  {rounds:<28} {mean:7.1f} {100 * (mean / baseline - 1):+8.1f}% '
              f'{statistics.fmean(r["low1_fps"] for r in results):7.1f} '
              f'{statistics.fmean(r["p99_ms"] for r in results):7.2f} {max(r["worst_ms"] for r in results):9.1f}'
              + (f'  invalid rounds: {invalid}' if invalid else ''))

    soak = os.path.join(HERE, 'perf_runs', f'{batch}-soak', 'resources.csv')
    if os.path.exists(soak):
        with open(soak, newline='') as f:
            rows = [r for r in csv.DictReader(f) if r['private_mb']]
        if len(rows) > 24:
            early, late = rows[12], rows[-1]  # skip the first minute of boot and loading
            print(f'soak: private {early["private_mb"]} -> {late["private_mb"]} MB, dedicated VRAM '
                  f'{early["gpu_dedicated_mb"]} -> {late["gpu_dedicated_mb"]} MB over {late["t_s"]} s')


if __name__ == '__main__':
    main()
