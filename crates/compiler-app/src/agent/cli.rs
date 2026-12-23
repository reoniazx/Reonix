use anyhow::{Context, Result, bail, ensure};
use serde_json::json;

const HELP: &str = "Reonix — local code analysis
  reonix                          Open the workbench
  reonix analyze [PATH] [OPTIONS] Rank saved source files by function
  reonix agent analyze [PATH]     Same options, JSON output
  reonix agent tools              Print all tool schemas as JSON
  reonix agent <tool> [JSON|-]    Pass a JSON object or read it from stdin (-)
  reonix agent help <tool>        Show a tool's arguments
  reonix check CURRENT [BASELINE]  Check saved benchmark IDs or JSON paths
  reonix advanced --help          Counters, sampled waits, probes and Git bisect
  reonix --mcp                    Serve tools over stdio

Tools (Lab, workflow, counters and bisect can execute local commands):";

const ANALYZE: &str = "Usage: reonix [agent] analyze [PATH] [OPTIONS]
  PATH                 Project directory (default .)
  --sort time|space|review   Rank by O, S or review priority (default time)
  --query TEXT         Match file, function or finding
  --limit N            Rows per page (1–50, default 8)
  --offset N           Skip rows (default 0)
  --json               Emit one JSON object (automatic under agent)

Examples:
  reonix analyze . --sort space --limit 10
  reonix agent analyze src --sort time --query parse

O estimates loops and selected calls. S estimates stored items at one site.
Rust estimates flag likely temporary collections and possible buffer reuse. Neither measures runtime or peak memory.";

fn help(topic: Option<&str>) -> Result<()> {
    match topic {
        None | Some("agent") => {
            println!("{HELP}");
            for tool in super::tools() {
                println!(
                    "  {:20} {}",
                    tool["name"].as_str().unwrap(),
                    tool["description"].as_str().unwrap()
                );
            }
            println!("\n{ANALYZE}");
        }
        Some("check") => println!(
            "reonix check CURRENT [BASELINE] · JSON output · exit 0 pass, 1 error, 2 failed, 3 inconclusive"
        ),
        Some("analyze") => println!("{ANALYZE}"),
        Some("tools") => println!("reonix agent tools   Print tool schemas as JSON"),
        Some(name) => {
            let tool = super::tools()
                .into_iter()
                .find(|t| t["name"] == name)
                .with_context(|| format!("Unknown command '{name}'. Try reonix help"))?;
            println!("{}", serde_json::to_string_pretty(&tool)?);
        }
    }
    Ok(())
}

pub(crate) fn dispatch(mut args: Vec<String>) -> Result<()> {
    let agent = args.first().is_some_and(|s| s == "agent");
    if agent {
        args.remove(0);
    }
    match args.first().map(String::as_str) {
        None => help(None),
        Some("help" | "--help" | "-h") => help(args.get(1).map(String::as_str)),
        Some(name) if matches!(args.get(1).map(String::as_str), Some("-h" | "--help")) => {
            help(Some(name))
        }
        Some("analyze") => analyze(args.into_iter().skip(1), agent),
        Some("check") if !agent => {
            ensure!(
                (2..=3).contains(&args.len()),
                "Usage: reonix check CURRENT [BASELINE]"
            );
            let (result, code) =
                super::performance::check(&args[1], args.get(2).map(String::as_str))?;
            println!("{}", serde_json::to_string_pretty(&result)?);
            if code != 0 {
                std::process::exit(code);
            }
            Ok(())
        }
        _ if agent => super::run_cli(args),
        Some(name) => bail!("Unknown command '{name}'. Try reonix help"),
    }
}

fn analyze(mut args: impl Iterator<Item = String>, mut json_output: bool) -> Result<()> {
    let mut input = json!({"sort":"time"});
    let mut root = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return help(Some("analyze")),
            "--json" => json_output = true,
            "--sort" | "--query" | "--limit" | "--offset" => {
                let value = args
                    .next()
                    .with_context(|| format!("Missing value for {arg}"))?;
                input[&arg[2..]] = match arg.as_str() {
                    "--limit" | "--offset" => json!(
                        value
                            .parse::<usize>()
                            .with_context(|| format!("Invalid {arg}"))?
                    ),
                    _ => json!(value),
                };
            }
            _ if arg.starts_with('-') => bail!("Unknown option {arg}. Try reonix analyze --help"),
            _ => {
                ensure!(root.is_none(), "Expected one project directory");
                root = Some(arg);
            }
        }
    }
    input["root"] = json!(root.as_deref().unwrap_or("."));
    let result = super::execute("analyze_project".into(), input)?;
    if json_output {
        println!("{result}");
        return Ok(());
    }
    println!(
        "{} files · {} candidates · sorted by {}",
        result["files"],
        result["candidate_count"],
        result["sort"].as_str().unwrap()
    );
    println!("{:<16} {:<16} LOCATION  FUNCTION", "TIME", "SPACE");
    for row in result["candidates"].as_array().unwrap() {
        let site = &row["space"];
        let space = site["order"].as_str().unwrap_or("—");
        let line = if result["sort"] == "space" {
            &site["line"]
        } else if result["sort"] == "time" && !row["time_line"].is_null() {
            &row["time_line"]
        } else {
            &row["lines"][0]
        };
        println!(
            "{:<16} {:<16} {}:{}  {}",
            row["loop_o"].as_str().unwrap(),
            space,
            row["file"].as_str().unwrap(),
            line,
            row["name"].as_str().unwrap()
        );
        if let Some(findings) = row["findings"].as_array() {
            for f in findings {
                println!(
                    "  L{}  {}",
                    f["line"],
                    f["reason"].as_str().unwrap_or_default()
                );
            }
        }
        if let Some(op) = site["operation"].as_str() {
            println!(
                "  L{}  {op} · {} · cumulative items {}",
                site["line"],
                site["basis"].as_str().unwrap_or("unknown"),
                site["cumulative_items"].as_str().unwrap_or("Unknown")
            );
        }
    }
    if let Some(next) = result["next_offset"].as_u64() {
        println!("More results available with --offset {next}");
    }
    if result["issue_count"] != 0 {
        eprintln!(
            "Scan issues ({}): {}",
            result["issue_count"], result["issues"]
        );
    }
    println!("{}", result["note"].as_str().unwrap());
    Ok(())
}
