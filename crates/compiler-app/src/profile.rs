//! One explicit launch per capture. Keep build, timing and heap logging separate.
mod allocations;
mod managed;
use crate::{
    native::{self, Captured, Stream},
    rust,
};
use allocations::Lifetime;
pub use allocations::{AllocationView, Rank};
use anyhow::{Context, Result, bail, ensure};
use compiler_core::trace::Cancellation;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Mode {
    Cpu,
    Heap,
}

#[derive(Default)]
pub struct View {
    pub visible: bool,
    pub release: bool,
    pub active: Option<Mode>,
    pub result: Option<Result<Report, String>>,
    pub focus: usize,
    pub allocations: AllocationView,
    pub previous: Vec<(String, String)>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Report {
    pub mode: Mode,
    pub target: String,
    pub metrics: Vec<(String, String)>,
    pub graph: Graph,
    pub note: String,
    #[serde(default)]
    pub heap_history: Vec<HeapPoint>,
}

/// Native heap event buckets retain the ending live bytes and the bucket peak.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct HeapPoint {
    pub events: u64,
    pub live: u64,
    pub peak: u64,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Frame {
    pub name: String,
    pub weight: u64,
    pub calls: u64,
    pub children: Vec<usize>,
    pub parent: usize,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Graph {
    pub frames: Vec<Frame>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    lifetimes: HashMap<usize, Lifetime>,
    #[serde(skip)]
    index: HashMap<(usize, String), usize>,
}

impl Graph {
    fn new() -> Self {
        Self {
            frames: vec![Frame {
                name: "All stacks".into(),
                ..Default::default()
            }],
            lifetimes: HashMap::new(),
            index: HashMap::new(),
        }
    }
    fn add(&mut self, parent: usize, name: String, weight: u64, calls: u64) -> usize {
        let next = self.frames.len();
        let id = *self.index.entry((parent, name.clone())).or_insert(next);
        if id == next {
            self.frames.push(Frame {
                parent,
                name,
                ..Default::default()
            });
            self.frames[parent].children.push(id);
        }
        self.frames[id].weight += weight;
        self.frames[id].calls += calls;
        id
    }
    pub fn own(&self, i: usize) -> u64 {
        let f = &self.frames[i];
        f.weight
            .saturating_sub(f.children.iter().map(|&c| self.frames[c].weight).sum())
    }
}

fn symbol(text: &str) -> String {
    let (name, src) = text.trim().split_once("  ").unwrap_or((text.trim(), ""));
    let name = rustc_demangle::demangle(name.trim());
    if src.is_empty() {
        format!("{name:#}")
    } else {
        format!("{name:#}  {}", src.trim())
    }
}

pub(crate) fn samples(text: &str) -> Graph {
    let mut graph = Graph::new();
    let mut parents = vec![0];
    for line in text
        .lines()
        .skip_while(|l| l.trim() != "Call graph:")
        .skip(1)
        .take_while(|l| !l.trim().is_empty())
    {
        let Some(pos) = line.find(|c: char| c.is_ascii_digit()) else {
            continue;
        };
        let Some((count, raw)) = line[pos..].split_once(' ') else {
            continue;
        };
        let Ok(weight) = count.parse::<u64>() else {
            continue;
        };
        let depth = pos.saturating_sub(4) / 2;
        if depth >= parents.len() || depth >= 256 {
            continue;
        }
        let label = if let Some((name, rest)) = raw.split_once("  (in ") {
            let location = rest.split_once("]  ").map_or("", |(_, loc)| loc);
            symbol(&format!("{name}  {location}"))
        } else {
            raw.trim().to_owned()
        };
        if depth == 0 {
            graph.frames[0].weight += weight;
        }
        let id = graph.add(parents[depth], label, weight, 0);
        parents.truncate(depth + 1);
        parents.push(id);
    }
    graph.index.clear();
    graph
}

fn checked(c: Captured) -> Result<Captured> {
    if let Some(reason) = c.stopped {
        bail!("Capture stopped · {reason:?}");
    }
    if !c.success() {
        bail!("Exit {:?} · {}", c.code, c.stderr.trim());
    }
    Ok(c)
}

fn cargo_binary(root: &Path, release: bool, token: &Cancellation) -> Result<PathBuf> {
    let mut build = Command::new(rust::tool("cargo"));
    build.current_dir(root).args([
        "build",
        "--bins",
        "--message-format=json-render-diagnostics",
    ]);
    if release {
        build.args([
            "--release",
            "--config",
            "profile.release.debug=1",
            "--config",
            "profile.release.strip=\"none\"",
        ]);
    } else {
        build.args([
            "--config",
            "profile.dev.debug=1",
            "--config",
            "profile.dev.strip=\"none\"",
        ]);
    }
    let mut bins = vec![];
    stream_lines(&mut build, token, Duration::from_secs(600), |line| {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(line)
            && v["reason"] == "compiler-artifact"
            && v["target"]["kind"][0] == "bin"
            && let Some(path) = v["executable"].as_str()
        {
            bins.push(PathBuf::from(path));
        }
    })?;
    ensure!(
        bins.len() == 1,
        "Found {} Cargo binaries. Open a package with one binary to profile it.",
        bins.len()
    );
    Ok(bins.remove(0))
}

fn stream_lines(
    command: &mut Command,
    token: &Cancellation,
    timeout: Duration,
    mut consume: impl FnMut(&str),
) -> Result<()> {
    let mut pending = Vec::new();
    let output = native::execute_observed(
        command,
        token,
        timeout,
        |_, _| {},
        |_| {},
        Some(&mut |chunk| {
            for piece in chunk.split_inclusive(|&c| c == b'\n') {
                pending.extend_from_slice(piece);
                if pending.ends_with(b"\n") {
                    consume(&String::from_utf8_lossy(&pending));
                    pending.clear();
                }
            }
        }),
    )?;
    checked(output)?;
    if !pending.is_empty() {
        consume(&String::from_utf8_lossy(&pending));
    }
    Ok(())
}

pub fn capture(
    mode: Mode,
    release: bool,
    root: Option<&Path>,
    binary: Option<&Path>,
    external: Option<(crate::dialect::Dialect, &Path)>,
    token: &Cancellation,
    output: impl FnMut(Stream, &str),
) -> Result<Report> {
    let dir = tempfile::tempdir()?;
    let launch = external
        .map(|(d, path)| d.prepare(path, dir.path(), release, token))
        .transpose()?;
    let executable = if let Some(cmd) = &launch {
        PathBuf::from(cmd.get_program())
    } else if let Some(root) = root {
        cargo_binary(root, release, token)?
    } else {
        binary.context("Compile a program first")?.to_owned()
    };
    let mut command = launch.unwrap_or_else(|| Command::new(&executable));
    if let Some(root) = root {
        command.current_dir(root);
    } else if command.get_current_dir().is_none() {
        command.current_dir(executable.parent().unwrap_or(Path::new(".")));
    }
    let target = if let Some((d, path)) = external {
        format!(
            "{} · {}",
            d.name(),
            path.file_name().unwrap_or_default().to_string_lossy()
        )
    } else if root.is_some() {
        format!(
            "{} · {}",
            executable.file_name().unwrap_or_default().to_string_lossy(),
            if release { "Release" } else { "Dev" }
        )
    } else {
        executable
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    capture_command(
        mode,
        &command,
        target,
        dir.path(),
        Duration::from_secs(30),
        None,
        token,
        output,
    )
}

/// Profile an already prepared command without rebuilding inside the measurement.
#[expect(
    clippy::too_many_arguments,
    reason = "Context is shared by standalone and lab captures"
)]
pub(crate) fn capture_command(
    mode: Mode,
    launch: &Command,
    target: String,
    directory: &Path,
    timeout: Duration,
    input: Option<&Path>,
    token: &Cancellation,
    output: impl FnMut(Stream, &str),
) -> Result<Report> {
    ensure!(!token.is_cancelled(), "Capture cancelled");
    let executable = PathBuf::from(launch.get_program());
    let args: Vec<_> = launch.get_args().collect();
    let cwd = launch.get_current_dir().unwrap_or(Path::new("."));
    let runtime = executable.file_name().unwrap_or_default().to_string_lossy();
    // Python script mode can be instrumented without changing script argv.
    let python = runtime.starts_with("python")
        && args
            .first()
            .is_some_and(|v| Path::new(v).extension().is_some_and(|v| v == "py"));
    let node = runtime == "node";
    let mut report = Report {
        mode,
        target,
        metrics: vec![],
        graph: Graph::new(),
        note: String::new(),
        heap_history: vec![],
    };
    let configure = |command: &mut Command| {
        command.current_dir(cwd);
        for (key, value) in launch.get_envs() {
            if let Some(value) = value {
                command.env(key, value);
            } else {
                command.env_remove(key);
            }
        }
    };
    let data = directory.join("runtime-profile.json");
    if mode == Mode::Heap && (python || node) {
        let mut command = Command::new(&executable);
        configure(&mut command);
        if python {
            command
                .args(["-c", include_str!("../support/python-heap.py")])
                .arg(&data)
                .args(&args);
        } else {
            command
                .args([
                    "--heap-prof",
                    "--heap-prof-interval=4096",
                    "--heap-prof-name=runtime-profile.json",
                ])
                .arg(format!("--heap-prof-dir={}", directory.display()))
                .args(&args);
        }
        checked(native::execute_with_input(
            &mut command,
            token,
            timeout,
            input,
            output,
            |_| {},
            None,
        )?)?;
        if python {
            managed::python_heap(&data, &mut report)?;
        } else {
            managed::v8(&data, &mut report)?;
        }
        return Ok(report);
    }
    match mode {
        Mode::Cpu => {
            let stats = directory.join("stats");
            let stacks = directory.join("stacks");
            let mut command = Command::new("/usr/bin/time");
            configure(&mut command);
            command.args(["-lp", "-o"]).arg(&stats).arg(&executable);
            if node {
                command
                    .args(["--cpu-prof", "--cpu-prof-name=runtime-profile.json"])
                    .arg(format!("--cpu-prof-dir={}", directory.display()));
            }
            if python {
                command
                    .args(["-c", include_str!("../support/python-cpu.py")])
                    .arg(&data)
                    .args(&args);
            } else {
                command.args(&args);
            }
            let (run, sampled) = thread::scope(|scope| {
                let mut sampler = None;
                let run = native::execute_with_input(
                    &mut command,
                    token,
                    timeout,
                    input,
                    output,
                    |pid| {
                        if !node && !python {
                            sampler = Some(
                                scope.spawn(move || sample_child(pid, &stacks, timeout, token)),
                            );
                        }
                    },
                    None,
                );
                (run, sampler.and_then(|s| s.join().ok()))
            });
            let measured = checked(run?)?;
            report.metrics.push((
                "launch elapsed".into(),
                format!("{:.6} s", measured.elapsed.as_secs_f64()),
            ));
            let timings = std::fs::read_to_string(stats)?;
            for line in timings.lines() {
                let mut fields = line.split_whitespace();
                let Some(first) = fields.next() else { continue };
                let Some(second) = fields.next() else {
                    continue;
                };
                match (first, second) {
                    ("real" | "user" | "sys", value) => {
                        report.metrics.push((first.into(), format!("{value} s")))
                    }
                    (n, "cycles") => report.metrics.push(("cycles".into(), n.into())),
                    (n, "instructions") => report.metrics.push(("instructions".into(), n.into())),
                    (n, "peak") => report
                        .metrics
                        .push(("peak footprint".into(), bytes(n.parse()?))),
                    _ => {}
                }
            }
            let counters = crate::lab::counter_values(&timings);
            for name in [
                "IPC",
                "max RSS (bytes)",
                "page faults",
                "block reads",
                "block writes",
                "voluntary context switches",
                "involuntary context switches",
            ] {
                if let Some(value) = counters.get(name) {
                    report.metrics.push((name.into(), format!("{value:.2}")));
                }
            }
            if python {
                managed::python_cpu(&data, &mut report)?;
                return Ok(report);
            }
            if node {
                managed::v8(&data, &mut report)?;
                return Ok(report);
            }
            match sampled {
                Some(Ok(g)) if g.frames[0].weight > 0 => {
                    report.graph = g;
                    report.note="Width shows thread samples, including waits (up to the first 60 s). CPU times and hardware counters are for the whole run.".into();
                }
                Some(Err(e)) => report.note = format!("No stacks · {e}"),
                _ => report.note =
                    "No stack samples. Try a longer workload. Timing counters are still available."
                        .into(),
            }
        }
        Mode::Heap => {
            let file = directory.join("heap.memgraph");
            let mut command = Command::new("/usr/bin/leaks");
            configure(&mut command);
            command
                // Setting both variables can compact adjacent malloc/free pairs on macOS.
                .env_remove("MallocStackLogging")
                .env("MallocStackLoggingNoCompact", "1")
                .args(["--noContent", "--fullStackHistory"])
                .arg(format!("--outputGraph={}", file.display()))
                .args(["--atExit", "--"])
                .arg(&executable)
                .args(&args);
            let run = native::execute_with_input(
                &mut command,
                token,
                timeout,
                input,
                output,
                |_| {},
                None,
            )?;
            checked(run)?;
            ensure!(
                file.exists(),
                "macOS could not record heap history. See Output for details."
            );
            let mut heap = Heap {
                module: format!("({runtime}) "),
                ..Default::default()
            };
            stream_lines(
                Command::new("/usr/bin/malloc_history")
                    .arg(file)
                    .arg("-allEvents"),
                token,
                Duration::from_secs(60),
                |line| heap.event(line),
            )?;
            heap.finish(&mut report)?;
        }
    }
    Ok(report)
}

fn sample_child(
    parent: u32,
    stacks: &Path,
    timeout: Duration,
    token: &Cancellation,
) -> Result<Graph> {
    // Only sample the direct child of our own time process.
    for _ in 0..5 {
        ensure!(!token.is_cancelled(), "Cancelled");
        let found = Command::new("/usr/bin/pgrep")
            .arg("-P")
            .arg(parent.to_string())
            .output()?;
        if let Some(pid) = String::from_utf8_lossy(&found.stdout)
            .lines()
            .next()
            .and_then(|s| s.parse::<u32>().ok())
        {
            let sample = native::execute(
                Command::new("/usr/bin/sample")
                    .arg(pid.to_string())
                    .arg(timeout.as_secs().clamp(1, 60).to_string())
                    .args(["2", "-mayDie", "-file"])
                    .arg(stacks),
                token,
                timeout.min(Duration::from_secs(60)) + Duration::from_secs(5),
                |_, _| {},
            )?;
            if !stacks.exists() {
                bail!(
                    "Target exited too quickly or sampling was unavailable. {}",
                    sample.stderr.trim()
                );
            }
            return Ok(samples(&std::fs::read_to_string(stacks)?));
        }
        thread::sleep(Duration::from_millis(3));
    }
    bail!("Program finished before sampling started. Try a longer workload.")
}

#[derive(Default)]
struct Heap {
    live: HashMap<String, (u64, usize)>,
    sites: HashMap<String, usize>,
    module: String,
    graph: Graph,
    current: u64,
    peak: u64,
    allocations: u64,
    frees: u64,
    total: u64,
    missing: u64,
    history: Vec<HeapPoint>,
    bucket_span: u64,
}

impl Default for Graph {
    fn default() -> Self {
        Self::new()
    }
}

impl Heap {
    fn release(&mut self, (size, id): (u64, usize)) {
        self.current -= size;
        let site = self.graph.lifetimes.get_mut(&id).unwrap();
        site.live_bytes -= size;
        site.live_blocks -= 1;
    }

