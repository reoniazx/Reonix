//! Captures produced by installed Apple and Rust tools.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TraceTemplate {
    CpuCounters,
    Allocations,
    System,
    FileActivity,
    Network,
    Power,
    SwiftConcurrency,
    TimeProfiler,
}

impl TraceTemplate {
    pub const ALL: [Self; 8] = [
        Self::TimeProfiler,
        Self::CpuCounters,
        Self::Allocations,
        Self::System,
        Self::FileActivity,
        Self::Network,
        Self::Power,
        Self::SwiftConcurrency,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::CpuCounters => "CPU Counters",
            Self::Allocations => "Allocations",
            Self::System => "System Trace",
            Self::FileActivity => "File Activity",
            Self::Network => "Network",
            Self::Power => "Power Profiler",
            Self::SwiftConcurrency => "Swift Concurrency",
            Self::TimeProfiler => "Time Profiler",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ArtifactReport {
    pub title: String,
    pub directory: PathBuf,
    pub files: Vec<PathBuf>,
    pub summary: String,
    #[serde(default)]
    pub trace_tables: Vec<String>,
}

pub(crate) fn record_trace(
    recipe: &Recipe,
    template: TraceTemplate,
    directory: &Path,
    token: &Cancellation,
    mut log: impl FnMut(String),
) -> Result<ArtifactReport> {
    let trace = directory.join("capture.trace");
    let toc = directory.join("trace-toc.xml");
    let mut cmd = Command::new("/usr/bin/xcrun");
    let prepared;
    cmd.current_dir(&recipe.directory)
        .args([
            "xctrace",
            "record",
            "--template",
            template.name(),
            "--no-prompt",
            "--time-limit",
        ])
        .arg(format!("{}s", recipe.timeout_seconds))
        .arg("--output")
        .arg(&trace);
    if let Some(pid) = recipe.trace_attach_pid {
        cmd.arg("--attach").arg(pid.to_string());
    } else {
        log("Preparing target…".into());
        prepared = recipe.prepare(token, |text| log(text.to_owned()))?;
        let launch = prepared.launch(recipe, recipe.profile_input());
        let cwd = launch.get_current_dir().unwrap_or(&recipe.directory);
        cmd.current_dir(cwd);
        let program = resolve_program(cwd, Path::new(launch.get_program()))?;
        for (key, value) in &recipe.env {
            cmd.arg("--env").arg(format!("{key}={value}"));
        }
        if let Some(input) = &recipe.stdin {
            cmd.arg("--target-stdin").arg(input);
        }
        // Instruments owns the captured stdout independently of the recording log.
        cmd.arg("--target-stdout")
            .arg(directory.join("target-stdout.txt"));
        cmd.args(["--launch", "--"])
            .arg(program)
            .args(launch.get_args());
    }
    log(format!("Recording {}…", template.name()));
    checked(native::execute(
        &mut cmd,
        token,
        recipe.timeout() + Duration::from_secs(90),
        |_, text| log(text.to_owned()),
    )?)?;
    ensure!(trace.exists(), "Instruments did not produce a trace");
    let export = log_tool(
        Command::new("/usr/bin/xcrun")
            .args(["xctrace", "export", "--input"])
            .arg(&trace)
            .args(["--toc", "--output"])
            .arg(&toc),
        token,
        |_, text| log(text.to_owned()),
    );
    let mut files = vec![trace];
    let target_stdout = directory.join("target-stdout.txt");
    if target_stdout.exists() {
        files.push(target_stdout);
    }
    let mut trace_tables = Vec::new();
    let summary = match export {
        Ok(_) => {
            let xml = std::fs::read_to_string(&toc)?;
            trace_tables = schemas(&xml);
            files.push(toc);
            let termination = regex::Regex::new(r#"termination-reason="([^"]+)""#)
                .expect("valid trace termination pattern")
                .captures(&xml)
                .map(|captures| format!(" Target termination: {}.", &captures[1]))
                .unwrap_or_default();
            format!(
                "Trace saved. Open in Instruments for timelines, counters, tracks and event details.{termination}"
            )
        }
        Err(error) => format!("Trace saved. Table of contents export failed: {error:#}"),
    };
    let result = ArtifactReport {
        title: template.name().into(),
        directory: directory.to_owned(),
        files,
        summary,
        trace_tables,
    };
    write_json(&directory.join("artifacts.json"), &result)?;
    Ok(result)
}

fn schemas(toc: &str) -> Vec<String> {
    // Apple's exported table schema identifiers contain only these characters.
    let pattern = regex::Regex::new(r#"<table\b[^>]*\bschema="([A-Za-z0-9_.-]+)""#)
        .expect("valid trace schema pattern");
    pattern
        .captures_iter(toc)
        .map(|capture| capture[1].to_owned())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Export an actual table from a saved trace on demand.
pub(crate) fn export_trace_table(
    mut report: ArtifactReport,
    schema: &str,
    token: &Cancellation,
    mut log: impl FnMut(String),
) -> Result<ArtifactReport> {
    ensure!(
        report.trace_tables.iter().any(|name| name == schema)
            && schema
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b)),
        "Unknown trace table"
    );
    let source = report.directory.join("capture.trace");
    let output = report.directory.join(format!("table-{schema}.xml"));
    let staging = tempfile::tempdir_in(&report.directory)?;
    let staged = staging.path().join("table.xml");
    let xpath = format!("/trace-toc/run[@number=\"1\"]/data/table[@schema=\"{schema}\"]");
    log(format!("Exporting {schema}…"));
    log_tool(
        Command::new("/usr/bin/xcrun")
            .args(["xctrace", "export", "--input"])
            .arg(source)
            .args(["--xpath", &xpath, "--output"])
            .arg(&staged),
        token,
        |_, text| log(text.to_owned()),
    )?;
    ensure!(staged.is_file(), "Instruments did not export a table");
    std::fs::rename(staged, &output)?;
    if !report.files.contains(&output) {
        report.files.push(output);
    }
    write_json(&report.directory.join("artifacts.json"), &report)?;
    Ok(report)
}

fn resolve_program(directory: &Path, program: &Path) -> Result<PathBuf> {
    if program.components().count() > 1 || program.is_absolute() {
        return Ok(directory.join(program).canonicalize()?);
    }
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .map(|path| path.join(program))
        .chain([rust::tool(&program.to_string_lossy())])
        .find(|path| path.is_file())
        .with_context(|| format!("Could not locate {}", program.display()))
}

#[derive(Serialize)]
struct SymbolSize {
    name: String,
    estimated_bytes: u64,
}

fn binary_sizes(
    binary: &Path,
    directory: &Path,
    token: &Cancellation,
    mut log: impl FnMut(String),
) -> Result<Vec<PathBuf>> {
    let result = log_tool(
        Command::new("/usr/bin/xcrun")
            .args(["llvm-objdump", "--section-headers", "--arch=arm64"])
            .arg(binary),
        token,
        |_, _| {},
    )?;
    let sections = directory.join("sections.txt");
    crate::project::write_file(
        &sections,
        &format!(
            "File bytes: {}\n{}",
            binary.metadata()?.len(),
            result.stdout
        ),
    )?;
    let text_ranges: Vec<_> = result
        .stdout
        .lines()
        .filter_map(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            if fields.len() != 5 || fields[4] != "TEXT" {
                return None;
            }
            let size = u64::from_str_radix(fields[2], 16).ok()?;
            let start = u64::from_str_radix(fields[3], 16).ok()?;
            Some((start, start.checked_add(size)?))
        })
        .collect();
    let mut symbols = BTreeMap::<u64, Vec<String>>::new();
    let mut pending = Vec::new();
    let mut consume = |line: &[u8]| {
        let text = String::from_utf8_lossy(line);
        let Some((address, rest)) = text.trim().split_once(' ') else {
            return;
        };
        let Ok(address) = u64::from_str_radix(address, 16) else {
            return;
        };
        let Some((kind, name)) = rest.trim().split_once(' ') else {
            return;
        };
        if matches!(kind, "t" | "T")
            && text_ranges
                .iter()
                .any(|(a, b)| address >= *a && address < *b)
        {
            symbols.entry(address).or_default().push(name.to_owned());
        }
    };
    log("Reading binary symbols…".into());
    checked(native::execute_observed(
        Command::new("/usr/bin/xcrun")
            .args([
                "llvm-nm",
                "--numeric-sort",
                "--defined-only",
                "--demangle",
                "--arch=arm64",
            ])
            .arg(binary),
        token,
        Duration::from_secs(120),
        |_, text| log(text.to_owned()),
        |_| {},
        Some(&mut |chunk| {
            pending.extend_from_slice(chunk);
            if let Some(end) = pending.iter().rposition(|&b| b == b'\n') {
                for line in pending[..end].split(|&b| b == b'\n') {
                    consume(line);
                }
                pending.drain(..=end);
            }
        }),
    )?)?;
    if !pending.is_empty() {
        consume(&pending);
    }
    let mut ranked = Vec::new();
    let mut iter = symbols.iter().peekable();
    while let Some((&address, names)) = iter.next() {
        let Some((_, end)) = text_ranges
            .iter()
            .find(|(a, b)| address >= *a && address < *b)
        else {
            continue;
        };
        let next = iter.peek().map_or(*end, |&(&next, _)| next.min(*end));
        ranked.push(SymbolSize {
            name: names.join(" | "),
            estimated_bytes: next - address,
        });
    }
    ranked.sort_by_key(|symbol| std::cmp::Reverse(symbol.estimated_bytes));
    let path = directory.join("symbols.json");
    write_json(&path, &ranked)?;
    let summary = directory.join("largest-symbols.txt");
    let mut text = String::from(
        "Estimated text span to next symbol/section end (includes alignment; aliases grouped).\n",
    );
    for symbol in ranked.iter().take(100) {
        text.push_str(&format!(
            "{:>12}  {}\n",
            symbol.estimated_bytes, symbol.name
        ));
    }
    if ranked.is_empty() {
        text.push_str("No text symbols available. The binary may be stripped.\n");
    }
    crate::project::write_file(&summary, &text)?;
    let mut groups = BTreeMap::<String, u64>::new();
    for symbol in &ranked {
        let group = symbol
            .name
            .split_once("::")
            .map(|(prefix, _)| prefix.trim_start_matches('_'))
            .filter(|prefix| {
                !prefix.is_empty()
                    && prefix
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            })
            .unwrap_or("(unattributed)");
        *groups.entry(group.to_owned()).or_default() += symbol.estimated_bytes;
    }
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by_key(|(_, bytes)| std::cmp::Reverse(*bytes));
    let groups_path = directory.join("namespace-sizes.txt");
    let mut groups_text = String::from(
        "Estimated text bytes grouped by leading demangled namespace. Namespaces may correspond to crates; unattributed and shared aliases are included once.\n",
    );
    for (name, bytes) in groups {
        groups_text.push_str(&format!("{bytes:>12}  {name}\n"));
    }
    crate::project::write_file(&groups_path, &groups_text)?;
    Ok(vec![sections, summary, path, groups_path])
}

pub(crate) fn collect_artifacts(
    recipe: &Recipe,
    directory: &Path,
    compiler: bool,
    token: &Cancellation,
    mut log: impl FnMut(String),
) -> Result<ArtifactReport> {
    let files = if compiler {
        ensure!(
            recipe.rust_tests.is_none() && recipe.python_tests.is_none(),
            "Compiler IR requires a regular Cargo build workload. Use Benchmark, CPU or Heap for a test scope."
        );
        let target = recipe
            .cargo
            .as_ref()
            .context("Compiler artifacts require a Cargo target")?;
        let mir = directory.join("program.mir");
        let ir = directory.join("program.ll");
        let asm = directory.join("program.s");
        let remarks = directory.join("compiler-remarks.txt");
        let emit = format!(
            "--emit=mir={},llvm-ir={},asm={},link",
            mir.display(),
            ir.display(),
            asm.display()
        );
        let mut command = recipe.cargo_command("rustc", target);
        command.args(["--", &emit, "-Cremark=all"]);
        log("Emitting Cargo target MIR, LLVM IR, assembly and optimization remarks…".into());
        let result = log_tool(&mut command, token, |_, text| log(text.to_owned()))?;
        crate::project::write_file(&remarks, &result.stderr)?;
        ensure!(
            mir.exists() && ir.exists() && asm.exists(),
            "Cargo did not emit every requested artifact. Select a single target."
        );
        vec![mir, ir, asm, remarks]
    } else {
        let prepared = recipe.prepare(token, |text| log(text.to_owned()))?;
        let binary = prepared
            .binary
            .context("Specify binary in the workload recipe to inspect a native executable")?;
        binary_sizes(&binary, directory, token, log)?
    };
    let result = ArtifactReport {
        title: if compiler { "Compiler artifacts" } else { "Binary size" }.into(),
        directory: directory.to_owned(), files,
        trace_tables: vec![],
        summary: if compiler {
            "Actual Cargo target output with dependencies and configured flags. Remarks are emitted by the installed rustc LLVM backend."
        } else {
            "Mach-O section sizes and estimated symbol spans. Stripped symbols may be unavailable."
        }.into(),
    };
    write_json(&directory.join("artifacts.json"), &result)?;
    Ok(result)
}

/// Diff the real compiler/size files captured in two experiments.
pub(crate) fn diff_artifacts(
    baseline: &ArtifactReport,
    mut current: ArtifactReport,
    token: &Cancellation,
    mut log: impl FnMut(String),
) -> Result<ArtifactReport> {
    use std::io::Write;
    ensure!(
        baseline.title == current.title
            && matches!(current.title.as_str(), "Compiler artifacts" | "Binary size"),
        "Select a matching artifact baseline"
    );
    ensure!(
        baseline.directory != current.directory,
        "Pin a previous experiment to compare against"
    );
    let names = [
        "program.mir",
        "program.ll",
        "program.s",
        "compiler-remarks.txt",
        "sections.txt",
        "largest-symbols.txt",
        "namespace-sizes.txt",
    ];
    let scratch = tempfile::tempdir_in(&current.directory)?;
    let mut outputs = Vec::new();
    for name in names {
        let before = baseline.directory.join(name);
        let after = current.directory.join(name);
        if !before.is_file() || !after.is_file() {
            continue;
        }
        log(format!("Comparing {name}…"));
        let staged = scratch.path().join(format!("{name}.diff"));
        let mut file = std::fs::File::create(&staged)?;
        let mut write_error = None;
        let result = native::execute_observed(
            Command::new("/usr/bin/diff")
                .arg("-u")
                .arg(&before)
                .arg(&after),
            token,
            Duration::from_secs(120),
            |_, _| {},
            |_| {},
            Some(&mut |chunk| {
                if write_error.is_none() {
                    write_error = file.write_all(chunk).err();
                }
            }),
        )?;
        if let Some(error) = write_error {
            return Err(error.into());
        }
        ensure!(
            result.stopped.is_none() && matches!(result.code, Some(0 | 1)),
            "diff failed: {}",
            result.stderr
        );
        if result.code == Some(0) {
            file.write_all(b"Files are identical.\n")?;
        }
        let output = current.directory.join(format!("{name}.diff"));
        std::fs::rename(staged, &output)?;
        outputs.push(output);
    }
    ensure!(!outputs.is_empty(), "No matching artifact files");
    for output in outputs {
        if !current.files.contains(&output) {
            current.files.push(output);
        }
    }
    crate::project::write_file(
        &current.directory.join("diff-baseline.txt"),
        &baseline.directory.display().to_string(),
    )?;
    write_json(&current.directory.join("artifacts.json"), &current)?;
    Ok(current)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn builds_selected_cargo_binary_and_emits_actual_artifacts() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        std::fs::create_dir_all(root.join("src/bin"))?;
        std::fs::write(
            root.join("Cargo.toml"),
            "[package]\nname='fixture'\nversion='0.1.0'\nedition='2024'\n",
        )?;
        std::fs::write(
            root.join("src/main.rs"),
            "fn main() { println!(\"wrong target\"); }",
        )?;
        std::fs::write(
            root.join("src/bin/work.rs"),
            "fn main() { println!(\"{}\", std::hint::black_box(42)); }",
        )?;
        let recipe = Recipe {
            directory: root.to_owned(),
            command: vec![],
            cargo: Some(CargoTarget {
                bin: Some("work".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let token = Cancellation::default();
        let prepared = recipe.prepare(&token, |_| {})?;
        let output = checked(native::execute(
            &mut prepared.launch(&recipe, None),
            &token,
            Duration::from_secs(10),
            |_, _| {},
        )?)?;
        assert_eq!(output.stdout.trim(), "42");
        let artifacts = root.join("artifacts");
        std::fs::create_dir(&artifacts)?;
        collect_artifacts(&recipe, &artifacts, true, &token, |_| {})?;
        assert!(std::fs::read_to_string(artifacts.join("program.mir"))?.contains("fn main"));
        assert!(std::fs::read_to_string(artifacts.join("program.ll"))?.contains("define"));
        assert!(std::fs::read_to_string(artifacts.join("program.s"))?.contains("_main"));
        let sizes = root.join("sizes");
        std::fs::create_dir(&sizes)?;
        collect_artifacts(&recipe, &sizes, false, &token, |_| {})?;
        assert!(std::fs::read_to_string(sizes.join("sections.txt"))?.contains("__text"));
        assert!(std::fs::read_to_string(sizes.join("symbols.json"))?.contains("main"));
        let other = root.join("other");
        std::fs::create_dir(&other)?;
        std::fs::write(other.join("program.s"), "changed assembly\n")?;
        let baseline = ArtifactReport {
            title: "Compiler artifacts".into(),
            directory: artifacts.clone(),
            files: vec![artifacts.join("program.s")],
            summary: String::new(),
            trace_tables: vec![],
        };
        let candidate = ArtifactReport {
            title: baseline.title.clone(),
            directory: other.clone(),
            files: vec![other.join("program.s")],
            summary: String::new(),
            trace_tables: vec![],
        };
        let compared = diff_artifacts(&baseline, candidate, &token, |_| {})?;
        assert!(compared.files.iter().any(|f| f.ends_with("program.s.diff")));
        assert!(
            std::fs::read_to_string(other.join("program.s.diff"))?.contains("+changed assembly")
        );
        Ok(())
    }

    #[test]
    #[ignore = "Requires local Instruments and recording permissions"]
    fn live_lab_trace_and_export() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let recipe = Recipe {
            directory: dir.path().to_owned(),
            command: vec!["/bin/sleep".into(), "1".into()],
            timeout_seconds: 2,
            ..Default::default()
        };
        let token = Cancellation::default();
        let trace = record_trace(
            &recipe,
            TraceTemplate::TimeProfiler,
            dir.path(),
            &token,
            |log| println!("{log}"),
        )?;
        assert!(trace.trace_tables.contains(&"time-profile".to_owned()));
        let exported = export_trace_table(trace, "time-profile", &token, |log| println!("{log}"))?;
        assert!(
            exported
                .files
                .iter()
                .any(|f| f.ends_with("table-time-profile.xml"))
        );
        Ok(())
    }
}
