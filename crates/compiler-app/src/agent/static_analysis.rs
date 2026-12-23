//! Small, source-located projections of the existing static analysis reports.
use super::{clip, page};
use crate::{analysis, project, rust::Language};
use anyhow::{Context, Result, ensure};
use compiler_core::trace::{Cancellation, Span};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{cmp::Reverse, path::PathBuf};

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Ranking {
    Review,
    Time,
    Space,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AnalyzeArgs {
    sort: Option<Ranking>,
    root: PathBuf,
    query: Option<String>,
    limit: Option<usize>,
    #[serde(default)]
    offset: usize,
}

fn alerts(scope: &analysis::Scope) -> usize {
    scope.findings.iter().filter(|f| f.attention).count()
}

fn findings(scope: &analysis::Scope, query: &str, offset: usize, limit: usize) -> Vec<Value> {
    let mut findings: Vec<_> = scope.findings.iter().filter(|f| f.attention).collect();
    let order = scope.complexity();
    findings.sort_by_cached_key(|f| {
        let matches_query = query.is_empty() || f.label.to_lowercase().contains(query);
        let operation = f.label.contains("allocation")
            || f.label.contains("hidden iteration")
            || f.label.contains("source size ")
            || f.label.contains("recursion");
        let dominant = scope.time_rank().is_some()
            && Some(f.line) == scope.time_line
            && f.label.starts_with(&order);
        (
            !matches_query,
            !(dominant || f.label.starts_with("Unknown")),
            !operation,
        )
    });
    findings
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|f| json!({"line":f.line,"reason":clip(&f.label, 200),"code":clip(&f.code, 120)}))
        .collect()
}

fn space(scope: &analysis::Scope) -> Value {
    scope.space_site().map_or(
        Value::Null,
        |(order, line, operation)| json!({"order":order,"peak_items":order,"retained_items":scope.retained_items(),"allocation_count":"unknown","line":line,"operation":operation,"basis":scope.space_basis(),"cumulative_items":scope.space_traffic()}),
    )
}

// Qualify the loop model separately from runtime benchmark confidence.
fn time_confidence(scope: &analysis::Scope) -> &'static str {
    match scope.time_rank() {
        None => "unknown",
        Some(_) if scope.time_line.is_none() => "no_modeled_work",
        Some(_) => "heuristic",
    }
}

fn scope_row(scope: &analysis::Scope, query: &str) -> Value {
    json!({
        "name":clip(&scope.name, 200), "lines":[scope.start, scope.end],
        "loop_o":scope.complexity(),"time_confidence":time_confidence(scope),"time_line":scope.time_rank().and(scope.time_line),"space":space(scope), "loops":scope.loops, "depth":scope.depth,
        "review_count":alerts(scope), "findings":findings(scope, query, 0, 8)
    })
}

fn detail(scope: &analysis::Scope) -> Value {
    json!({
        "name":clip(&scope.name, 200), "lines":[scope.start, scope.end],
        "loop_o":scope.complexity(),"time_confidence":time_confidence(scope),"time_line":scope.time_rank().and(scope.time_line),"space":space(scope), "loops":scope.loops,"depth":scope.depth,
        "branches":scope.branches, "bindings":scope.bindings, "mutable":scope.mutable,
        "operations":scope.operations, "call_count":scope.calls,
        "callees":scope.callees.iter().take(12).map(|name| clip(name, 120)).collect::<Vec<_>>(),
        "review_count":alerts(scope)
    })
}