    // Intern raw traces once. Different addresses can resolve to the same symbol path.
    fn site(&mut self, stack: &str) -> usize {
        if let Some(&id) = self.sites.get(stack) {
            return id;
        }
        let mut parent = 0;
        let mut caller = None;
        let mut crate_caller = None;
        // Rust links allocator and standard-library helpers into the executable.
        // Prefer the deepest matching crate symbol when the binary name identifies it.
        let crate_prefix = format!(
            "{}::",
            self.module
                .trim()
                .trim_matches(['(', ')'])
                .replace('-', "_")
        );
        for frame in stack.split(" | ").take(256) {
            let raw = frame.split_once(") ").map_or(frame, |(_, s)| s);
            let name = if raw.is_empty() {
                "Unknown".into()
            } else {
                symbol(raw)
            };
            parent = self.graph.add(parent, name, 0, 0);
            if !self.module.is_empty() && frame.contains(&self.module) {
                caller = Some(parent);
                if self.graph.frames[parent]
                    .name
                    .trim_start_matches('<')
                    .starts_with(&crate_prefix)
                {
                    crate_caller = Some(parent);
                }
            }
        }
        self.graph.lifetimes.entry(parent).or_default().caller = crate_caller.or(caller);
        self.sites.insert(stack.to_owned(), parent);
        parent
    }

