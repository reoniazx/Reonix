//! Agent and MCP share discovery, validation and dispatch.
use super::{arguments, page, performance, tail};
use anyhow::{Context, Result, bail, ensure};
use compiler_core::trace::Cancellation;
use serde_json::{Value, json};
use std::{
    env, fs,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    process::{Command, Stdio},
    time::Duration,
};

pub(super) fn tools() -> Vec<Value> {
    let string = json!({"type":"string","minLength":1});
    let argv = json!({"type":"array","minItems":1,"items":{"type":"string"}});
    let recipe = json!({"oneOf":[string,{"type":"object"}],"description":"Trusted Lab recipe path or object. Relative paths use the server working directory."});
    let session = json!({"session_id":string});
    let mut list = Vec::new();
    let mut add = |name: &str,
                   description: &str,
                   properties: Value,
                   required: &[&str],
                   read: bool| {
        list.push(json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false},"annotations":{"readOnlyHint":read,"openWorldHint":!read}}));
    };
    add(
        "system_capabilities",
        "Detect host, PATH dependencies and platform prerequisites. Permissions are not tested.",
        json!({}),
        &[],
        true,
    );
    add(
        "ownership_analysis",
        "Inspect Rust parameter escape heuristics across direct same-file calls. Not a borrow checker.",
        json!({"file":string,"limit":{"type":"integer","minimum":1,"maximum":50},"offset":{"type":"integer","minimum":0}}),
        &["file"],
        true,
    );
    add(
        "check_performance_budget",
        "Check saved benchmark IDs or benchmark.json paths. Inspect status for failed or inconclusive checks.",
        json!({"current":string,"baseline":string}),
        &["current"],
        true,
    );
    add(
        "microbenchmark",
        "Execute a trusted paired Lab recipe with performance.microbenchmark enabled.",
        json!({"recipe":recipe}),
        &["recipe"],
        false,
    );
    add(
        "run_optimization_workflow",
        "Run trusted Lab tests (optional), benchmark, budget or baseline checks and optional paired CPU/heap rankings. Inspect status.",
        json!({"recipe":recipe,"baseline":string,"scan":{"type":"boolean","default":false,"description":"Include static time and space rankings of the recipe directory."},"tests":{"type":"boolean","default":false},"profiles":{"type":"boolean","default":false}}),
        &["recipe"],
        false,
    );
    for (name, description) in [
        (
            "offcpu_analysis",
            "Read an Xcode context-switch .trace or XML and report thread waits.",
        ),
        (
            "tokio_profile",
            "Summarize task polls from reonix-probe JSONL.",
        ),
        (
            "struct_layout",
            "Inspect field offsets and padding from reonix-probe JSONL.",
        ),
        (
            "lock_contention",
            "Rank mutex wait and hold times from reonix-probe JSONL.",
        ),
    ] {
        add(
            name,
            description,
            json!({"input":string}),
            &["input"],
            false,
        );
    }
    add(
        "hardware_counters",
        "Supply either input (perf stat semicolon file) or command (trusted argv for Linux perf).",
        json!({"input":string,"command":argv}),
        &[],
        false,
    );
    add(
        "performance_bisect",
        "Execute trusted argv in temporary first-parent checkouts. Threshold is median process time in ms.",
        json!({"directory":string,"good":string,"bad":string,"limit_ms":{"type":"number","exclusiveMinimum":0},"runs":{"type":"integer","minimum":1,"default":7},"command":argv,"build":argv}),
        &["good", "bad", "limit_ms", "command"],
        false,
    );
    add(
        "start_profiling",
        "Sample a process you own. Default one window, windows=0 until stopped. Save session_id.",
        json!({"pid":{"type":"integer","minimum":1},"seconds":{"type":"integer","minimum":1,"maximum":3600,"default":1},"interval":{"type":"integer","minimum":0,"default":59},"windows":{"type":"integer","minimum":0,"default":1},"keep":{"type":"integer","minimum":1,"maximum":1000,"default":60}}),
        &["pid"],
        false,
    );
    add(
        "profiling_status",
        "Get collector state and retained window timestamps.",
        session.clone(),
        &["session_id"],
        true,
    );
    add(
        "stop_profiling",
        "Request collector stop after the active sample. Does not signal the target.",
        session,
        &["session_id"],
        false,
    );
    add(
        "read_profiling_window",
        "Read one retained window by start_ns string, default latest.",
        json!({"session_id":string,"start_ns":string}),
        &["session_id"],
        true,
    );
    list
}

