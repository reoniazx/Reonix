//! Independent process launches, descriptive statistics, and baseline comparisons.
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Statistics {
    pub min: f64,
    pub median: f64,
    pub mean: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
    pub stddev: f64,
}

impl Statistics {
    pub fn of(values: &[f64]) -> Option<Self> {
        if values.is_empty() || values.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let mut sorted = values.to_vec();
        sorted.sort_by(f64::total_cmp);
        let count = sorted.len() as f64;
        let mean = sorted.iter().sum::<f64>() / count;
        let percentile = |p: f64| {
            let position = p * (count - 1.);
            let start = position.floor() as usize;
            let end = position.ceil() as usize;
            sorted[start] + (sorted[end] - sorted[start]) * position.fract()
        };
        Some(Self {
            min: sorted[0],
            median: percentile(0.5),
            mean,
            p95: percentile(0.95),
            p99: percentile(0.99),
            max: sorted[sorted.len() - 1],
            stddev: (sorted.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (count - 1.).max(1.))
                .sqrt(),
        })
    }
}

/// Numeric metrics retain units and precision in the saved result.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Sample {
    pub elapsed_seconds: f64,
    pub counters: BTreeMap<String, f64>,
    pub stdout_hash: String,
    #[serde(default)]
    pub stdout_bytes: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Case {
    pub size: Option<u64>,
    pub samples: Vec<Sample>,
}

impl Case {
    pub fn metrics(&self) -> BTreeMap<String, Statistics> {
        let mut values = BTreeMap::<String, Vec<f64>>::new();
        for sample in &self.samples {
            values
                .entry("elapsed (s)".into())
                .or_default()
                .push(sample.elapsed_seconds);
            for (key, value) in &sample.counters {
                values.entry(key.clone()).or_default().push(*value);
            }
        }
        values
            .into_iter()
            .filter_map(|(key, values)| {
                // Do not compare a selectively missing counter as if all runs provided it.
                (values.len() == self.samples.len())
                    .then(|| Statistics::of(&values))
                    .flatten()
                    .map(|s| (key, s))
            })
            .collect()
    }

