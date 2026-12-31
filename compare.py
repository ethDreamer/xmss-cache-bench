#!/usr/bin/env python3
"""Compare median XMSS signing, authentication-path and VRF proof times."""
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
    xmss, vrf, signing, steady, boundary, startup = [], [], [], [], [], []
    versions = set()
    for path in args.reports:
        try:
            run = json.loads(path.read_text(encoding="utf-8"))
            versions.add((run["version"], run["eth_xmss_vrf"], run.get("xmss_signer_revision")))
            signed = [r for r in run["results"] if "signing_trials" in r]
            for rows, results, threads, field in [
                (xmss, run["results"], run["threads"], "median_total_ms"),
                (signing, signed, 1, "median_first_sign_ms"),
                (startup, signed, 1, "median_read_load_sign_ms"),
                (steady, [r for r in signed if "median_steady_sign_ms" in r], 1, "median_steady_sign_ms"),
                (boundary, [r for r in signed if "median_boundary_sign_ms" in r], 1, "median_boundary_sign_ms"),
                (vrf, run.get("vrf_results", []), 1, "median_total_ms"),
            ]:
                if results:
                    times = {r["level"]: r[field] for r in results}
                    rows.append((run["label"] or path.stem, threads, run["trials_per_level"], times))
        except (OSError, ValueError, KeyError, TypeError) as exc:
            parser.error(f"{path}: invalid benchmark report ({exc})")
    if len(versions) > 1:
        print("Warning: benchmark or eth-xmss-vrf versions differ", file=sys.stderr)
    if signing:
        table("Median first XMSS signature on loaded key (ms)", signing)
        table("Median XMSS cache file to first signature (ms)", startup)
    if steady:
        table("Median subsequent XMSS signature on loaded key (ms)", steady)
    if boundary:
        table("Median first XMSS signature across subtree boundary (ms)", boundary)
    if xmss:
        table("Median time to first verified XMSS path (ms)", xmss)
    if vrf:
        table("Median time to first verified VRF proof (ms)", vrf)


if __name__ == "__main__":
    main()