    fn event(&mut self, line: &str) {
        if let Some(rest) = line.strip_prefix("ALLOC ") {
            let Some((address, rest)) = rest.trim().split_once('-') else {
                self.missing += 1;
                return;
            };
            let Some((size, stack)) = rest
                .split_once("[size=")
                .and_then(|(_, s)| s.split_once("]:"))
            else {
                self.missing += 1;
                return;
            };
            let Ok(size) = size.parse::<u64>() else {
                self.missing += 1;
                return;
            };
            let id = self.site(stack.trim());
            if let Some(old) = self.live.insert(address.trim().to_owned(), (size, id)) {
                self.release(old);
                self.missing += 1;
            }
            self.allocations += 1;
            self.total += size;
            self.current += size;
            self.peak = self.peak.max(self.current);
            let site = self.graph.lifetimes.get_mut(&id).unwrap();
            site.live_bytes += size;
            site.live_blocks += 1;
            site.peak_bytes = site.peak_bytes.max(site.live_bytes);
            site.largest_bytes = site.largest_bytes.max(size);
            self.graph.frames[id].weight += size;
            self.graph.frames[id].calls += 1;
            self.record_event();
        } else if let Some(rest) = line.strip_prefix("FREE ") {
            self.frees += 1;
            if let Some((size, id)) = rest
                .split_once(':')
                .and_then(|(a, _)| self.live.remove(a.trim()))
            {
                self.release((size, id));
                self.graph.lifetimes.get_mut(&id).unwrap().freed_bytes += size;
            } else {
                self.missing += 1;
            }
            self.record_event();
        }
    }

