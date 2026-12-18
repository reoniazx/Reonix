//! One explicit launch per capture. Keep build, timing and heap logging separate.
use crate::{
    native::{self, Captured, Stream},
    rust,
};
use anyhow::{Context, Result, bail, ensure};
use compiler_core::trace::Cancellation;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
}

pub struct Report {
    pub mode: Mode,
    pub target: String,
    pub metrics: Vec<(String, String)>,
    pub graph: Graph,
    pub note: String,
}

#[derive(Default)]
pub struct Frame {
    pub name: String,
    pub weight: u64,
    pub calls: u64,
    pub children: Vec<usize>,
    pub parent: usize,
}

pub struct Graph {
    pub frames: Vec<Frame>,
    index: HashMap<(usize, String), usize>,
}

impl Graph {
    fn new() -> Self {
        Self {
            frames: vec![Frame {
                name: "All stacks".into(),
                ..Default::default()
            }],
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
    ensure!(!token.is_cancelled(), "Capture cancelled");
    let mut report = Report {
        mode,
        target: executable
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        metrics: vec![],
        graph: Graph::new(),
        note: String::new(),
    };
    if root.is_some() {
        report
            .target
            .push_str(if release { " · Release" } else { " · Dev" });
    }
    if let Some((d, path)) = external {
        report.target = format!(
            "{} · {}",
            d.name(),
            path.file_name().unwrap_or_default().to_string_lossy()
        );
    }
    let args = launch
        .as_ref()
        .map(|cmd| cmd.get_args().collect::<Vec<_>>())
        .unwrap_or_default();
    let cwd = root
        .or_else(|| launch.as_ref().and_then(|cmd| cmd.get_current_dir()))
        .unwrap_or_else(|| executable.parent().unwrap_or(Path::new(".")));
    match mode {
        Mode::Cpu => {
            let stats = dir.path().join("stats");
            let stacks = dir.path().join("stacks");
            let mut command = Command::new("/usr/bin/time");
            command
                .current_dir(cwd)
                .args(["-lp", "-o"])
                .arg(&stats)
                .arg(&executable)
                .args(&args);
            let (run, sampled) = thread::scope(|scope| {
                let mut sampler = None;
                let run = native::execute_observed(
                    &mut command,
                    token,
                    Duration::from_secs(30),
                    output,
                    |pid| {
                        sampler = Some(scope.spawn(move || sample_child(pid, &stacks, token)));
                    },
                    None,
                );
                (run, sampler.and_then(|s| s.join().ok()))
            });
            checked(run?)?;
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
            match sampled {
                Some(Ok(g)) if g.frames[0].weight > 0 => {
                    report.graph = g;
                    report.note="Width shows thread samples, including waits. CPU times and hardware counters are for the whole run.".into();
                }
                Some(Err(e)) => report.note = format!("No stacks · {e}"),
                _ => report.note =
                    "No stack samples. Try a longer workload. Timing counters are still available."
                        .into(),
            }
        }
        Mode::Heap => {
            let file = dir.path().join("heap.memgraph");
            let run = native::execute(
                Command::new("/usr/bin/leaks")
                    .current_dir(cwd)
                    .env("MallocStackLogging", "full")
                    .env("MallocStackLoggingNoCompact", "1")
                    .args(["--noContent", "--fullStackHistory"])
                    .arg(format!("--outputGraph={}", file.display()))
                    .args(["--atExit", "--"])
                    .arg(&executable)
                    .args(&args),
                token,
                Duration::from_secs(30),
                output,
            )?;
            checked(run)?;
            ensure!(
                file.exists(),
                "macOS could not record heap history. See Output for details."
            );
            let mut heap = Heap::default();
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

fn sample_child(parent: u32, stacks: &Path, token: &Cancellation) -> Result<Graph> {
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
                    .args(["30", "2", "-mayDie", "-file"])
                    .arg(stacks),
                token,
                Duration::from_secs(35),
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
    live: HashMap<String, u64>,
    sites: HashMap<String, (u64, u64)>,
    current: u64,
    peak: u64,
    allocations: u64,
    frees: u64,
    total: u64,
    missing: u64,
}

impl Heap {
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
            if let Some(old) = self.live.insert(address.to_owned(), size) {
                self.current -= old;
                self.missing += 1;
            }
            self.allocations += 1;
            self.total += size;
            self.current += size;
            self.peak = self.peak.max(self.current);
            let stack = stack.trim();
            let site = if let Some(site) = self.sites.get_mut(stack) {
                site
            } else {
                self.sites.entry(stack.to_owned()).or_default()
            };
            site.0 += size;
            site.1 += 1;
        } else if let Some(rest) = line.strip_prefix("FREE ") {
            self.frees += 1;
            if let Some(size) = rest
                .split_once(':')
                .and_then(|(a, _)| self.live.remove(a.trim()))
            {
                self.current -= size;
            } else {
                self.missing += 1;
            }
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
        let g = &mut report.graph;
        g.frames[0].weight = self.total;
        g.frames[0].calls = self.allocations;
        let mut sites: Vec<_> = self.sites.into_iter().collect();
        sites.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        for (stack, (size, calls)) in sites {
            let mut parent = 0;
            for f in stack.split(" | ").take(256) {
                let raw = f.split_once(") ").map_or(f, |(_, s)| s);
                parent = g.add(parent, symbol(raw), size, calls);
            }
        }
        g.index.clear();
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