fn validate(name: &str, args: &Value) -> Result<()> {
    let entry = tools()
        .into_iter()
        .find(|t| t["name"] == name)
        .with_context(|| format!("Unknown tool '{name}'"))?;
    let schema = &entry["inputSchema"];
    for key in schema["required"].as_array().unwrap() {
        ensure!(args.get(key.as_str().unwrap()).is_some(), "Missing {key}");
    }
    for (key, v) in args.as_object().context("Expected an object")? {
        let rule = &schema["properties"][key];
        let valid = match rule["type"].as_str() {
            Some("integer") => v.as_u64().is_some_and(|n| {
                n >= rule["minimum"].as_u64().unwrap_or(0)
                    && n <= rule["maximum"].as_u64().unwrap_or(i64::MAX as u64)
            }),
            Some("number") => v.as_f64().is_some_and(|n| n > 0.),
            Some("boolean") => v.is_boolean(),
            Some("array") => v
                .as_array()
                .is_some_and(|a| !a.is_empty() && a.iter().all(Value::is_string)),
            Some("string") => v.as_str().is_some_and(|s| !s.is_empty()),
            _ => key == "recipe" && !rule.is_null() && (v.is_object() || v.is_string()),
        };
        ensure!(valid, "Invalid or unsupported argument {key}");
    }
    if name == "hardware_counters" {
        ensure!(
            args.get("input").is_some() ^ args.get("command").is_some(),
            "Supply exactly one of input or command"
        );
    }
    Ok(())
}

fn ownership(args: Value) -> Result<Value> {
    let path = args["file"].as_str().unwrap();
    let source = crate::project::read_file(path.as_ref())?;
    let file = syn::parse_file(&source)?;
    let safe = crate::analysis::ownership_summaries(&file);
    let mut rows = vec![];
    for item in file.items {
        let syn::Item::Fn(f) = item else { continue };
        let name = f.sig.ident.to_string();
        for (index, arg) in f.sig.inputs.iter().enumerate() {
            let syn::FnArg::Typed(arg) = arg else {
                continue;
            };
            let syn::Pat::Ident(p) = &*arg.pat else {
                continue;
            };
            rows.push(json!({"function":name,"index":index,"parameter":p.ident.to_string(),"line":p.ident.span().start().line,"classification":if safe.contains(&(name.clone(),index)){"likely_non_escaping"}else{"unknown"}}));
        }
    }
    let offset = arguments::<Option<usize>>(args["offset"].clone())?.unwrap_or(0);
    let (limit, next) = page(arguments(args["limit"].clone())?, offset, rows.len())?;
    Ok(
        json!({"file":path,"total":rows.len(),"parameters":rows.into_iter().skip(offset).take(limit).collect::<Vec<_>>(),"next_offset":next,"note":"Syntax only, top-level identifier parameters and direct same-file calls. Unknown does not imply escape."}),
    )
}

