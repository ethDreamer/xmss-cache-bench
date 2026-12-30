#!/usr/bin/env python3
"""Compare median times to the first verified XMSS path and VRF proof."""
import argparse
import json
from pathlib import Path
import sys


def table(title, rows):
    levels = sorted({level for *_, times in rows for level in times})
    width = max(7, max(len(row[0]) for row in rows))
    print(title)
    print(f"{'Machine':{width}}  Threads  Trials" + "".join(f"{'L'+str(lvl):>11}" for lvl in levels))
    for label, threads, trials, times in rows:
        cells = (f"{times[lvl]:11.2f}" if lvl in times else f"{'-':>11}" for lvl in levels)
        print(f"{label:{width}}  {threads:7}  {trials:6}" + "".join(cells))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reports", type=Path, nargs="+", help="JSON files from bench.py --json")
    args = parser.parse_args()
    xmss, vrf = [], []
    versions = set()
    for path in args.reports:
        try:
            run = json.loads(path.read_text(encoding="utf-8"))
            versions.add((run["version"], run["eth_xmss_vrf"]))
            for rows, results, threads in [
                (xmss, run["results"], run["threads"]),
                (vrf, run.get("vrf_results", []), 1),
            ]:
                if results:
                    times = {r["level"]: r["median_total_ms"] for r in results}
                    rows.append((run["label"] or path.stem, threads, run["trials_per_level"], times))
        except (OSError, ValueError, KeyError, TypeError) as exc:
            parser.error(f"{path}: invalid benchmark report ({exc})")
    if len(versions) > 1:
        print("Warning: benchmark or eth-xmss-vrf versions differ", file=sys.stderr)
    if xmss:
        table("Median time to first verified XMSS path (ms)", xmss)
    if vrf:
        table("Median time to first verified VRF proof (ms)", vrf)


if __name__ == "__main__":
    main()
