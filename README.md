# Reonix

Analyze complexity, inspect compiler output, and profile code on macOS.

[![Python pair counting benchmark. Replacing nested loops with a dictionary reduced median time from 530.98 to 21.94 ms at 8,000 items.](benchmarks/performance.svg)](benchmarks/README.md)

[Benchmark data and reproduction steps](benchmarks/README.md) · [User guide](docs/guide.md) · [CLI and MCP](docs/agent-cli.md) · [Changelog](CHANGELOG.md)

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
