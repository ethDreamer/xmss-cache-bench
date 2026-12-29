#!/usr/bin/env python3
"""Compare median times to the first verified path, in milliseconds."""
import argparse
import json
from pathlib import Path
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reports", type=Path, nargs="+", help="JSON files from bench.py --json")
    args = parser.parse_args()
    rows = []
    levels = set()
    versions = set()
    for path in args.reports:
        try:
            run = json.loads(path.read_text(encoding="utf-8"))
            times = {r["level"]: r["median_total_ms"] for r in run["results"]}
            versions.add((run["version"], run["eth_xmss_vrf"]))
            rows.append((run["label"] or path.stem, run["threads"], run["trials_per_level"], times))
            levels.update(times)
        except (OSError, ValueError, KeyError, TypeError) as exc:
            parser.error(f"{path}: invalid benchmark report ({exc})")
    if len(versions) > 1:
        print("Warning: benchmark or eth-xmss-vrf versions differ", file=sys.stderr)
    levels = sorted(levels)
    width = max(7, max(len(row[0]) for row in rows))
    print("Median time to first verified path (ms)")
    print(f"{'Machine':{width}}  Threads  Trials" + "".join(f"{'L'+str(lvl):>11}" for lvl in levels))
    for label, threads, trials, times in rows:
        cells = (f"{times[lvl]:11.2f}" if lvl in times else f"{'-':>11}" for lvl in levels)
        print(f"{label:{width}}  {threads:7}  {trials:6}" + "".join(cells))


if __name__ == "__main__":
    main()