fn capabilities() -> Value {
    let mut deps = json!({});
    let path = env::var_os("PATH").unwrap_or_default();
    for name in [
        "python3",
        "git",
        "cargo",
        "rustc",
        "node",
        "clang",
        "clang++",
        "xctrace",
        "sample",
        "perf",
        "ps",
        "xcrun",
        "vmmap",
        "leaks",
        "malloc_history",
        "nm",
        "otool",
    ] {
        deps[name] = json!(env::split_paths(&path).map(|p| p.join(name)).find(|p| {
            p.is_file()
                && p.metadata()
                    .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
        }));
    }
    let python = Command::new("python3")
        .args([
            "-I",
            "-c",
            "import sys; print(sys.version.split()[0]); sys.exit(sys.version_info < (3,9))",
        ])
        .output()
        .ok();
    let py = python.as_ref().is_some_and(|p| p.status.success());
    let has = |name: &str| !deps[name].is_null();
    let linux = cfg!(target_os = "linux") && has("perf");
    json!({"platform":env::consts::OS,"architecture":env::consts::ARCH,"executable":env::current_exe().ok(),"dependencies":deps,
        "python_version":python.map(|p|String::from_utf8_lossy(&p.stdout).trim().to_owned()),
        "capabilities":{
            "cpu_profiling":cfg!(target_os="macos")&&has("sample"),
            "heap_profiling":cfg!(target_os="macos")&&has("leaks")&&has("malloc_history"),
            "tokio_profile":py,"struct_layout":py,"lock_contention":py,
            "hardware_counters_live":py&&linux,"hardware_counters_import":py,"offcpu_xml":py,"offcpu_trace":py&&has("xctrace"),"probe_reports":py,"continuous_profiling":py&&has("ps")&&(linux||cfg!(target_os="macos")&&has("sample")),"performance_bisect":py&&has("git"),"ownership_analysis":true,"microbenchmark_drivers":{"rust":has("rustc"),"python":py,"cpp":has("clang++"),"node":has("node")}},
        "note":"Prerequisites on PATH only. Verify permissions, events, target instrumentation and recipe dependencies separately."})
}

pub(super) fn call(name: &str, args: Value, cancel: &Cancellation) -> Result<Value> {
    validate(name, &args)?;
    match name {
        "system_capabilities" => Ok(capabilities()),
        "ownership_analysis" => ownership(args),
        "check_performance_budget" => {
            performance::check(args["current"].as_str().unwrap(), args["baseline"].as_str())
                .map(|v| v.0)
        }
        "run_optimization_workflow" | "microbenchmark" => {
            performance::workflow(args, name == "microbenchmark", cancel)
        }
        _ => bridge(name, args, cancel),
    }
}

fn bridge(name: &str, args: Value, cancel: &Cancellation) -> Result<Value> {
    use rustix::process::{Pid, Signal, kill_process_group};
    let root = crate::lab::storage()?.join("advanced");
    let tmp = tempfile::tempdir()?;
    let result = tmp.path().join("result");
    let input = tmp.path().join("args");
    fs::write(&input, serde_json::to_vec(&args)?)?;
    let mut child = Command::new("python3")
        .args([
            "-I",
            "-c",
            "import sys; exec(sys.argv[1])",
            include_str!("../../../../scripts/agent_bridge.py"),
            include_str!("../../../../scripts/advanced.py"),
            name,
        ])
        .arg(&root)
        .arg(input)
        .arg(&result)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("Advanced tools require Python 3.9+")?;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if cancel.is_cancelled() {
            if let Some(pid) = Pid::from_raw(child.id() as i32) {
                let _ = kill_process_group(pid, Signal::KILL);
            }
            let _ = child.wait();
            bail!("Cancelled");
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    let text = fs::read_to_string(result)
        .with_context(|| format!("Advanced worker exited {status} without a result"))?;
    ensure!(status.success(), "{}", tail(&text, 2000));
    let value: Value = serde_json::from_str(&text)?;
    if name == "start_profiling" && value["status"] == "running" {
        ensure!(!cancel.is_cancelled(), "Cancelled");
        let id = value["session_id"].as_str().context("Missing session ID")?;
        ensure!(
            id.starts_with("session-") && !id.contains('/'),
            "Invalid collector ID"
        );
        fs::write(root.join(id).join("accepted"), b"")?;
    }
    Ok(value)
}
