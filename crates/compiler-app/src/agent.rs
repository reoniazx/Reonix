//! Headless access to the workbench's analysis and performance engines.
mod advanced;
mod cli;
pub(crate) use cli::dispatch;
mod mcp;
mod performance;
mod static_analysis;

use anyhow::{Context, Result, ensure};
use compiler_core::trace::Cancellation;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::io::Read;

pub(crate) use mcp::serve as serve_mcp;

const DEFAULT_LIMIT: usize = 8;
const MAX_LIMIT: usize = 50;
const STACK_SIZE: usize = 32 * 1024 * 1024;

pub(crate) const INSTRUCTIONS: &str = "Analyze saved code locally; use static findings as review candidates. For optimization, capture a benchmark or profile, inspect the relevant source, edit it in your workspace, then repeat the same workload and compare run IDs. Results are paginated and raw experiments are shared with Performance Lab. Use optimization_opportunities to rank project functions by measured weight, and benchmark_history for revision comparisons. Use heap_sites after run_lab with action heap for allocation paths. Use system_capabilities first. Lab workflows, hardware counters and bisect can execute commands. Use trusted recipes and revisions only. Stop continuous profiling by session_id.";

/// Configuration can be pasted into clients that accept mcpServers JSON.
pub(crate) fn mcp_config() -> Result<String> {
    Ok(serde_json::to_string_pretty(&json!({
        "mcpServers": {
            "reonix": {"command": std::env::current_exe()?, "args": ["--mcp"]}
        }
    }))?)
}

fn tool(
    name: &str,
    description: &str,
    properties: Value,
    required: &[&str],
    read_only: bool,
) -> Value {
    let mut properties = properties;
    properties["limit"] = json!({"type":"integer", "minimum":1, "maximum":MAX_LIMIT, "default":DEFAULT_LIMIT, "description":"Maximum rows in this result."});
    properties["offset"] = json!({"type":"integer", "minimum":0, "default":0, "description":"Start at this row; use next_offset to continue."});
    json!({
        "name": name,
        "description": description,
        "inputSchema": {"type":"object", "properties": properties, "required":required, "additionalProperties":false},
        "annotations": {"readOnlyHint": read_only, "openWorldHint": !read_only}
    })
}

fn tools() -> Vec<Value> {
    let mut list = vec![
        tool(
            "analyze_project",
            "Scan a saved mixed-language project and rank static optimization review candidates with locations, loop estimates and findings.",
            json!({
                "sort":{"type":"string","enum":["review","time","space"],"default":"review","description":"Rank by review priority, estimated time O or retained collection growth S."},
                "root":{"type":"string", "description":"Project directory (absolute or relative to the server working directory)."},
                "query":{"type":"string", "description":"Optional file, function, or finding substring."}
            }),
            &["root"],
            true,
        ),
        tool(
            "inspect_code",
            "Inspect a saved source file or inclusive line range. Returns syntax metrics, containing function, calls, review findings and optional mapped ARM64 cost estimates.",
            json!({
                "file":{"type":"string"},
                "start_line":{"type":"integer", "minimum":1, "description":"First line, defaults to 1."},
                "end_line":{"type":"integer", "minimum":1, "description":"Last line, defaults to start_line or entire file."},
                "machine_code":{"type":"boolean", "default":false, "description":"Compile a supported standalone file to mapped assembly."},
                "optimized":{"type":"boolean", "default":true, "description":"Use optimized assembly when generating machine code."}
            }),
            &["file"],
            false,
        ),
        tool(
            "run_lab",
            "Run an existing Performance Lab workload and save the complete experiment in Lab history. Can execute local build, test and program commands. Supply a trusted recipe object or path to a recipe.json.",
            json!({
                "action":{"type":"string", "enum":["test","benchmark","cpu","heap","binary","compiler"]},
                "recipe":{"oneOf":[{"type":"string", "description":"Path to a saved Lab recipe JSON file."},{"type":"object", "description":"Lab workload: directory, command argument array or cargo target (clear command/build for Cargo), optional args, warmups, runs, timeout_seconds, sizes, expected_stdout and other Lab recipe fields."}]}
            }),
            &["action", "recipe"],
            false,
        ),
        tool(
            "benchmark_history",
            "Show compatible benchmark results by Git revision, newest first, with changes relative to a saved reference run.",
            json!({"run_id":{"type":"string"}}),
            &["run_id"],
            true,
        ),
        tool(
            "list_lab_runs",
            "Find saved GUI and agent Performance Lab results newest first. Optionally filter by exact workload directory.",
            json!({
                "project":{"type":"string", "description":"Optional workload directory."}
            }),
            &[],
            true,
        ),
        tool(
            "read_lab_run",
            "Read a compact saved experiment summary: timing/counters, test status, ranked profile hotspots or artifact paths.",
            json!({"run_id":{"type":"string"}}),
            &["run_id"],
            true,
        ),
        tool(
            "optimization_opportunities",
            "Rank captured project functions by attributed profile weight with source lines and static complexity. Optionally join a compatible opposite CPU/heap capture.",
            json!({"run_id":{"type":"string"},"related":{"type":"string","description":"Optional opposite-mode run ID for the same workload."}}),
            &["run_id"],
            true,
        ),
        tool(
            "heap_sites",
            "Rank exclusive allocation paths in a saved heap run. Inspect basis and available_sorts first. Native live is at exit, peak is per path, largest is one block. Python shows live blocks and V8 shows sampled bytes.",
            json!({
                "run_id":{"type":"string"},
                "target_only":{"type":"boolean","default":false,"description":"Native captures only. Require a frame from the launched executable."},
                "sort":{"type":"string","enum":["bytes","live","peak","largest","blocks","freed"],"default":"bytes"},
                "query":{"type":"string","description":"Case-insensitive substring in any frame of the allocation path."}
            }),
            &["run_id"],
            true,
        ),
        tool(
            "read_lab_artifact",
            "Search a text artifact saved inside a Lab run, such as compiler remarks, MIR, LLVM IR, assembly or logs. Returns a page of matching lines with their line numbers.",
            json!({
                "run_id":{"type":"string"},
                "file":{"type":"string", "description":"File name relative to the run directory, or absolute artifact path returned by a Lab tool."},
                "query":{"type":"string", "description":"Optional case-insensitive substring to find."},
                "start_line":{"type":"integer", "minimum":1, "default":1}
            }),
            &["run_id", "file"],
            true,
        ),
        tool(
            "compare_lab_runs",
            "Compare two compatible saved benchmarks or CPU/heap profiles. Returns median changes and regressions, or ranked changes in normalized stack share.",
            json!({
                "baseline":{"type":"string", "description":"Baseline run ID."},
                "current":{"type":"string", "description":"Candidate run ID."}
            }),
            &["baseline", "current"],
            true,
        ),
    ];
    list.extend(advanced::tools());
    list
}

