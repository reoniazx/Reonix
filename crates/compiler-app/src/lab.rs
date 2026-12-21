//! Reproducible local performance experiments and their persistent results.
mod artifacts;
mod benchmark;
mod insights;
mod opportunities;
mod profiles;
mod python_testing;
mod testing;
pub(crate) use artifacts::{
    ArtifactReport, TraceTemplate, collect_artifacts, diff_artifacts, export_trace_table,
    record_trace,
};
pub(crate) use benchmark::counters as counter_values;
pub(crate) use benchmark::{Benchmark, benchmark, compare};
pub(crate) use profiles::{
    Capture, DifferentialFrame, capture, compatible, differential, location,
};
pub(crate) use python_testing::{PythonTests, select_python};
pub(crate) use testing::{
    RustTests, SourceScope, TestReport, run_tests, select_external_tests, select_rust,
};

use crate::{
    native::{self, Stream},
    rust,
};
use anyhow::{Context, Result, bail, ensure};
use compiler_core::trace::Cancellation;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Commands are argument arrays so inputs never require shell interpolation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Recipe {
    pub name: String,
    pub directory: PathBuf,
    pub cargo: Option<CargoTarget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rust_tests: Option<RustTests>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub python_tests: Option<PythonTests>,
    pub build: Vec<String>,
    pub command: Vec<String>,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub build_env: BTreeMap<String, String>,
    pub stdin: Option<PathBuf>,
    pub expected_stdout: Option<String>,
    pub verify_stdout: bool,
    pub profile_size: Option<u64>,
    pub trace_attach_pid: Option<u32>,
    pub warmups: usize,
    pub runs: usize,
    pub timeout_seconds: u64,
    pub sizes: Vec<u64>,
    pub regression_percent: f64,
    pub performance: insights::Performance,
    pub binary: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct CargoTarget {
    pub package: Option<String>,
    pub bin: Option<String>,
    pub profile: String,
    pub features: Vec<String>,
    pub rustflags: Vec<String>,
    pub debug_info: Option<u8>,
    pub strip: Option<String>,
    pub no_default_features: bool,
    pub all_features: bool,
}

impl Default for CargoTarget {
    fn default() -> Self {
        Self {
            package: None,
            bin: None,
            profile: "release".into(),
            features: vec![],
            rustflags: vec![],
            debug_info: Some(1),
            strip: Some("none".into()),
            no_default_features: false,
            all_features: false,
        }
    }
}

impl Default for Recipe {
    fn default() -> Self {
        Self {
            name: "Local workload".into(),
            directory: std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/tmp")),
            cargo: None,
            rust_tests: None,
            python_tests: None,
            build: vec![],
            command: vec!["/usr/bin/true".into()],
            args: vec![],
            env: BTreeMap::new(),
            build_env: BTreeMap::new(),
            stdin: None,
            expected_stdout: None,
            verify_stdout: true,
            profile_size: None,
            trace_attach_pid: None,
            warmups: 2,
            runs: 10,
            timeout_seconds: 30,
            sizes: vec![],
            regression_percent: 5.,
            performance: Default::default(),
            binary: None,
        }
    }
}

impl Recipe {
    pub fn parse(text: &str) -> Result<Self> {
        let mut recipe: Self = serde_json::from_str(text).context("Invalid workload JSON")?;
        recipe.directory = recipe
            .directory
            .canonicalize()
            .context("Workload directory")?;
        ensure!(
            recipe.directory.is_dir(),
            "Workload directory must be a directory"
        );
        ensure!(!recipe.name.trim().is_empty(), "Name the experiment");
        ensure!((1..=500).contains(&recipe.runs), "runs must be 1–500");
        ensure!(recipe.warmups <= 100, "warmups must be 0–100");
        ensure!(
            (1..=3600).contains(&recipe.timeout_seconds),
            "timeout_seconds must be 1–3600"
        );
        ensure!(
            recipe.regression_percent.is_finite()
                && (0.0..=100.0).contains(&recipe.regression_percent),
            "regression_percent must be 0–100"
        );
        recipe.performance.validate(&recipe.sizes)?;
        ensure!(recipe.sizes.len() <= 32, "Use at most 32 input sizes");
        ensure!(
            recipe.sizes.windows(2).all(|w| w[0] < w[1]) && recipe.sizes.iter().all(|n| *n > 0),
            "sizes must be positive and strictly increasing"
        );
        ensure!(
            (recipe.runs + recipe.warmups) * recipe.sizes.len().max(1) <= 5000,
            "Use at most 5,000 launches per experiment"
        );
        if let Some(cargo) = &recipe.cargo {
            ensure!(
                recipe.directory.join("Cargo.toml").is_file(),
                "No Cargo.toml in workload directory"
            );
            ensure!(
                recipe.command.is_empty() && recipe.build.is_empty(),
                "Cargo recipes use cargo and args. Clear command and build."
            );
            ensure!(
                !cargo.profile.is_empty()
                    && cargo
                        .profile
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)),
                "Specify a valid Cargo profile"
            );
            ensure!(
                cargo.debug_info.is_none_or(|value| value <= 2),
                "cargo.debug_info must be 0, 1 or 2"
            );
            ensure!(
                cargo
                    .strip
                    .as_ref()
                    .is_none_or(|value| matches!(value.as_str(), "none" | "debuginfo" | "symbols")),
                "Invalid cargo.strip"
            );
        } else if recipe.rust_tests.is_none() && recipe.python_tests.is_none() {
            ensure!(
                recipe.trace_attach_pid.is_some()
                    || recipe.command.first().is_some_and(|v| !v.trim().is_empty()),
                "Specify a command executable"
            );
        }
        if let Some(tests) = &mut recipe.rust_tests {
            tests.validate(&recipe.directory, recipe.cargo.is_some())?;
            ensure!(
                recipe.command.is_empty() && recipe.build.is_empty() && recipe.args.is_empty(),
                "Rust test scopes choose exact test arguments automatically. Clear command, build and args."
            );
            ensure!(
                recipe.sizes.is_empty() && recipe.trace_attach_pid.is_none(),
                "Rust test scopes use fixed test inputs. Configure inputs in the test or driver."
            );
        }
        if let Some(tests) = &mut recipe.python_tests {
            tests.validate(&recipe.directory)?;
            ensure!(
                recipe.rust_tests.is_none()
                    && recipe.cargo.is_none()
                    && recipe.command.is_empty()
                    && recipe.build.is_empty()
                    && recipe.args.is_empty(),
                "Python test scopes use python_tests. Clear rust_tests, cargo, command, build and args."
            );
            ensure!(
                recipe.sizes.is_empty() && recipe.trace_attach_pid.is_none(),
                "Python test scopes use fixed inputs. Configure inputs in the test or driver."
            );
        }
        ensure!(
            recipe.trace_attach_pid.is_none_or(|pid| pid > 0),
            "trace_attach_pid must be a nonzero process ID"
        );
        ensure!(
            recipe.build.first().is_none_or(|v| !v.trim().is_empty()),
            "Specify a build executable"
        );
        ensure!(
            recipe.sizes.is_empty()
                || recipe
                    .command
                    .iter()
                    .chain(&recipe.args)
                    .any(|v| v.contains("{n}")),
            "Use {{n}} in command or args for an input-size sweep"
        );
        ensure!(
            recipe
                .profile_size
                .is_none_or(|size| recipe.sizes.contains(&size)),
            "profile_size must be included in sizes"
        );
        for (key, value) in recipe.env.iter().chain(&recipe.build_env) {
            ensure!(
                !key.is_empty() && !key.contains(['=', '\0']) && !value.contains('\0'),
                "Invalid environment entry"
            );
        }
        if let Some(path) = &mut recipe.stdin {
            *path = recipe
                .directory
                .join(&*path)
                .canonicalize()
                .context("Workload stdin file")?;
            ensure!(path.is_file(), "stdin must be a regular file");
        }
        Ok(recipe)
    }

    pub fn cases(&self) -> Vec<Option<u64>> {
        if self.sizes.is_empty() {
            vec![None]
        } else {
            self.sizes.iter().copied().map(Some).collect()
        }
    }

    pub fn profile_input(&self) -> Option<u64> {
        self.profile_size.or_else(|| self.sizes.first().copied())
    }

    pub fn timeout(&self) -> Duration {
        Duration::from_secs(self.timeout_seconds)
    }

    pub fn prepare(&self, token: &Cancellation, mut log: impl FnMut(&str)) -> Result<Prepared> {
        ensure!(!token.is_cancelled(), "Cancelled");
        if let Some(tests) = &self.rust_tests {
            let mut suites = testing::prepare_rust_tests(self, tests, token, &mut log)?;
            ensure!(
                suites.len() == 1,
                "Found multiple test targets. Run tests executes all of them. For performance choose one rust_tests.target:\n{}",
                suites
                    .iter()
                    .filter_map(|suite| suite.label.as_deref())
                    .collect::<Vec<_>>()
                    .join("\n")
            );
            return Ok(suites.remove(0));
        }
        if let Some(tests) = &self.python_tests {
            return python_testing::prepare_python_tests(self, tests, token);
        }
        let build_started = std::time::Instant::now();
        let executable = if let Some(target) = &self.cargo {
            let mut command = self.cargo_command("build", target);
            if target.bin.is_none() {
                command.arg("--bins");
            }
            command.arg("--message-format=json-render-diagnostics");
            let mut pending = Vec::new();
            let mut binaries = BTreeMap::new();
            let mut consume = |line: &[u8]| {
                if let Ok(value) = serde_json::from_slice::<serde_json::Value>(line)
                    && value["reason"] == "compiler-artifact"
                    && value["target"]["kind"]
                        .as_array()
                        .is_some_and(|k| k.iter().any(|v| v == "bin"))
                    && let Some(path) = value["executable"].as_str()
                {
                    binaries.insert(path.to_owned(), PathBuf::from(path));
                }
            };
            let result = native::execute_observed(
                &mut command,
                token,
                Duration::from_secs(1800),
                |_, text| log(text),
                |_| {},
                Some(&mut |chunk| {
                    pending.extend_from_slice(chunk);
                    while let Some(end) = pending.iter().position(|&b| b == b'\n') {
                        consume(&pending[..end]);
                        pending.drain(..=end);
                    }
                }),
            )?;
            if !pending.is_empty() {
                consume(&pending);
            }
            checked(result)?;
            ensure!(
                binaries.len() == 1,
                "Found {} Cargo executables. Set cargo.package and cargo.bin to choose one.",
                binaries.len()
            );
            binaries.into_values().next().context("No Cargo binary")?
        } else {
            ensure!(
                self.command.first().is_some_and(|v| !v.trim().is_empty()),
                "Specify a launch command to benchmark, profile or inspect a binary"
            );
            if !self.build.is_empty() {
                let mut command = command(&self.build, &self.directory);
                command.envs(&self.build_env);
                checked(native::execute(
                    &mut command,
                    token,
                    Duration::from_secs(1800),
                    |_, text| log(text),
                )?)?;
            }
            PathBuf::from(&self.command[0])
        };
        let elapsed = build_started.elapsed();
        let binary = if self.cargo.is_some() {
            Some(executable.clone())
        } else if let Some(path) = &self.binary {
            Some(self.directory.join(path))
        } else {
            let path = self.directory.join(&executable);
            path.is_file().then_some(path)
        };
        let mut args = if self.cargo.is_some() {
            vec![]
        } else {
            self.command[1..].to_vec()
        };
        args.extend(self.args.iter().cloned());
        Ok(Prepared {
            executable,
            args,
            binary,
            build_seconds: elapsed.as_secs_f64(),
            directory: None,
            label: None,
            selection: None,
            _temporary: None,
        })
    }

    fn cargo_command(&self, verb: &str, target: &CargoTarget) -> Command {
        let mut command = Command::new(rust::tool("cargo"));
        command
            .current_dir(&self.directory)
            .arg(verb)
            .arg("--profile")
            .arg(&target.profile)
            .envs(&self.build_env);
        if let Some(debug) = target.debug_info {
            command
                .arg("--config")
                .arg(format!("profile.{}.debug={debug}", target.profile));
        }
        if let Some(strip) = &target.strip {
            command
                .arg("--config")
                .arg(format!("profile.{}.strip=\"{strip}\"", target.profile));
        }
        if target.no_default_features {
            command.arg("--no-default-features");
        }
        if target.all_features {
            command.arg("--all-features");
        }
        if let Some(package) = &target.package {
            command.args(["--package", package]);
        }
        if let Some(bin) = &target.bin {
            command.args(["--bin", bin]);
        }
        if !target.features.is_empty() {
            command.arg("--features").arg(target.features.join(","));
        }
        if !target.rustflags.is_empty() {
            command.env("CARGO_ENCODED_RUSTFLAGS", target.rustflags.join("\x1f"));
        }
        command
    }
}