    pub fn stable_output(&self) -> bool {
        self.samples.first().is_some_and(|first| {
            self.samples
                .iter()
                .all(|s| s.stdout_hash == first.stdout_hash)
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Benchmark {
    pub version: u32,
    pub recipe: Recipe,
    pub created: u64,
    pub machine: String,
    #[serde(default)]
    pub input_fingerprint: Option<String>,
    #[serde(default)]
    pub executable_fingerprint: Option<String>,
    #[serde(default)]
    pub revision: Option<String>,
    pub build_seconds: f64,
    #[serde(default)]
    pub test_selection: Option<Vec<String>>,
    pub cases: Vec<Case>,
}

impl Benchmark {
    pub fn load(path: &Path) -> Result<Self> {
        ensure!(
            path.metadata()?.len() <= 32 * 1024 * 1024,
            "Benchmark report is too large"
        );
        let result: Self = serde_json::from_slice(&std::fs::read(path)?)?;
        ensure!(
            result.version == 1
                && !result.cases.is_empty()
                && result.cases.iter().all(|c| !c.samples.is_empty()),
            "Unsupported or incomplete benchmark report"
        );
        Ok(result)
    }

    /// Measure the observed scaling exponent between consecutive input sizes.
    pub fn scaling(&self) -> Vec<(u64, u64, f64)> {
        self.cases
            .windows(2)
            .filter_map(|window| {
                let a = window[0].size?;
                let b = window[1].size?;
                let before = window[0].metrics().get("elapsed (s)")?.median;
                let after = window[1].metrics().get("elapsed (s)")?.median;
                (before > 0. && after > 0. && b > a).then_some((
                    a,
                    b,
                    (after / before).ln() / (b as f64 / a as f64).ln(),
                ))
            })
            .collect()
    }
}

fn machine() -> String {
    let output = Command::new("/usr/sbin/sysctl")
        .args(["-n", "hw.model", "hw.memsize", "hw.ncpu", "kern.osversion"])
        .output();
    let description = output
        .ok()
        .filter(|v| v.status.success())
        .map(|v| {
            String::from_utf8_lossy(&v.stdout)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    format!("{} {}", std::env::consts::ARCH, description)
}

pub(crate) fn counters(text: &str) -> BTreeMap<String, f64> {
    let mut counters = BTreeMap::new();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let Some(first) = fields.next() else { continue };
        if matches!(first, "user" | "sys") {
            if let Some(value) = fields.next().and_then(|v| v.parse::<f64>().ok()) {
                counters.insert(format!("{first} (s)"), value);
            }
            continue;
        }
        let Ok(value) = first.parse::<f64>() else {
            continue;
        };
        let label = fields.collect::<Vec<_>>().join(" ");
        let name = match label.as_str() {
            "instructions retired" => "instructions",
            "cycles elapsed" => "cycles",
            "peak memory footprint" => "peak footprint (bytes)",
            "maximum resident set size" => "max RSS (bytes)",
            "page reclaims" => "page reclaims",
            "page faults" => "page faults",
            "block input operations" => "block reads",
            "block output operations" => "block writes",
            "voluntary context switches" => "voluntary context switches",
            "involuntary context switches" => "involuntary context switches",
            _ => continue,
        };
        counters.insert(name.to_owned(), value);
    }
    if let (Some(instructions), Some(cycles)) =
        (counters.get("instructions"), counters.get("cycles"))
        && *cycles > 0.
    {
        counters.insert("IPC".into(), instructions / cycles);
    }
    counters
}

pub(crate) fn benchmark(
    recipe: Recipe,
    directory: &Path,
    token: &Cancellation,
    mut progress: impl FnMut(String),
) -> Result<Benchmark> {
    progress("Preparing workload (build is excluded from measurements)…".into());
    let prepared = recipe.prepare(token, |text| progress(text.to_owned()))?;
    let input_fingerprint = recipe.stdin.as_deref().map(fingerprint_file).transpose()?;
    let executable_fingerprint = prepared
        .binary
        .as_deref()
        .filter(|path| path.is_file())
        .map(fingerprint_file)
        .transpose()?;
    let revision = Command::new("/usr/bin/git")
        .current_dir(&recipe.directory)
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned());
    let mut report = Benchmark {
        version: 1,
        recipe,
        created: timestamp(),
        machine: machine(),
        input_fingerprint,
        executable_fingerprint,
        revision,
        build_seconds: prepared.build_seconds,
        test_selection: prepared.test_selection(),
        cases: vec![],
    };
    let recipe = &report.recipe;
    let timings = directory.join("time.txt");
    let cases = recipe.cases();
    let total = (recipe.warmups + recipe.runs) * cases.len();
    let mut completed = 0;
    for size in cases {
        let mut case = Case {
            size,
            samples: Vec::with_capacity(recipe.runs),
        };
        for index in 0..recipe.warmups + recipe.runs {
            ensure!(!token.is_cancelled(), "Benchmark cancelled");
            let warmup = index < recipe.warmups;
            progress(format!(
                "{} {}/{} · {}",
                if warmup { "Warmup" } else { "Measure" },
                completed + 1,
                total,
                size.map_or("default input".into(), |n| format!("n = {n}"))
            ));
            let launch = prepared.launch(recipe, size);
            let mut command = Command::new("/usr/bin/time");
            command
                .current_dir(launch.get_current_dir().unwrap_or(&recipe.directory))
                .envs(&recipe.env)
                .args(["-lp", "-o"])
                .arg(&timings)
                .arg(launch.get_program())
                .args(launch.get_args());
            let mut hash = 0xcbf29ce484222325u64;
            let mut stdout_bytes = 0usize;
            let mut output_matches = true;
            let mut preview = Vec::new();
            let result = native::execute_with_input(
                &mut command,
                token,
                recipe.timeout(),
                recipe.stdin.as_deref(),
                |_, _| {},
                |_| {},
                Some(&mut |chunk| {
                    if preview.len() < 16 * 1024 {
                        preview.extend_from_slice(
                            &chunk[..chunk.len().min(16 * 1024 - preview.len())],
                        );
                    }
                    for &byte in chunk {
                        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
                    }
                    let end = stdout_bytes.saturating_add(chunk.len());
                    if let Some(expected) = &recipe.expected_stdout {
                        output_matches &= expected.as_bytes().get(stdout_bytes..end) == Some(chunk);
                    }
                    stdout_bytes = end;
                }),
            )?;
            if !result.success() && !preview.is_empty() {
                progress(String::from_utf8_lossy(&preview).into_owned());
            }
            let result = checked(result)?;
            if let Some(expected) = &recipe.expected_stdout {
                ensure!(
                    output_matches && stdout_bytes == expected.len(),
                    "Output differs from expected_stdout at launch {}",
                    completed + 1
                );
            }
            if !warmup {
                case.samples.push(Sample {
                    elapsed_seconds: result.elapsed.as_secs_f64(),
                    counters: counters(&std::fs::read_to_string(&timings)?),
                    stdout_hash: format!("{hash:016x}"),
                    stdout_bytes,
                });
            }
            completed += 1;
        }
        report.cases.push(case);
    }
    ensure!(!token.is_cancelled(), "Benchmark cancelled");
    ensure!(
        recipe.stdin.as_deref().map(fingerprint_file).transpose()? == report.input_fingerprint,
        "stdin changed during the experiment"
    );
    ensure!(
        prepared
            .binary
            .as_deref()
            .filter(|path| path.is_file())
            .map(fingerprint_file)
            .transpose()?
            == report.executable_fingerprint,
        "Executable changed during the experiment"
    );
    // Keep the full per-launch data accessible to other lab tools.
    let mut csv = String::from("input_size,run,metric,value\n");
    for case in &report.cases {
        let size = case.size.map_or(String::new(), |n| n.to_string());
        for (i, sample) in case.samples.iter().enumerate() {
            csv.push_str(&format!(
                "{size},{},elapsed (s),{}\n",
                i + 1,
                sample.elapsed_seconds
            ));
            for (name, value) in &sample.counters {
                csv.push_str(&format!("{size},{},{name},{value}\n", i + 1));
            }
        }
    }
    crate::project::write_file(&directory.join("samples.csv"), &csv)?;
    write_json(&directory.join("benchmark.json"), &report)?;
    Ok(report)
}

#[derive(Clone, Debug)]
pub(crate) struct Comparison {
    pub size: Option<u64>,
    pub metric: String,
    pub baseline: f64,
    pub current: f64,
    pub change_percent: f64,
    pub regression: bool,
}

pub(crate) fn compare(before: &Benchmark, after: &Benchmark) -> Result<Vec<Comparison>> {
    let a = &before.recipe;
    let b = &after.recipe;
    ensure!(
        before.machine == after.machine,
        "Reports were measured on different machine/OS descriptions"
    );
    ensure!(
        a.directory == b.directory
            && a.command == b.command
            && a.args == b.args
            && a.stdin == b.stdin
            && a.env == b.env
            && a.sizes == b.sizes,
        "Workload directory, executable, arguments, input sizes, stdin and runtime environment must match"
    );
    ensure!(
        a.cargo.as_ref().map(|c| (&c.package, &c.bin))
            == b.cargo.as_ref().map(|c| (&c.package, &c.bin)),
        "Cargo targets differ"
    );
    ensure!(
        testing::same_scope(&a.rust_tests, &b.rust_tests)
            && a.python_tests == b.python_tests
            && before.test_selection == after.test_selection,
        "Selected tests or driver differ"
    );
    ensure!(
        a.warmups == b.warmups && a.runs == b.runs,
        "Warmup and measurement counts differ"
    );
    ensure!(
        before.input_fingerprint == after.input_fingerprint,
        "stdin contents changed"
    );
    ensure!(
        a.verify_stdout == b.verify_stdout,
        "Stdout verification policy differs"
    );
    let mut comparisons = Vec::new();
    for current in &after.cases {
        let previous = before
            .cases
            .iter()
            .find(|c| c.size == current.size)
            .context("Baseline input size missing")?;
        ensure!(
            !b.verify_stdout
                || (previous.stable_output()
                    && current.stable_output()
                    && previous.samples[0].stdout_hash == current.samples[0].stdout_hash),
            "Workload stdout changed or varied between launches; cannot validate comparable results"
        );
        let old = previous.metrics();
        for (metric, stats) in current.metrics() {
            let Some(prior) = old.get(&metric) else {
                continue;
            };
            if prior.median <= 0. {
                continue;
            }
            let change_percent = (stats.median / prior.median - 1.) * 100.;
            let regression = if metric == "IPC" {
                change_percent < -b.regression_percent
            } else {
                change_percent > b.regression_percent
            };
            comparisons.push(Comparison {
                size: current.size,
                metric,
                baseline: prior.median,
                current: stats.median,
                change_percent,
                regression,
            });
        }
    }
    Ok(comparisons)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn statistics_and_counters_preserve_units_and_precision() {
        let values = Statistics::of(&[1., 2., 3., 4., 5.]).unwrap();
        assert_eq!(values.median, 3.);
        assert!((values.p95 - 4.8).abs() < 1e-12);
        assert!((values.stddev - 2.5f64.sqrt()).abs() < 1e-12);
        let values = counters(
            "real 0.02\nuser 0.01\n 200 instructions retired\n 100 cycles elapsed\n 123 peak memory footprint\n",
        );
        assert_eq!(values["IPC"], 2.);
        assert_eq!(values["peak footprint (bytes)"], 123.);
    }

    #[test]
    fn runs_real_workload_with_input_and_persists_samples() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let input = dir.path().join("input");
        std::fs::write(&input, "lab\n")?;
        let recipe = Recipe {
            directory: dir.path().into(),
            command: vec!["/bin/cat".into()],
            stdin: Some(input),
            expected_stdout: Some("lab\n".into()),
            runs: 3,
            warmups: 1,
            ..Default::default()
        };
        let report = benchmark(recipe, dir.path(), &Cancellation::default(), |_| {})?;
        assert_eq!(report.cases[0].samples.len(), 3);
        assert!(report.cases[0].stable_output());
        assert!(
            report.cases[0]
                .samples
                .iter()
                .all(|s| s.elapsed_seconds > 0.)
        );
        assert!(dir.path().join("samples.csv").is_file());
        let saved = Benchmark::load(&dir.path().join("benchmark.json"))?;
        assert!(!compare(&saved, &report)?.iter().any(|c| c.regression));
        let mut changed = saved.clone();
        changed.input_fingerprint = Some("different".into());
        assert!(compare(&saved, &changed).is_err());
        let mut changed = saved.clone();
        changed.cases[0].samples[0].stdout_hash = "changed".into();
        assert!(compare(&saved, &changed).is_err());
        Ok(())
    }
}
