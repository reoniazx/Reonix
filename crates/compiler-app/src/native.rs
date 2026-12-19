//! Native build and execution. All subprocesses run on worker threads.
use anyhow::{Context, Result, bail};
use compiler_core::{backend::RUNTIME_C, trace::Cancellation};
use std::{
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

pub const OUTPUT_LIMIT: usize = 1_048_576;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    Cancelled,
    Timeout,
    OutputLimit,
}
#[derive(Debug)]
pub struct Captured {
    pub stdout: String,
    pub stderr: String,
    pub code: Option<i32>,
    pub stopped: Option<StopReason>,
    pub elapsed: Duration,
}
impl Captured {
    pub fn success(&self) -> bool {
        self.code == Some(0) && self.stopped.is_none()
    }
}
#[derive(Debug)]
pub struct NativeArtifact {
    pub directory: tempfile::TempDir,
    pub executable: PathBuf,
    pub disassembly: String,
    pub log: String,
}

fn drain_pipe(
    mut pipe: impl Read + Send + 'static,
    stream: Stream,
    sender: mpsc::SyncSender<(Stream, Vec<u8>)>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut buffer = [0; 4096];
        loop {
            match pipe.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if sender.send((stream, buffer[..n].to_vec())).is_err() {
                        break;
                    }
                }
            }
        }
    })
}

pub fn execute(
    command: &mut Command,
    cancellation: &Cancellation,
    timeout: Duration,
    output: impl FnMut(Stream, &str),
) -> Result<Captured> {
    execute_observed(command, cancellation, timeout, output, |_| {}, None)
}

// Profiler exports can exceed the console budget. Stream those bytes directly
// to the parser, retaining normal limits for the program and diagnostics.
pub type DataSink<'a> = &'a mut dyn FnMut(&[u8]);
pub fn execute_observed(
    command: &mut Command,
    cancellation: &Cancellation,
    timeout: Duration,
    output: impl FnMut(Stream, &str),
    started: impl FnOnce(u32),
    data: Option<DataSink<'_>>,
) -> Result<Captured> {
    execute_with_input(command, cancellation, timeout, None, output, started, data)
}