#[derive(Debug)]
pub(crate) struct Prepared {
    pub executable: PathBuf,
    pub args: Vec<String>,
    pub binary: Option<PathBuf>,
    pub build_seconds: f64,
    pub directory: Option<PathBuf>,
    pub label: Option<String>,
    selection: Option<Vec<String>>,
    _temporary: Option<std::sync::Arc<tempfile::TempDir>>,
}

impl Prepared {
    fn test_selection(&self) -> Option<Vec<String>> {
        self.selection.clone()
    }

    pub fn launch(&self, recipe: &Recipe, size: Option<u64>) -> Command {
        let substitute = |value: &str| match size {
            Some(n) => value.replace("{n}", &n.to_string()),
            None => value.to_owned(),
        };
        let executable = substitute(&self.executable.to_string_lossy());
        let path = if executable == "cargo" || executable == "rustc" {
            rust::tool(&executable)
        } else {
            PathBuf::from(executable)
        };
        let mut command = Command::new(path);
        command
            .current_dir(self.directory.as_ref().unwrap_or(&recipe.directory))
            .args(self.args.iter().map(|arg| substitute(arg)))
            .envs(&recipe.env);
        command
    }
}

pub(crate) fn command(argv: &[String], directory: &Path) -> Command {
    let mut command = Command::new(if matches!(argv[0].as_str(), "cargo" | "rustc") {
        rust::tool(&argv[0])
    } else {
        PathBuf::from(&argv[0])
    });
    command.args(&argv[1..]).current_dir(directory);
    command
}

