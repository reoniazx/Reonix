# Reonix

Analyze complexity, inspect compiler output, and profile code on macOS.

[![Python pair counting benchmark. Replacing nested loops with a dictionary reduced median time from 530.98 to 21.94 ms at 8,000 items.](benchmarks/performance.svg)](benchmarks/README.md)

[Benchmark data and reproduction steps](benchmarks/README.md) · [Trailhead case study](#trailhead-case-study) · [User guide](docs/guide.md) · [CLI and MCP](docs/agent-cli.md) · [Changelog](CHANGELOG.md)

## Run

Requires Apple Silicon, macOS 15+, Rust 1.98+, and Xcode with command-line tools selected.

```sh
cargo run --release -p reonix
```

## Optimize a workload

[Run CPU and heap analysis or benchmark Rust, Python, C++ and JavaScript functions](docs/guide.md#optimize-a-workload). After building the release binary, try the paired benchmark from the repository root.

```sh
python3 scripts/optimize.py benchmarks/micro.json
```

[Advanced profiling and Git bisect](docs/advanced.md) · `target/release/reonix advanced --help`

## AI agent access

[Scan a project](docs/agent-cli.md) · [Connect an MCP client](docs/guide.md#connect-an-mcp-client) · [Use Performance Lab](docs/guide.md#performance-lab)

[Use the 25 CLI and MCP tools](docs/agent-cli.md#agent-optimization-tools) to check dependencies, run an optimization workflow, analyze captures and manage profiling sessions. Start with `reonix agent system_capabilities`.

## Trailhead case study

**A collision avoidance benchmark went from 126.66 ms to 73.92 ms per batch.** Reonix helped identify where to look in Trailhead, a Rust pathfinding simulator, and measured the effect of two successive code changes.

The first change reused a buffer for nearby agents. The median rose to 131.07 ms, and Reonix marked the difference inconclusive. A closer look at the RVO loop showed that every agent recalculated the same 21 turning angles on every step. Caching those rotations and skipping directions that could no longer win brought the median down **41.64%** from the original baseline.

[![Median CPU batch time saved in Trailhead. RVO 41.64%, Flow field 39.74%, Octree 26.49%, Boids 12.69%, A* simulation 11.62%, NavMesh 1.00%.](benchmarks/trailhead/results.svg)](benchmarks/trailhead/README.md)

Performance Lab classified **four of six workloads as improved**. Boids stayed within the configured limit. NavMesh remained inconclusive because its interval crossed zero. All six output checksums matched across builds.

Each result compares 13 measured runs per build on an Apple M1 Pro. The chart measures CPU work in Trailhead. It excludes frame rendering and does not predict game FPS.

[Explore the results and methodology](benchmarks/trailhead/README.md) · [Inspect all 156 samples](benchmarks/trailhead/samples.csv)