/// Measure the child's lifetime independently of the console polling interval.
/// An optional file supplies repeatable, noninteractive workload input.
pub fn execute_with_input(
    command: &mut Command,
    cancellation: &Cancellation,
    timeout: Duration,
    input: Option<&std::path::Path>,
    mut output: impl FnMut(Stream, &str),
    started: impl FnOnce(u32),
    mut data: Option<DataSink<'_>>,
) -> Result<Captured> {
    use rustix::process::{Pid, Signal, kill_process_group};
    use std::os::unix::process::CommandExt;
    if cancellation.is_cancelled() {
        return Ok(Captured {
            stdout: String::new(),
            stderr: String::new(),
            code: None,
            stopped: Some(StopReason::Cancelled),
            elapsed: Duration::ZERO,
        });
    }
    let stdin = match input {
        Some(path) => Stdio::from(
            std::fs::File::open(path)
                .with_context(|| format!("opening stdin {}", path.display()))?,
        ),
        None => Stdio::null(),
    };
    let start = Instant::now();
    let mut child = command
        .process_group(0)
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("starting {}", command.get_program().to_string_lossy()))?;
    let pid = Pid::from_child(&child);
    let (sender, receiver) = mpsc::sync_channel(64);
    let stdout = drain_pipe(
        child.stdout.take().context("capturing stdout")?,
        Stream::Stdout,
        sender.clone(),
    );
    let stderr = drain_pipe(
        child.stderr.take().context("capturing stderr")?,
        Stream::Stderr,
        sender,
    );
    let (exited, exit_status) = mpsc::sync_channel(1);
    let waiter = thread::spawn(move || {
        let status = child.wait();
        let _ = exited.send((status, start.elapsed()));
    });
    started(pid.as_raw_nonzero().get() as u32);
    let mut captured = Captured {
        stdout: String::new(),
        stderr: String::new(),
        code: None,
        stopped: None,
        elapsed: Duration::ZERO,
    };
    let mut status = None;
    let mut pipes_closed = false;
    let mut total = 0usize;
    while status.is_none() || !pipes_closed {
        if status.is_none()
            && let Ok((exit, elapsed)) = exit_status.try_recv()
        {
            status = Some(exit);
            captured.elapsed = elapsed;
        }
        if captured.stopped.is_none() {
            if cancellation.is_cancelled() {
                captured.stopped = Some(StopReason::Cancelled);
            } else if start.elapsed() >= timeout && (status.is_none() || !pipes_closed) {
                captured.stopped = Some(StopReason::Timeout);
            }
            if captured.stopped.is_some() {
                let _ = kill_process_group(pid, Signal::KILL);
            }
        }
        match receiver.recv_timeout(Duration::from_millis(5)) {
            Ok((stream, bytes)) => {
                if stream == Stream::Stdout
                    && let Some(sink) = data.as_mut()
                {
                    sink(&bytes);
                    continue;
                }
                let remaining = OUTPUT_LIMIT.saturating_sub(total);
                let keep = bytes.len().min(remaining);
                total += keep;
                let text = String::from_utf8_lossy(&bytes[..keep]);
                match stream {
                    Stream::Stdout => captured.stdout.push_str(&text),
                    Stream::Stderr => captured.stderr.push_str(&text),
                };
                output(stream, &text);
                if keep < bytes.len() && captured.stopped.is_none() {
                    captured.stopped = Some(StopReason::OutputLimit);
                    let _ = kill_process_group(pid, Signal::KILL);
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                pipes_closed = true;
                if status.is_none() {
                    thread::sleep(Duration::from_millis(1));
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if captured.stopped.is_some() && status.is_some() {
            // The target's process group has been stopped. A detached descendant
            // can hold a pipe indefinitely, so do not wait for it after cancellation.
            break;
        }
    }
    if pipes_closed {
        let _ = stdout.join();
        let _ = stderr.join();
    }
    let _ = waiter.join();
    captured.code = status.context("missing process exit status")??.code();
    Ok(captured)
}

fn run_tool(
    command: &mut Command,
    cancellation: &Cancellation,
    log: &mut String,
) -> Result<String> {
    log.push_str(&format!(
        "$ {} {}\n",
        command.get_program().to_string_lossy(),
        command
            .get_args()
            .map(|v| v.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ")
    ));
    let result = execute(command, cancellation, Duration::from_secs(30), |_, text| {
        log.push_str(text)
    })?;
    if !result.success() {
        bail!(
            "native tool failed (exit {:?}, {:?})\n{}",
            result.code,
            result.stopped,
            result.stderr
        );
    }
    Ok(result.stdout)
}

pub fn build(source: &str, assembly: &str, cancellation: &Cancellation) -> Result<NativeArtifact> {
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        bail!("native builds require an Apple Silicon Mac");
    }
    let directory = tempfile::Builder::new()
        .prefix("reonix-")
        .tempdir()
        .context("creating native build directory")?;
    let dir = directory.path();
    std::fs::write(dir.join("program.mini"), source)?;
    std::fs::write(dir.join("program.s"), assembly)?;
    std::fs::write(dir.join("runtime.c"), RUNTIME_C)?;
    let mut log = String::new();
    run_tool(
        Command::new("xcrun").args(["--find", "clang"]),
        cancellation,
        &mut log,
    )
    .context("Apple toolchain unavailable; select Xcode with xcode-select")?;
    run_tool(
        Command::new("xcrun").current_dir(dir).args([
            "clang",
            "-arch",
            "arm64",
            "-mmacosx-version-min=15.0",
            "-g",
            "-c",
            "program.s",
            "-o",
            "program.o",
        ]),
        cancellation,
        &mut log,
    )?;
    run_tool(
        Command::new("xcrun").current_dir(dir).args([
            "clang",
            "-arch",
            "arm64",
            "-mmacosx-version-min=15.0",
            "-g",
            "-O0",
            "program.o",
            "runtime.c",
            "-o",
            "program",
        ]),
        cancellation,
        &mut log,
    )?;
    let disassembly = run_tool(
        Command::new("xcrun").current_dir(dir).args([
            "llvm-objdump",
            "--disassemble",
            "--line-numbers",
            "program",
        ]),
        cancellation,
        &mut String::new(),
    )?;
    log.push_str("\nBuild complete · ARM64 Mach-O executable\n");
    Ok(NativeArtifact {
        executable: dir.join("program"),
        directory,
        disassembly,
        log,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use compiler_core::{CompileOptions, FACTORIAL, Optimization, compile};
    #[test]
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn cancellation_stops_descendants_holding_output_pipes() {
        let cancel = Cancellation::default();
        let start = Instant::now();
        let result = execute(
            Command::new("/bin/sh").args(["-c", "sleep 8 & echo ready; wait"]),
            &cancel,
            Duration::from_secs(5),
            |_, _| cancel.cancel(),
        )
        .unwrap();
        assert_eq!(result.stopped, Some(StopReason::Cancelled));
        assert!(start.elapsed() < Duration::from_secs(4));
    }

    #[test]
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn native_programs_match_expected_outputs() {
        let cases = [
            (FACTORIAL, "120\n"),
            (
                "print(2 + 3 * 4); print(-7 / 3); print(-7 % 3);",
                "14\n-2\n-1\n",
            ),
            (
                "print(9223372036854775807 + 1); print(-9223372036854775808 / -1); print(-9223372036854775808 % -1);",
                "-9223372036854775808\n-9223372036854775808\n0\n",
            ),
            (
                "print(false && (1 / 0 > 0)); print(true || (1 / 0 > 0)); if (false) { print(9 / 0); }",
                "false\ntrue\n",
            ),
            (
                "let a = 7; { let a = a + 1; print(a); } print(a);",
                "8\n7\n",
            ),
        ];
        for optimization in [Optimization::None, Optimization::Basic] {
            for (source, expected) in cases {
                let report = compile(
                    source,
                    &CompileOptions {
                        optimization,
                        ..CompileOptions::default()
                    },
                );
                assert!(report.succeeded(), "{:?}", report.diagnostics);
                let artifact = build(
                    source,
                    &report.assembly.expect("assembly").text,
                    &Cancellation::default(),
                )
                .expect("native build");
                let result = execute(
                    &mut Command::new(&artifact.executable),
                    &Cancellation::default(),
                    Duration::from_secs(10),
                    |_, _| {},
                )
                .expect("run");
                assert!(result.success(), "{result:?}");
                assert_eq!(result.stdout, expected);
                assert!(artifact.disassembly.contains("_main"));
            }
        }
    }

    #[test]
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn wide_frames_and_native_arithmetic_match_rust_wrapping_semantics() {
        let mut source = String::new();
        let mut expected = String::new();
        let mut seed = 0x57e4_1c29_88ab_f013u64;
        for _ in 0..32 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let a = i64::from_ne_bytes(seed.to_ne_bytes());
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let b = i64::from_ne_bytes((seed | 1).to_ne_bytes());
            for (operator, value) in [
                ("+", a.wrapping_add(b)),
                ("-", a.wrapping_sub(b)),
                ("*", a.wrapping_mul(b)),
                ("/", a.wrapping_div(b)),
                ("%", a.wrapping_rem(b)),
            ] {
                source.push_str(&format!("print(({a}) {operator} ({b}));\n"));
                expected.push_str(&format!("{value}\n"));
            }
        }
        for i in 0..2200 {
            source.push_str(&format!("let v{i}=1;"));
        }
        source.push_str("print(v2199);");
        expected.push_str("1\n");
        let report = compile(
            &source,
            &CompileOptions {
                trace_limit: 250_000,
                ..Default::default()
            },
        );
        assert!(report.succeeded(), "{:?}", report.diagnostics);
        let assembly = report.assembly.expect("assembly");
        assert!(assembly.frame_size > 32768);
        assert!(assembly.text.contains("add x14, sp, x14"));
        let artifact =
            build(&source, &assembly.text, &Cancellation::default()).expect("native build");
        let result = execute(
            &mut Command::new(&artifact.executable),
            &Cancellation::default(),
            Duration::from_secs(10),
            |_, _| {},
        )
        .expect("run");
        assert!(result.success(), "{result:?}");
        assert_eq!(result.stdout, expected);
    }
    #[test]
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn runtime_error_timeout_cancel_and_output_limit() {
        for (source, expected) in [
            ("print(1 / 0);", None),
            ("while (true) {}", Some(StopReason::Timeout)),
            ("while (true) { print(1); }", Some(StopReason::OutputLimit)),
        ] {
            let r = compile(source, &CompileOptions::default());
            let artifact = build(
                source,
                &r.assembly.expect("assembly").text,
                &Cancellation::default(),
            )
            .expect("build");
            let timeout = if expected == Some(StopReason::Timeout) {
                Duration::from_millis(500)
            } else {
                Duration::from_secs(5)
            };
            let result = execute(
                &mut Command::new(&artifact.executable),
                &Cancellation::default(),
                timeout,
                |_, _| {},
            )
            .expect("run");
            assert_eq!(result.stopped, expected, "{result:?}");
            if expected.is_none() {
                assert_eq!(result.code, Some(1));
                assert!(result.stderr.contains("division by zero"));
            }
        }
        let cancel = Cancellation::default();
        cancel.cancel();
        let result = execute(
            Command::new("/bin/sleep").arg("5"),
            &cancel,
            Duration::from_secs(2),
            |_, _| {},
        )
        .expect("spawn");
        assert_eq!(result.stopped, Some(StopReason::Cancelled));
    }
}
