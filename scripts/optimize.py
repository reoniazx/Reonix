"""Run trusted workloads locally. Results stay in Reonix Lab history."""
import argparse
import json
from pathlib import Path
import subprocess
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("recipe", type=Path, help="Trusted Performance Lab JSON")
    parser.add_argument("--cli", type=Path, default=Path(__file__).resolve().parents[1] / "target/release/reonix")
    parser.add_argument("--baseline", help="Saved benchmark run ID or benchmark.json")
    parser.add_argument("--profiles", action="store_true", help="Also execute separate CPU and heap captures")
    args = parser.parse_args()
    exe = args.cli.resolve()
    config = json.loads(args.recipe.read_text(encoding="utf-8"))
    perf = config.get("performance", {})
    if args.profiles and perf.get("microbenchmark"):
        parser.error("Profile one implementation at a time with a regular workload")
    if not args.baseline and not any(
        v is not None and k.startswith(("max_", "min_")) for k, v in perf.items()
    ):
        parser.error("Set a performance budget or supply --baseline")

    def agent(tool, **payload):
        return json.loads(subprocess.check_output(
            [exe, "agent", tool, "-"], input=json.dumps(payload).encode()
        ))

    def run(action):
        result = agent("run_lab", action=action, recipe=config, limit=32)
        print(action, result["run_id"], result["directory"], flush=True)
        return result

    benchmark = run("benchmark")
    for case in benchmark["cases"]:
        data = case["insights"]
        label = "Default" if case["size"] is None else f"n={case['size']}"
        print(f"{label}  median {data['median_ms']:.6f} ms", end="")
        if data["paired_speedup"] is not None:
            print(f"  {data['ns_per_op']:.2f} ns/op  {data['paired_speedup']:.3f}×", end="")
        print()
    check = subprocess.run(
        [exe, "check", benchmark["run_id"]] + ([args.baseline] if args.baseline else []),
        stdout=subprocess.PIPE,
    )
    if check.returncode not in (0, 2, 3):
        return check.returncode
    verdict = json.loads(check.stdout)
    print("Performance checks", verdict["status"], flush=True)
    if check.returncode:
        print(json.dumps(verdict, indent=2))
    if args.profiles:
        cpu, heap = run("cpu"), run("heap")
        for title, primary, related in [("CPU", cpu, heap), ("Heap", heap, cpu)]:
            report = agent("optimization_opportunities", run_id=primary["run_id"],
                           related=related["run_id"])
            print(f"{title} · {report['coverage_percent']:.1f}% mapped · {report['note']}")
            for item in report["opportunities"]:
                row, other = item["primary"], item["related"]
                share = f"{other['percent']:.1f}%" if other else "—"
                print(f"  {row['percent']:5.1f}%  other {share:>6}  {row['file']}:{row['hot_line']}  "
                      f"{row['function']}  {row['time']}  {row['space'] or '—'}")
    return check.returncode


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
