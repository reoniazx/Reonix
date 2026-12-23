# Trailhead benchmark data

On 23 December 2026, Reonix Performance Lab measured six CPU workloads from Trailhead, a Rust pathfinding simulator built with Bevy 0.19.1. The experiment measures changes to the simulator. It excludes the graphical interface, rendering and assets.

## Median elapsed time per batch

| Workload | Baseline (ms) | Final (ms) | Time saved | 95% interval for savings | Lab verdict |
|---|---:|---:|---:|---:|---|
| RVO | 126.659 | 73.919 | 41.64% | 40.4% to 45.2% | improved |
| Flow field | 52.891 | 31.874 | 39.74% | 35.1% to 43.3% | improved |
| Octree | 38.654 | 28.415 | 26.49% | 23.6% to 31.1% | improved |
| Boids | 60.947 | 53.214 | 12.69% | 4.8% to 16.1% | within limit |
| A* simulation | 52.800 | 46.666 | 11.62% | 8.0% to 14.5% | improved |
| NavMesh | 29.384 | 29.089 | 1.00% | -7.7% to 8.5% | inconclusive |

Reonix classified four workloads as improved using a 5% threshold. The Boids interval includes savings below 5%. The NavMesh interval includes both faster and slower results. Compare versions within each row because the batch sizes differ.

## What changed in Trailhead

- **RVO collision avoidance.** The first revision reused a buffer for nearby agents. Its median rose from 126.659 to 131.074 ms, an inconclusive result. The final revision also cached 21 fixed rotations and stopped scoring directions once their accumulated penalty could no longer beat the best available turn.
- **Agent updates.** Only Boids and RVO need a snapshot of other agents. They now reuse its storage. A* and Flow field skip the snapshot entirely.
- **Region search.** Octree and NavMesh now use a binary heap to select the next region. Both still scan regions for neighbors. The benefit was clear for Octree and uncertain for NavMesh.

Each comparison covers all changes between builds. The experiment did not isolate individual edits.

## Measurement protocol

The host was an Apple M1 Pro. The benchmark example used `cargo rustc --example path_bench -- -O` with dependencies in the development profile. Reonix started a fresh process per sample, with two warmups followed by 13 measured runs per version and workload. Baseline and final runs took place in separate batches, so background load or CPU clock changes could affect the comparison.

- NavMesh planned 8,000 routes and Octree planned 600. Both cycled through four destinations on the default valley map.
- Simulation batches skipped the search animation and ran 1,200 steps at 1/120 second per reset. A* used 1,000 resets, Flow field and Boids each used 60, and RVO used five.

The [156 measured samples](samples.csv) cover the baseline and final builds. Reonix verified matching stdout hashes within each workload. The output summarizes route lengths and visited counts or agent costs. Matching aggregates cannot establish identical paths on every map.

## Check the reported medians

Run this from the Reonix repository root with Python 3. The CSV lets readers audit the reported medians without the separate Trailhead project. Running the simulator itself requires its source and both builds.

```python
import csv
from collections import defaultdict
from statistics import median

samples = defaultdict(list)
with open("benchmarks/trailhead/samples.csv") as source:
    for row in csv.DictReader(source):
        samples[row["mode"], row["version"]].append(float(row["elapsed_seconds"]))

for mode in sorted({name for name, _ in samples}):
    before, final = (median(samples[mode, v]) for v in ("before", "final"))
    print(f"{mode:14} {before*1000:8.3f} ms -> {final*1000:8.3f} ms  {1-final/before:.2%} saved")
```

See the [CLI guide](../../docs/agent-cli.md) for instructions on benchmarking your own workload.
