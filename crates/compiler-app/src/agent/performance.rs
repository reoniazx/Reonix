//! Compact views of the same persisted experiments used by Performance Lab.
use super::{clip, page, tail};
use crate::{
    lab::{self, LabResult, Recipe},
    profile::Mode,
    project,
};
use anyhow::{Context, Result, bail, ensure};
use compiler_core::trace::Cancellation;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read},
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Test,
    Benchmark,
    Cpu,
    Heap,
    Binary,
    Compiler,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RecipeInput {
    Path(PathBuf),
    Object(serde_json::Map<String, Value>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RunArgs {
    action: Action,
    recipe: RecipeInput,
    limit: Option<usize>,
    #[serde(default)]
    offset: usize,
}

fn run_id(directory: &Path) -> &str {
    directory
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
}

fn run_path(id: &str) -> Result<PathBuf> {
    let root = lab::storage()?;
    let mut components = Path::new(id).components();
    ensure!(
        matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none(),
        "Invalid Lab run ID"
    );
    let path = root
        .join(id)
        .canonicalize()
        .context("Lab run unavailable")?;
    ensure!(
        path.parent() == Some(root.as_path()) && path.is_dir(),
        "Invalid Lab run directory"
    );
    Ok(path)
}

impl RecipeInput {
    fn load(self) -> Result<Recipe> {
        let text = match self {
            RecipeInput::Path(path) => project::read_file(&path).context("Lab recipe file")?,
            RecipeInput::Object(value) => serde_json::to_string(&value)?,
        };
        Recipe::parse(&text)
    }
}

pub(super) fn run(args: RunArgs, cancel: &Cancellation) -> Result<Value> {
    page(args.limit, args.offset, 0)?;
    execute(
        args.recipe.load()?,
        args.action,
        args.limit,
        args.offset,
        cancel,
    )
}

fn execute(
    recipe: Recipe,
    action: Action,
    limit: Option<usize>,
    offset: usize,
    cancel: &Cancellation,
) -> Result<Value> {
    ensure!(!cancel.is_cancelled(), "Cancelled");
    let directory = lab::run_directory(&lab::storage()?)?;
    lab::write_json(&directory.join("recipe.json"), &recipe)?;
    let mut log = String::new();
    let progress = |message: String| {
        // Save bounded diagnostic context locally; keep command output off MCP stdout.
        if log.len() < 256 * 1024 {
            log.push_str(&clip(&message, 16_384));
            log.push('\n');
        }
    };
    let result = match action {
        Action::Test => lab::run_tests(recipe, &directory, cancel, progress).map(LabResult::Tests),
        Action::Benchmark => {
            lab::benchmark(recipe, &directory, cancel, progress).map(LabResult::Benchmark)
        }
        Action::Cpu | Action::Heap => lab::capture(
            recipe,
            if matches!(action, Action::Cpu) {
                Mode::Cpu
            } else {
                Mode::Heap
            },
            &directory,
            cancel,
            progress,
        )
        .map(LabResult::Profile),
        Action::Binary | Action::Compiler => lab::collect_artifacts(
            &recipe,
            &directory,
            matches!(action, Action::Compiler),
            cancel,
            progress,
        )
        .map(LabResult::Artifacts),
    };
    if !log.is_empty() {
        project::write_file(&directory.join("lab-log.txt"), &log)?;
    }
    let result = match result {
        Ok(result) => result,
        Err(error) => {
            let full_error = format!("{error:#}");
            let error_path = directory.join("error.txt");
            project::write_file(&error_path, &full_error)?;
            bail!(
                "Lab run {} failed: {}. Full error: {}",
                run_id(&directory),
                tail(&full_error, 1000),
                error_path.display()
            );
        }
    };
    summarize(&directory, result, limit, offset)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ListArgs {
    project: Option<PathBuf>,
    limit: Option<usize>,
    #[serde(default)]
    offset: usize,
}

pub(super) fn list(args: ListArgs) -> Result<Value> {
    page(args.limit, args.offset, 0)?;
    let project = args.project.map(|path| path.canonicalize()).transpose()?;
    let root = lab::storage()?;
    let entries: Vec<_> = lab::history(&root)?
        .into_iter()
        .filter(|entry| project.as_ref().is_none_or(|path| &entry.project == path))
        .collect();
    let (limit, next) = page(args.limit, args.offset, entries.len())?;
    let rows = entries.iter().skip(args.offset).take(limit).map(|entry| json!({
        "run_id":run_id(&entry.directory), "name":clip(&entry.name, 180), "kind":entry.kind,"project":entry.project,
        "recipe":entry.directory.join("recipe.json")
    })).collect::<Vec<_>>();
    Ok(json!({"run_count":entries.len(),"runs":rows,"next_offset":next,"lab_directory":root}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReadArgs {
    run_id: String,
    limit: Option<usize>,
    #[serde(default)]
    offset: usize,
}

pub(super) fn read(args: ReadArgs) -> Result<Value> {
    page(args.limit, args.offset, 0)?;
    let directory = run_path(&args.run_id)?;
    summarize(
        &directory,
        lab::read_result(&directory)?,
        args.limit,
        args.offset,
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ArtifactArgs {
    run_id: String,
    file: PathBuf,
    query: Option<String>,
    start_line: Option<usize>,
    limit: Option<usize>,
    #[serde(default)]
    offset: usize,
}

pub(super) fn artifact(args: ArtifactArgs, cancel: &Cancellation) -> Result<Value> {
    let (limit, _) = page(args.limit, args.offset, 0)?;
    let start = args.start_line.unwrap_or(1);
    ensure!(start > 0, "start_line must be at least 1");
    let directory = run_path(&args.run_id)?;
    let file = directory
        .join(args.file)
        .canonicalize()
        .context("Lab artifact")?;
    ensure!(
        file.starts_with(&directory) && file.is_file(),
        "Select a file inside the Lab run"
    );
    let query = args.query.unwrap_or_default().to_lowercase();
    let reader = BufReader::new(fs::File::open(&file)?);
    let mut rows = Vec::new();
    let mut count = 0;
    for (index, line) in reader.lines().enumerate() {
        ensure!(!cancel.is_cancelled(), "Artifact search cancelled");
        let line = line.context("Artifact must contain UTF-8 text")?;
        ensure!(!line.contains('\0'), "Artifact must be text");
        if index + 1 < start || (!query.is_empty() && !line.to_lowercase().contains(&query)) {
            continue;
        }
        if count >= args.offset && rows.len() < limit {
            rows.push(json!({"line":index + 1,"text":clip(&line, 300)}));
        }
        count += 1;
    }
    let (_, next) = page(args.limit, args.offset, count)?;
    Ok(
        json!({"run_id":args.run_id,"file":file,"match_count":count,"lines":rows,"next_offset":next}),
    )
}

fn summarize(
    directory: &Path,
    result: LabResult,
    limit: Option<usize>,
    offset: usize,
) -> Result<Value> {
    let mut output = match result {
        LabResult::Tests(report) => {
            let (limit, next) = page(limit, offset, report.runs.len())?;
            let mut runs: Vec<_> = report.runs.iter().collect();
            runs.sort_by_key(|r| r.passed);
            let rows = runs.iter().skip(offset).take(limit).map(|r| {
                let mut row = json!({"target":clip(&r.target,200),"passed":r.passed,"status":r.status,"seconds":r.seconds});
                if !r.passed {
                    row["stdout_tail"] = json!(tail(&r.stdout, 500));
                    row["stderr_tail"] = json!(tail(&r.stderr, 500));
                }
                row
            }).collect::<Vec<_>>();
            json!({"kind":"test","passed":report.passed(),"failed_count":runs.iter().filter(|r| !r.passed).count(),"run_count":runs.len(),"runs":rows,"next_offset":next,"report":directory.join("tests.json")})
        }
        LabResult::Benchmark(report) => {
            let (limit, next) = page(limit, offset, report.cases.len())?;
            let rows = report.cases.iter().skip(offset).take(limit).map(|case| {
                let mut metrics = case.metrics();
                let elapsed = metrics.remove("elapsed (s)");
                let medians: std::collections::BTreeMap<_,_> = metrics.into_iter().map(|(name, value)|(name, value.median)).collect();
                json!({"insights":case.insights(&report.recipe.performance),"size":case.size,"samples":case.samples.len(),"elapsed_seconds":elapsed.map(|s|json!({"median":s.median,"p95":s.p95,"stddev":s.stddev})), "counter_medians":medians,"stdout_stable":case.stable_output()})
            }).collect::<Vec<_>>();
            let scaling = report.scaling();
            json!({"kind":"benchmark","microbenchmark":report.recipe.performance.microbenchmark,"revision":report.revision,"summary":directory.join("summary.md").is_file().then(||directory.join("summary.md")),"case_count":report.cases.len(),"cases":rows,"next_offset":next,
                "scaling":scaling.iter().skip(offset).take(limit).map(|(a,b,e)|json!({"from":a,"to":b,"observed_exponent":e})).collect::<Vec<_>>(),
                "verify_stdout":report.recipe.verify_stdout,"build_seconds":report.build_seconds,"report":directory.join("benchmark.json")})
        }
        LabResult::Profile(capture) => {
            let hotspots = capture.hotspots();
            let (limit, next) = page(limit, offset, hotspots.len())?;
            let total = capture
                .report
                .graph
                .frames
                .first()
                .map_or(0, |root| root.weight);
            let rows = hotspots.iter().skip(offset).take(limit).map(|row| {
                let mut value = json!({"symbol":clip(&row.label,240),"self_weight":row.own,"inclusive_weight":row.inclusive,"self_percent":(total>0).then(|| (row.own as f64 / total as f64 * 10000.).round()/100.)});
                if let Some((path,line)) = lab::location(&row.label,&capture.recipe.directory) {
                    value["location"] = json!({"file":path,"line":line});
                }
                value
            }).collect::<Vec<_>>();
            let heap_peak = capture
                .report
                .heap_history
                .iter()
                .map(|point| point.peak)
                .max();
            json!({"kind":if capture.report.mode == Mode::Cpu {"cpu"} else {"heap"},"size":capture.size,
                "opportunities":capture.opportunities.iter().take(limit.min(5)).collect::<Vec<_>>(),"opportunity_count":capture.opportunities.len(),
                "metrics":capture.report.metrics,"recorded_weight":total,"hotspot_count":hotspots.len(),"hotspots":rows,"next_offset":next,
                "heap_history_peak_bytes":heap_peak,"note":clip(&capture.report.note,600),"report":directory.join("capture.json")})
        }
        LabResult::Artifacts(report) => {
            let (limit, next) = page(limit, offset, report.files.len())?;
            let files = report
                .files
                .iter()
                .skip(offset)
                .take(limit)
                .collect::<Vec<_>>();
            let preview_file = match report.title.as_str() {
                "Compiler artifacts" => Some("compiler-remarks.txt"),
                "Binary size" => Some("largest-symbols.txt"),
                _ => None,
            };
            let preview = preview_file.and_then(|name| {
                let mut bytes = Vec::new();
                fs::File::open(directory.join(name))
                    .ok()?
                    .take(1500)
                    .read_to_end(&mut bytes)
                    .ok()?;
                Some(clip(&String::from_utf8_lossy(&bytes), 800))
            });
            json!({"kind":"artifacts","title":report.title,"summary":clip(&report.summary,600),"file_count":report.files.len(),"files":files,"next_offset":next,
                "preview_file":preview_file,"preview":preview,"report":directory.join("artifacts.json")})
        }
    };
    output["run_id"] = json!(run_id(directory));
    output["directory"] = json!(directory);
    output["recipe"] = json!(directory.join("recipe.json"));
    Ok(output)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CompareArgs {
    baseline: String,
    current: String,
    limit: Option<usize>,
    #[serde(default)]
    offset: usize,
}

pub(super) fn compare(args: CompareArgs) -> Result<Value> {
    page(args.limit, args.offset, 0)?;
    let before = lab::read_result(&run_path(&args.baseline)?)?;
    let after = lab::read_result(&run_path(&args.current)?)?;
    let mut result = match (before, after) {
        (LabResult::Benchmark(before), LabResult::Benchmark(after)) => {
            let mut changes = lab::compare(&before, &after)?;
            changes.sort_by(|a, b| {
                (a.metric != "elapsed (s)")
                    .cmp(&(b.metric != "elapsed (s)"))
                    .then(b.regression.cmp(&a.regression))
                    .then(a.size.cmp(&b.size))
                    .then(a.metric.cmp(&b.metric))
            });
            let (limit, next) = page(args.limit, args.offset, changes.len())?;
            let rows = changes.iter().skip(args.offset).take(limit).map(|row| {
                let mut value = json!({"size":row.size,"metric":row.metric,"before":row.baseline,"after":row.current,"change_percent":(row.change_percent*100.).round()/100.,"regression":row.regression,"verdict":row.verdict,"change_ci95_percent":row.change_ci95_percent,"threshold_percent":row.threshold_percent});
                if row.metric == "elapsed (s)" && row.current > 0. {
                    value["speedup"] = json!(row.baseline / row.current);
                }
                value
            }).collect::<Vec<_>>();
            json!({"kind":"benchmark","inconclusive_count":changes.iter().filter(|r|r.verdict=="inconclusive").count(),"metrics_compared":changes.len(),"regression_count":changes.iter().filter(|r|r.regression).count(),
                "stdout_verified":after.recipe.verify_stdout,"regression_threshold_percent":after.recipe.regression_percent,"changes":rows,"next_offset":next})
        }
        (LabResult::Profile(before), LabResult::Profile(after)) => {
            let frames = lab::differential(&before, &after)?;
            let mut changed: Vec<_> = frames
                .iter()
                .enumerate()
                .skip(1)
                .filter(|(_, f)| f.before != f.after)
                .collect();
            changed.sort_by(|(_, a), (_, b)| {
                (b.after - b.before)
                    .abs()
                    .total_cmp(&(a.after - a.before).abs())
                    .then(a.label.cmp(&b.label))
            });
            let mut parents = vec![0; frames.len()];
            for (id, frame) in frames.iter().enumerate() {
                for &child in &frame.children {
                    parents[child] = id;
                }
            }
            let (limit, next) = page(args.limit, args.offset, changed.len())?;
            let rows = changed.iter().skip(args.offset).take(limit).map(|(id,frame)|json!({
                "symbol":clip(&frame.label,240), "caller":clip(&frames[parents[*id]].label,180),
                "before_percent":(frame.before*10000.).round()/100.,"after_percent":(frame.after*10000.).round()/100.,
                "change_percentage_points":((frame.after-frame.before)*10000.).round()/100.
            })).collect::<Vec<_>>();
            json!({"kind":"profile","changed_stack_count":changed.len(),"changes":rows,"next_offset":next,
                "note":"Changes in inclusive normalized stack share. Use benchmark timings and counters for absolute performance changes."})
        }
        _ => bail!("Compare two benchmark runs or two compatible CPU/heap captures"),
    };
    result["baseline"] = json!(args.baseline);
    result["current"] = json!(args.current);
    Ok(result)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HeapArgs {
    run_id: String,
    #[serde(default)]
    sort: crate::profile::Rank,
    #[serde(default)]
    target_only: bool,
    #[serde(default)]
    query: String,
    limit: Option<usize>,
    #[serde(default)]
    offset: usize,
}

pub(super) fn heap_sites(args: HeapArgs) -> Result<Value> {
    page(args.limit, args.offset, 0)?;
    let directory = run_path(&args.run_id)?;
    let LabResult::Profile(capture) = lab::read_result(&directory)? else {
        bail!("Expected a saved heap profile");
    };
    let report = &capture.report;
    ensure!(report.mode == Mode::Heap, "Expected a saved heap profile");
    ensure!(
        report.ranks().contains(&args.sort),
        "Sort unavailable for this capture. Available sorts: {}",
        serde_json::to_string(report.ranks())?
    );
    let mut sites = report.sites(args.sort, &args.query);
    if args.target_only {
        ensure!(
            report.ranks().contains(&crate::profile::Rank::Live),
            "target_only requires a new native heap capture"
        );
        sites.retain(|s| s.has_target_frame == Some(true));
    }
    let (limit, next) = page(args.limit, args.offset, sites.len())?;
    let total = report.graph.frames[0].weight;
    let mut rows = Vec::new();
    for site in sites.iter().skip(args.offset).take(limit) {
        let mut row = serde_json::to_value(site)?;
        row["symbol"] = json!(clip(site.symbol, 240));
        row["percent_of_recorded_bytes"] =
            json!((total > 0).then(|| (site.bytes as f64 * 10000. / total as f64).round() / 100.));
        let mut stack = report
            .callers(site.id)
            .take(16)
            .map(|s| clip(s, 180))
            .collect::<Vec<_>>();
        row["stack_truncated"] = json!(report.callers(site.id).nth(16).is_some());
        stack.reverse();
        row["stack"] = json!(stack);
        if let Some((path, line)) = report
            .callers(site.id)
            .find_map(|label| lab::location(label, &capture.recipe.directory))
        {
            row["location"] = json!({"file":path,"line":line});
        }
        rows.push(row);
    }
    Ok(
        json!({"run_id":args.run_id,"basis":report.basis(),"recorded_bytes":total,
        "native_peak_bytes":report.heap_history.iter().map(|p|p.peak).max(),
        "native_live_bytes":report.heap_history.last().map(|p|p.live),
        "matched_bytes":sites.iter().map(|s|s.bytes).sum::<u64>(),
        "target_only":args.target_only,"sort":args.sort,"available_sorts":report.ranks(),"metrics":report.metrics,
        "match_count":sites.len(),"sites":rows,"next_offset":next,"note":clip(&report.note,600),
        "report":directory.join("capture.json")}),
    )
}

pub(super) fn check(current: &str, baseline: Option<&str>) -> Result<(Value, i32)> {
    let load = |id: &str| {
        let path = Path::new(id);
        if path.is_file() {
            lab::Benchmark::load(path)
        } else {
            lab::Benchmark::load(&run_path(id)?.join("benchmark.json"))
        }
    };
    let report = load(current)?;
    let changes = if let Some(id) = baseline {
        lab::compare(&load(id)?, &report)?
    } else {
        Vec::new()
    };
    let mut failed = changes.iter().any(|row| row.regression);
    let uncertain = changes.iter().any(|row| row.verdict == "inconclusive");
    let mut count = 0;
    let mut cases = Vec::new();
    for case in &report.cases {
        let data = case.insights(&report.recipe.performance);
        count += data.checks.len();
        failed |= data.checks.iter().any(|c| !c.passed);
        ensure!(
            !report.recipe.verify_stdout || case.stable_output(),
            "Unstable benchmark output"
        );
        cases.push(json!({"size":case.size,"insights":data}));
    }
    ensure!(
        count > 0 || baseline.is_some(),
        "Supply a baseline or configure performance budgets"
    );
    let (status, code) = if failed {
        ("failed", 2)
    } else if uncertain {
        ("inconclusive", 3)
    } else {
        ("passed", 0)
    };
    Ok((
        json!({"status":status,"checks":count,"cases":cases,"changes":changes,"verify_stdout":report.recipe.verify_stdout}),
        code,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OpportunityArgs {
    run_id: String,
    related: Option<String>,
    limit: Option<usize>,
    #[serde(default)]
    offset: usize,
}

pub(super) fn opportunities(args: OpportunityArgs) -> Result<Value> {
    let load = |id: &str| -> Result<lab::Capture> {
        let LabResult::Profile(c) = lab::read_result(&run_path(id)?)? else {
            bail!("Need a CPU or heap capture")
        };
        Ok(c)
    };
    let capture = load(&args.run_id)?;
    let other = args.related.as_deref().map(load).transpose()?;
    if let Some(c) = &other {
        ensure!(
            c.report.mode != capture.report.mode && lab::compatible(&capture, c),
            "Expected the same workload and the opposite profile mode"
        );
    }
    let (limit, next) = page(args.limit, args.offset, capture.opportunities.len())?;
    let rows = capture
        .opportunities
        .iter()
        .skip(args.offset)
        .take(limit)
        .map(|row| {
            let related = other.as_ref().and_then(|c| {
                c.opportunities.iter().find(|b| {
                    b.file == row.file
                        && b.fingerprint == row.fingerprint
                        && b.start == row.start
                        && b.end == row.end
                        && b.function == row.function
                })
            });
            json!({"primary":row,"related":related})
        })
        .collect::<Vec<_>>();
    Ok(
        json!({"run_id":args.run_id,"root":capture.recipe.directory,"mode":capture.report.mode,
        "note":clip(&capture.report.note,600),"related_note":other.as_ref().map(|c|clip(&c.report.note,600)),
        "coverage_percent":capture.opportunities.iter().map(|r|r.percent).sum::<f64>(),
        "basis":"Nearest project frame per sample. Static estimates use saved source at capture. Unmapped frames and missing matches are not evidence of zero cost.",
        "opportunities":rows,"count":capture.opportunities.len(),"next_offset":next}),
    )
}

pub(super) fn history(args: ReadArgs, cancel: &Cancellation) -> Result<Value> {
    let reference = lab::Benchmark::load(&run_path(&args.run_id)?.join("benchmark.json"))?;
    let entries = lab::history(&lab::storage()?)?
        .into_iter()
        .filter(|e| e.kind == "Benchmark" && e.project == reference.recipe.directory)
        .collect::<Vec<_>>();
    let (limit, next) = page(args.limit, args.offset, entries.len())?;
    let mut runs = vec![];
    for entry in entries.iter().skip(args.offset).take(limit) {
        ensure!(!cancel.is_cancelled(), "Cancelled");
        let id = run_id(&entry.directory);
        let report = lab::Benchmark::load(&entry.directory.join("benchmark.json"));
        let row = report.and_then(|r| {
            let changes = lab::compare(&reference, &r)?;
            let cases = changes.iter().filter(|c| c.metric == "elapsed (s)").map(|c| {
                let verdict = if id == args.run_id { "reference" } else { c.verdict };
                json!({"size":c.size,"median_seconds":c.current,"change_percent":c.change_percent,"verdict":verdict})
            }).collect::<Vec<_>>();
            Ok(json!({"run_id":id,"created":r.created,"revision":r.revision,"cases":cases}))
        }).unwrap_or_else(|e| json!({"run_id":id,"skipped":clip(&e.to_string(),160)}));
        runs.push(row);
    }
    Ok(
        json!({"reference":args.run_id,"runs":runs,"next_offset":next,"project_benchmarks":entries.len(),"microbenchmark":reference.recipe.performance.microbenchmark}),
    )
}

pub(super) fn workflow(args: Value, micro: bool, cancel: &Cancellation) -> Result<Value> {
    let recipe = super::arguments::<RecipeInput>(args["recipe"].clone())?.load()?;
    let profiles = args["profiles"] == true;
    let baseline = args["baseline"].as_str();
    let perf = &recipe.performance;
    ensure!(
        !micro || perf.microbenchmark,
        "Set performance.microbenchmark=true in the paired driver recipe"
    );
    ensure!(
        !profiles || !perf.microbenchmark,
        "Profile each implementation separately"
    );
    let budget = [
        perf.min_paired_speedup,
        perf.max_median_ms,
        perf.max_p95_ms,
        perf.max_peak_rss_mib,
        perf.min_ops_per_second,
        perf.max_cv_percent,
    ]
    .iter()
    .any(Option::is_some);
    ensure!(
        micro || budget || baseline.is_some(),
        "Supply a baseline or configure performance budgets"
    );
    let run = |action| execute(recipe.clone(), action, Some(32), 0, cancel);
    if micro {
        return run(Action::Benchmark);
    }
    let mut result = json!({});
    if args["scan"] == true {
        let mut cache = crate::analysis::ScanCache::default();
        for sort in ["time", "space"] {
            result[sort] = super::static_analysis::analyze(
                super::arguments(json!({"root":recipe.directory,"sort":sort}))?,
                cancel,
                Some(&mut cache),
            )?;
        }
    }
    if args["tests"] == true {
        result["tests"] = run(Action::Test)?;
        if result["tests"]["passed"] != true {
            result["status"] = json!("tests_failed");
            return Ok(result);
        }
    }
    let benchmark = run(Action::Benchmark)?;
    let (verdict, _) = check(
        benchmark["run_id"]
            .as_str()
            .context("Missing benchmark ID")?,
        baseline,
    )?;
    result["status"] = verdict["status"].clone();
    result["budget"] = verdict;
    result["benchmark"] = benchmark;
    if profiles {
        let cpu = run(Action::Cpu)?;
        let heap = run(Action::Heap)?;
        for (key, a, b) in [("cpu", &cpu, &heap), ("heap", &heap, &cpu)] {
            result[key] = opportunities(super::arguments(
                json!({"run_id":a["run_id"],"related":b["run_id"]}),
            )?)?;
        }
    }
    Ok(result)
}
