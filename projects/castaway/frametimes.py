"""Summarize a frame time log written with CASTAWAY_FRAMETIME_LOG=1.

usage: python frametimes.py frametimes.csv [more.csv ...] [options]

Each selected stretch of frames is reported as: frame count, average FPS, 1% and 0.1% low (the FPS
of the average of the slowest 1% / 0.1% frames), 99th percentile and worst frame time, and the
number of frames over 50 ms. Rows are grouped by rain level unless --no-weather is given, because
rain changes the frame rate by about 10%.

Selection (all optional, combined):
  --from S / --to S      keep frames between S seconds after the first frame
  --last S               keep the last S seconds of each file
  --min-draws N          keep frames with at least N draws (the island has ~1950, the menu ~500)
  --max-draws N          keep frames with at most N draws
  --spikes N             also list the N slowest frames with their time
  --load                 report the save load time: from the first loading-screen frame (fewer than
                         100 draws) after the menu to the first frame with 1500 or more draws
  --json                 print one JSON object per group instead of a table
"""
import argparse
import csv
import json
import statistics


def load(path):
    """Rows of (seconds, frame ms, draws, rain, pipelines created, textures converted in the frame)."""
    rows = []
    last_pipelines = last_textures = None
    with open(path, newline='') as f:
        for r in csv.DictReader(f):
            if r['t_ms'].startswith('#'):
                print(f"{path}: {r['t_ms']}")
                continue
            pipelines = int(r.get('pipelines') or 0)
            textures = int(r.get('tex_converts') or 0)
            rows.append((float(r['t_ms']) / 1000.0, float(r['dt_ms']), int(r['draws']), int(r.get('rain') or -1),
                         pipelines - last_pipelines if last_pipelines is not None else 0,
                         textures - last_textures if last_textures is not None else 0))
            last_pipelines, last_textures = pipelines, textures
    return rows


def low_fps(sorted_dts, fraction):
    count = max(1, int(len(sorted_dts) * fraction))
    worst = sorted_dts[-count:]
    return 1000.0 / statistics.fmean(worst)


def summarize(dts):
    ordered = sorted(dts)
    total = sum(dts)
    return {
        'frames': len(dts),
        'seconds': round(total / 1000.0, 1),
        'avg_fps': round(1000.0 * len(dts) / total, 1),
        'low1_fps': round(low_fps(ordered, 0.01), 1),
        'low01_fps': round(low_fps(ordered, 0.001), 1),
        'p99_ms': round(ordered[min(len(ordered) - 1, int(len(ordered) * 0.99))], 2),
        'worst_ms': round(ordered[-1], 1),
        'over50ms': sum(1 for d in dts if d > 50.0),
    }


def load_time(rows):
    island = next((i for i, row in enumerate(rows) if row[2] >= 1500), None)
    if island is None:
        return None
    start = island
    seen_loading = False
    for i in range(island - 1, -1, -1):
        if rows[i][2] < 100:
            seen_loading = True
            start = i
        elif seen_loading and rows[i][2] >= 400:
            break
    if not seen_loading:
        return None
    return rows[start][0], rows[island][0] - rows[start][0]


def main():
    parser = argparse.ArgumentParser(description='Summarize CASTAWAY_FRAMETIME_LOG output.')
    parser.add_argument('files', nargs='+')
    parser.add_argument('--from', dest='start', type=float)
    parser.add_argument('--to', dest='end', type=float)
    parser.add_argument('--last', type=float)
    parser.add_argument('--min-draws', type=int)
    parser.add_argument('--max-draws', type=int)
    parser.add_argument('--no-weather', action='store_true')
    parser.add_argument('--spikes', type=int, default=0)
    parser.add_argument('--json', action='store_true')
    parser.add_argument('--load', action='store_true')
    args = parser.parse_args()

    groups = {}
    spikes = []
    for path in args.files:
        rows = load(path)
        if not rows:
            continue
        if args.load:
            found = load_time(rows)
            if found:
                print(f'load: {found[1]:.2f} s (loading screen at {found[0]:.2f}s) ({path})')
            else:
                print(f'load: not found ({path})')
        cutoff = rows[-1][0] - args.last if args.last is not None else None
        for t, dt, draws, rain, pipelines, textures in rows:
            if args.start is not None and t < args.start:
                continue
            if args.end is not None and t > args.end:
                continue
            if cutoff is not None and t < cutoff:
                continue
            if args.min_draws is not None and draws < args.min_draws:
                continue
            if args.max_draws is not None and draws > args.max_draws:
                continue
            key = 'all' if args.no_weather else ('clear' if rain <= 0 else f'rain{rain}')
            groups.setdefault(key, []).append(dt)
            spikes.append((dt, t, draws, rain, pipelines, textures, path))

    for key in sorted(groups):
        result = {'group': key, **summarize(groups[key])}
        if args.json:
            print(json.dumps(result))
        else:
            print(f"{key:>6}: {result['frames']:6d} frames {result['seconds']:6.1f}s  avg {result['avg_fps']:6.1f} fps  "
                  f"1% low {result['low1_fps']:6.1f}  0.1% low {result['low01_fps']:6.1f}  p99 {result['p99_ms']:6.2f} ms  "
                  f"worst {result['worst_ms']:7.1f} ms  >50ms {result['over50ms']}")
    for dt, t, draws, rain, pipelines, textures, path in sorted(spikes, reverse=True)[:args.spikes]:
        print(f"  spike {dt:8.1f} ms at {t:7.2f}s draws={draws} rain={rain} new pipelines={pipelines} "
              f"texture conversions={textures} ({path})")


if __name__ == '__main__':
    main()