    fn record_event(&mut self) {
        let events = self.allocations + self.frees;
        self.bucket_span = self.bucket_span.max(1);
        let index = ((events - 1) / self.bucket_span) as usize;
        if index == self.history.len() {
            self.history.push(HeapPoint {
                events,
                live: self.current,
                peak: self.current,
            });
        } else if let Some(point) = self.history.get_mut(index) {
            point.events = events;
            point.live = self.current;
            point.peak = point.peak.max(self.current);
        }
        if self.history.len() > 512 {
            self.history = self
                .history
                .chunks(2)
                .map(|chunk| {
                    let last = &chunk[chunk.len() - 1];
                    HeapPoint {
                        events: last.events,
                        live: last.live,
                        peak: chunk.iter().map(|p| p.peak).max().unwrap_or_default(),
                    }
                })
                .collect();
            self.bucket_span *= 2;
        }
    }
    fn finish(self, report: &mut Report) -> Result<()> {
        ensure!(
            self.allocations > 0,
            "No readable malloc records were captured."
        );
        for (label, value) in [
            ("allocations", self.allocations.to_string()),
            ("frees", self.frees.to_string()),
            ("allocated", bytes(self.total)),
            ("peak live", bytes(self.peak)),
            ("live at exit", bytes(self.current)),
        ] {
            report.metrics.push((label.into(), value));
        }
        report.heap_history = self.history;
        let mut graph = self.graph;
        // Parents precede children. Convert exclusive counters to flame widths once.
        for id in (1..graph.frames.len()).rev() {
            let parent = graph.frames[id].parent;
            graph.frames[parent].weight += graph.frames[id].weight;
            graph.frames[parent].calls += graph.frames[id].calls;
        }
        graph.index = HashMap::new();
        report.graph = graph;
        report.note="Width shows cumulative allocated bytes, including freed blocks and runtime allocations. Live bytes at exit are not necessarily leaks.".into();
        if self.missing > 0 {
            report.note = format!(
                "{} unmatched records · live totals are partial. {}",
                self.missing, report.note
            );
        }
        Ok(())
    }
}

pub fn bytes(n: u64) -> String {
    if n >= 1048576 {
        format!("{:.2} MiB", n as f64 / 1048576.)
    } else if n >= 1024 {
        format!("{:.1} KiB", n as f64 / 1024.)
    } else {
        format!("{n} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_frames_and_preserves_self_samples() {
        let g = samples(
            "Call graph:\n    10 Thread_1\n      8 main  (in app) + 4  [0x1]  a.rs:1\n        4 work  (in app) + 4  [0x2]\n      2 main  (in app) + 8  [0x3]  a.rs:1\n",
        );
        assert_eq!(g.frames[0].weight, 10);
        assert_eq!(g.frames[2].name, "main  a.rs:1");
        assert_eq!(g.own(2), 6);
    }

    #[test]
    fn allocation_history_tracks_address_reuse_and_excludes_vm() {
        let mut h = Heap::default();
        for event in [
            "VM_ALLOC 0x1-0x2 [size=2]: ignored",
            "ALLOC 0x1-0x4 [size=4]: a | b",
            "FREE  0x1: a",
            "ALLOC 0x1-0x2 [size=2]: a | b",
        ] {
            h.event(event);
        }
        assert_eq!(
            (h.total, h.peak, h.current, h.allocations, h.frees),
            (6, 4, 2, 2, 1)
        );
    }

    #[test]
    #[ignore = "macOS live capture with a local CPU and allocation workload"]
    fn live_capture() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        std::fs::write(
            root.join("Cargo.toml"),
            "[package]\nname='capture_demo'\nversion='0.1.0'\nedition='2024'\n",
        )?;
        std::fs::create_dir(root.join("src"))?;
        std::fs::write(
            root.join("src/main.rs"),
            r#"
        #[inline(never)]
        fn work(mut n:u64)->u64{
            for i in 1..100000{ n=n.wrapping_mul(i).wrapping_add(23); }
            n
        }
        fn main(){
            let mut v=Vec::new();
            for i in 1..2001 {v.push(vec![work(i);100]);}
            std::hint::black_box(v);
        }"#,
        )?;
        let release = cargo_binary(root, true, &Cancellation::default())?;
        assert!(release.is_file());
        for mode in [Mode::Cpu, Mode::Heap] {
            let r = capture(
                mode,
                false,
                Some(root),
                None,
                None,
                &Cancellation::default(),
                |_, _| {},
            )?;
            println!(
                "{mode:?} {:?} {} frames, {} weight, {}",
                r.metrics,
                r.graph.frames.len(),
                r.graph.frames[0].weight,
                r.note
            );
            if mode == Mode::Cpu {
                assert!(
                    r.graph
                        .frames
                        .iter()
                        .any(|f| f.name.contains("capture_demo::work"))
                );
            } else {
                assert!(r.graph.frames[0].weight >= 1600000);
                assert!(r.graph.frames[0].calls >= 2000);
                assert!(
                    r.graph
                        .frames
                        .iter()
                        .any(|f| f.name.contains("capture_demo::main"))
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod allocation_tests {
    use super::*;

    #[test]
    fn path_lifetimes_survive_roundtrip_and_do_not_count_ancestors_twice() -> Result<()> {
        let mut heap = Heap {
            module: "(demo) ".into(),
            ..Default::default()
        };
        for event in [
            "ALLOC 0x1-0x4 [size=4]: main | 0x12 (demo) demo::build | 0x15 (demo) alloc::helper | malloc",
            "ALLOC 0x2-0x7 [size=6]: main | 0x13 (demo) demo::build | 0x15 (demo) alloc::helper | malloc",
            "FREE 0x1: elsewhere",
            "ALLOC 0x1-0x8 [size=8]: main",
            "ALLOC 0x2-0x3 [size=2]: main | cache",
            "FREE 0xff: unmatched",
        ] {
            heap.event(event);
        }
        let mut report = Report {
            mode: Mode::Heap,
            target: String::new(),
            metrics: vec![],
            graph: Graph::new(),
            note: String::new(),
            heap_history: vec![],
        };
        heap.finish(&mut report)?;
        let report: Report = serde_json::from_slice(&serde_json::to_vec(&report)?)?;
        assert!(report.note.contains("partial"));
        let sites = report.sites(Rank::Bytes, "");
        assert_eq!(sites.iter().map(|s| s.bytes).sum::<u64>(), 20);
        assert_eq!(sites.iter().map(|s| s.live_bytes.unwrap()).sum::<u64>(), 10);
        let top = &sites[0];
        assert_eq!(top.symbol, "demo::build");
        assert_eq!(
            (top.blocks, top.peak_bytes, top.largest_bytes),
            (Some(2), Some(10), Some(6))
        );
        assert_eq!(
            (top.live_bytes, top.live_blocks, top.freed_bytes),
            (Some(0), Some(0), Some(4))
        );
        assert_eq!(report.sites(Rank::Live, "")[0].symbol, "main");
        assert_eq!(report.sites(Rank::Peak, "BUILD").len(), 1);
        assert_eq!(report.sites(Rank::Blocks, "main").len(), 3);
        let mut saved = serde_json::to_value(&report)?;
        saved["graph"].as_object_mut().unwrap().remove("lifetimes");
        let old: Report = serde_json::from_value(saved)?;
        assert!(!old.ranks().contains(&Rank::Peak));
        assert_eq!(old.sites(Rank::Bytes, "")[0].live_bytes, None);
        Ok(())
    }
}