pub(super) fn analyze(
    args: AnalyzeArgs,
    cancel: &Cancellation,
    cache: Option<&mut analysis::ScanCache>,
) -> Result<Value> {
    page(args.limit, args.offset, 0)?;
    let root = args.root.canonicalize().context("Project directory")?;
    ensure!(root.is_dir(), "root must be a directory");
    let report = match cache {
        Some(cache) => analysis::scan_with_progress(&root, cancel, Some(cache), |_| {}),
        None => analysis::scan(&root, cancel),
    };
    ensure!(!cancel.is_cancelled(), "Scan cancelled");
    let query = args.query.as_deref().unwrap_or_default().to_lowercase();
    let ranking = args.sort.unwrap_or(Ranking::Review);
    let mut candidates: Vec<_> = report
        .scopes
        .iter()
        .filter(|s| {
            (match ranking {
                Ranking::Review => alerts(s) > 0 || !query.is_empty(),
                Ranking::Time => alerts(s) > 0 || s.loops > 0 || !query.is_empty(),
                Ranking::Space => s.space_site().is_some(),
            }) && (query.is_empty()
                || s.name.to_lowercase().contains(&query)
                || s.file.to_string_lossy().to_lowercase().contains(&query)
                || s.findings
                    .iter()
                    .any(|f| f.label.to_lowercase().contains(&query)))
        })
        .collect();
    let sort = match ranking {
        Ranking::Review => "review",
        Ranking::Time => "time",
        Ranking::Space => "space",
    };
    candidates.sort_by_cached_key(|s| {
        let rank = match ranking {
            Ranking::Review => None,
            Ranking::Time => s.time_rank(),
            Ranking::Space => s.space_rank(),
        };
        Reverse((rank, s.depth, alerts(s), s.loops, s.branches))
    });
    let (limit, next) = page(args.limit, args.offset, candidates.len())?;
    let rows = candidates
        .iter()
        .skip(args.offset)
        .take(limit)
        .map(|s| {
            let mut row = scope_row(s, &query);
            row["file"] = json!(s.file);
            row["language"] = json!(s.language);
            row
        })
        .collect::<Vec<_>>();
    let languages: Vec<_> = report.languages.iter().map(|(name, t)| {
        json!({"language":name,"big_o_supported":true,"files":t.files,"functions":t.functions,"reviews":t.alerts})
    }).collect();
    Ok(json!({
        "root":root, "files":report.files,"lines":report.lines,"languages":languages,
        "candidate_count":candidates.len(), "candidates":rows,"next_offset":next,
        "issue_count":report.issues.len(),"issues":report.issues.iter().take(3).map(|e|clip(e, 300)).collect::<Vec<_>>(),
        "sort":sort,
        "note":"Static estimates only. O models loops and selected calls. S estimates peak items at a modeled site. Rust collections may be temporary or reuse capacity. Resolved calls assume shared input scale. Cumulative items describe traffic at that site. Unknown sizes are unranked, null means no modeled site. Verify lifetimes and peak memory with a profile."
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InspectArgs {
    file: PathBuf,
    start_line: Option<usize>,
    end_line: Option<usize>,
    #[serde(default)]
    machine_code: bool,
    #[serde(default = "optimized")]
    optimized: bool,
    limit: Option<usize>,
    #[serde(default)]
    offset: usize,
}

fn optimized() -> bool {
    true
}

fn line_span(source: &str, start: Option<usize>, end: Option<usize>) -> Result<Span> {
    let mut starts = vec![0];
    starts.extend(
        source
            .match_indices('\n')
            .map(|(i, _)| i + 1)
            .filter(|&i| i < source.len()),
    );
    let first = start.unwrap_or(1);
    let last = end.or(start).unwrap_or(starts.len());
    ensure!(
        first > 0 && first <= last && last <= starts.len(),
        "Line range must be within 1–{}",
        starts.len()
    );
    Ok(Span::new(
        starts[first - 1],
        starts.get(last).copied().unwrap_or(source.len()),
    ))
}

pub(super) fn inspect(args: InspectArgs, cancel: &Cancellation) -> Result<Value> {
    page(args.limit, args.offset, 0)?;
    let file = args.file.canonicalize().context("Source file")?;
    let source = project::read_file(&file)?;
    let language = Language::from_path(&file);
    ensure!(language != Language::Text, "Unsupported source language");
    let span = line_span(&source, args.start_line, args.end_line)?;
    let report = analysis::inspect_selection(language, &source, span, args.optimized, None, cancel);
    let summary = report.summary.map_err(anyhow::Error::msg)?;
    let total = alerts(&summary);
    let (limit, next) = page(args.limit, args.offset, total)?;
    let mut result = json!({
        "file":file,"language":language.name(),"lines":[report.first_line,report.last_line],
        "metrics":detail(&summary),"function":report.function.as_ref().map(detail),
        "scopes":report.scopes.iter().take(limit).map(|s|scope_row(s, "")).collect::<Vec<_>>(),
        "scope_count":report.scopes.len(),"findings":findings(&summary, "", args.offset, limit),
        "next_offset":next,"notice":report.notice
    });
    if args.machine_code || language == Language::Mini {
        let rows = if language == Language::Mini {
            report.machine
        } else {
            analysis::generate_machine_rows(language, &source, span, args.optimized, cancel)
        };
        result["machine_code"] = match rows {
            Ok(mut rows) => {
                let total_cycles: u64 = rows.iter().map(|r| u64::from(r.cycles)).sum();
                let instructions: usize = rows.iter().map(|r| r.instructions.len()).sum();
                rows.sort_by_key(|r| Reverse(r.cycles));
                json!({"optimized":args.optimized,"weighted_cycles":total_cycles,"instruction_count":instructions,
                    "mapped_line_count":rows.len(),"top_lines":rows.iter().take(limit).map(|r|json!({
                        "line":r.line,"weighted_cycles":r.cycles,"instruction_count":r.instructions.len(),"code":clip(&r.code,120),
                        "instructions":r.instructions.iter().take(4).map(|(asm,_)|clip(asm,100)).collect::<Vec<_>>()
                    })).collect::<Vec<_>>(),"note":"Static instruction weights for mapped ARM64 lines; actual hardware cycles require profiling."})
            }
            Err(error) => json!({"error":clip(&error, 600)}),
        };
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inclusive_line_ranges_keep_utf8_boundaries() -> Result<()> {
        let source = "let ไทย = 1;\r\nlet x = 2;\n";
        assert_eq!(
            &source[line_span(source, Some(1), None)?.range()],
            "let ไทย = 1;\r\n"
        );
        assert_eq!(
            &source[line_span(source, Some(2), None)?.range()],
            "let x = 2;\n"
        );
        assert!(line_span(source, Some(3), None).is_err());
        assert!(line_span(source, Some(0), None).is_err());
        Ok(())
    }
}