pub(crate) fn checked(result: native::Captured) -> Result<native::Captured> {
    if !result.success() {
        bail!(
            "Workload failed (exit {:?}, {:?})\n{}",
            result.code,
            result.stopped,
            result.stderr.trim()
        );
    }
    Ok(result)
}

/// Separate directories keep artifacts and completed runs immutable.
pub(crate) fn storage() -> Result<PathBuf> {
    let root = if let Some(path) = std::env::var_os("REONIX_LAB_PATH") {
        PathBuf::from(path)
    } else {
        PathBuf::from(std::env::var_os("HOME").context("Missing home directory")?)
            .join("Library/Application Support/Reonix/Lab")
    };
    std::fs::create_dir_all(&root)?;
    Ok(root.canonicalize()?)
}

pub(crate) fn run_directory(root: &Path) -> Result<PathBuf> {
    Ok(tempfile::Builder::new()
        .prefix(&format!("run-{}-", timestamp()))
        .tempdir_in(root)?
        .keep())
}

/// Completed runs are shared by the native workbench and local agent clients.
#[derive(Debug)]
pub(crate) enum LabResult {
    Tests(TestReport),
    Benchmark(Benchmark),
    Profile(Capture),
    Artifacts(ArtifactReport),
}

#[derive(Clone, Debug)]
pub(crate) struct HistoryEntry {
    pub directory: PathBuf,
    pub project: PathBuf,
    pub name: String,
    pub kind: &'static str,
}