fn arguments<T: DeserializeOwned>(value: Value) -> Result<T> {
    serde_json::from_value(value).context("Invalid tool arguments")
}

fn call(
    name: &str,
    args: Value,
    cancel: &Cancellation,
    cache: Option<&mut crate::analysis::ScanCache>,
) -> Result<Value> {
    ensure!(!cancel.is_cancelled(), "Cancelled");
    let result = match name {
        "analyze_project" => static_analysis::analyze(arguments(args)?, cancel, cache),
        "inspect_code" => static_analysis::inspect(arguments(args)?, cancel),
        "run_lab" => performance::run(arguments(args)?, cancel),
        "benchmark_history" => performance::history(arguments(args)?, cancel),
        "list_lab_runs" => performance::list(arguments(args)?),
        "read_lab_run" => performance::read(arguments(args)?),
        "optimization_opportunities" => performance::opportunities(arguments(args)?),
        "heap_sites" => performance::heap_sites(arguments(args)?),
        "read_lab_artifact" => performance::artifact(arguments(args)?, cancel),
        "compare_lab_runs" => performance::compare(arguments(args)?),
        _ => advanced::call(name, args, cancel),
    };
    ensure!(!cancel.is_cancelled(), "Cancelled");
    result
}

fn page(limit: Option<usize>, offset: usize, total: usize) -> Result<(usize, Option<usize>)> {
    let limit = limit.unwrap_or(DEFAULT_LIMIT);
    ensure!(
        (1..=MAX_LIMIT).contains(&limit),
        "limit must be 1–{MAX_LIMIT}"
    );
    let end = offset.saturating_add(limit).min(total);
    Ok((limit, (end < total).then_some(end)))
}

// Output stays small even for generated source, long symbols and failed builds.
fn clip(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

fn tail(text: &str, max_chars: usize) -> String {
    match text.char_indices().rev().nth(max_chars) {
        Some((start, ch)) => format!("…{}", &text[start + ch.len_utf8()..]),
        None => text.to_owned(),
    }
}

/// Run the same agent tools from a shell without opening the native window.
pub(crate) fn run_cli(args: Vec<String>) -> Result<()> {
    let name = &args[0];
    if name == "tools" {
        ensure!(args.len() == 1, "agent tools takes no arguments");
        println!("{}", serde_json::to_string(&tools())?);
        return Ok(());
    }
    ensure!(
        args.len() <= 2,
        "Pass arguments as a single JSON object or use - for stdin"
    );
    let text = match args.get(1).map(String::as_str) {
        Some("-") => {
            let mut text = String::new();
            std::io::stdin().read_to_string(&mut text)?;
            text
        }
        Some(text) => text.to_owned(),
        None => "{}".into(),
    };
    let args = serde_json::from_str(&text).context("Invalid JSON arguments")?;
    println!("{}", execute(name.clone(), args)?);
    Ok(())
}

fn execute(name: String, args: Value) -> Result<Value> {
    let result = std::thread::Builder::new()
        .name("agent-tool".into())
        .stack_size(STACK_SIZE)
        .spawn(move || call(&name, args, &Cancellation::default(), None))?
        .join()
        .map_err(|_| anyhow::anyhow!("Agent tool panicked"))??;
    Ok(result)
}