impl HistoryEntry {
    pub fn label(&self) -> String {
        format!("{} · {}", self.name, self.kind)
    }
}

pub(crate) fn history(root: &Path) -> Result<Vec<HistoryEntry>> {
    let mut entries: Vec<_> = std::fs::read_dir(root)?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let directory = entry.path();
            let kind = if directory.join("tests.json").is_file() {
                "Tests"
            } else if directory.join("benchmark.json").is_file() {
                "Benchmark"
            } else if directory.join("capture.json").is_file() {
                "Profile"
            } else if directory.join("artifacts.json").is_file() {
                "Artifacts"
            } else {
                return None;
            };
            let recipe: Recipe =
                serde_json::from_slice(&std::fs::read(directory.join("recipe.json")).ok()?).ok()?;
            Some(HistoryEntry {
                directory,
                project: recipe.directory,
                name: recipe.name,
                kind,
            })
        })
        .collect();
    entries.sort_by_cached_key(|entry| {
        std::cmp::Reverse((
            std::fs::metadata(&entry.directory)
                .and_then(|metadata| metadata.created())
                .ok(),
            entry.directory.clone(),
        ))
    });
    Ok(entries)
}

pub(crate) fn read_result(directory: &Path) -> Result<LabResult> {
    if directory.join("tests.json").is_file() {
        let path = directory.join("tests.json");
        ensure!(
            path.metadata()?.len() <= 64 * 1024 * 1024,
            "Test report is too large"
        );
        Ok(LabResult::Tests(serde_json::from_slice(&std::fs::read(
            path,
        )?)?))
    } else if directory.join("benchmark.json").is_file() {
        Ok(LabResult::Benchmark(Benchmark::load(
            &directory.join("benchmark.json"),
        )?))
    } else if directory.join("capture.json").is_file() {
        Ok(LabResult::Profile(Capture::load(
            &directory.join("capture.json"),
        )?))
    } else {
        let path = directory.join("artifacts.json");
        ensure!(
            path.metadata()?.len() <= 64 * 1024 * 1024,
            "Artifact report is too large"
        );
        Ok(LabResult::Artifacts(serde_json::from_slice(
            &std::fs::read(path)?,
        )?))
    }
}

/// A stable content fingerprint detects accidental dataset or executable changes.
pub(crate) fn fingerprint_file(path: &Path) -> Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut buffer = [0u8; 64 * 1024];
    let mut hash = 0xcbf29ce484222325u64;
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        for &byte in &buffer[..count] {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    }
    Ok(format!("{hash:016x}"))
}

pub(crate) fn timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(crate) fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    crate::project::write_file(path, &serde_json::to_string_pretty(value)?)?;
    Ok(())
}

pub(crate) fn log_tool(
    cmd: &mut Command,
    token: &Cancellation,
    log: impl FnMut(Stream, &str),
) -> Result<native::Captured> {
    checked(native::execute(cmd, token, Duration::from_secs(300), log)?)
}
