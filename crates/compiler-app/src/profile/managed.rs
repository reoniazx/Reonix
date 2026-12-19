use super::*;
use serde_json::Value;

fn read(file: &Path) -> Result<Value> {
    ensure!(
        file.metadata()?.len() <= 64 * 1024 * 1024,
        "Runtime profile exceeds 64 MiB"
    );
    Ok(serde_json::from_slice(&std::fs::read(file)?)?)
}

pub(super) fn python_heap(file: &Path, report: &mut Report) -> Result<()> {
    let result = read(file)?;
    let live = result[0].as_u64().context("Missing Python heap snapshot")?;
    let peak = result[1].as_u64().context("Missing Python peak")?;
    let sites = result[2].as_u64().context("Missing trace count")?;
    let graph = &mut report.graph;
    for group in result[3].as_array().context("Missing Python traces")? {
        let weight = group[0].as_u64().context("Missing trace size")?;
        let blocks = group[1].as_u64().context("Missing block count")?;
        graph.frames[0].weight += weight;
        graph.frames[0].calls += blocks;
        let mut parent = 0;
        for name in group[2].as_array().context("Missing traceback")? {
            parent = graph.add(
                parent,
                name.as_str().unwrap_or("?").to_owned(),
                weight,
                blocks,
            );
        }
    }
    report.metrics = vec![
        ("Python live".into(), bytes(live)),
        ("peak traced".into(), bytes(peak)),
        ("tracebacks".into(), sites.to_string()),
    ];
    report.note="tracemalloc · Width shows live traced bytes just after the script, before interpreter shutdown. Up to 5,000 largest tracebacks. Freed allocations are excluded.".into();
    Ok(())
}

fn name(node: &Value) -> String {
    let frame = &node["callFrame"];
    let name = frame["functionName"]
        .as_str()
        .filter(|v| !v.is_empty())
        .unwrap_or("(anonymous)");
    let url = frame["url"].as_str().unwrap_or("");
    let line = frame["lineNumber"].as_i64().unwrap_or(-1) + 1;
    if url.is_empty() {
        return name.into();
    }
    format!("{name}  {url}:{line}")
}

pub(super) fn v8(file: &Path, report: &mut Report) -> Result<()> {
    let data = read(file)?;
    let graph = &mut report.graph;
    match report.mode {
        Mode::Cpu => {
            let nodes = data["nodes"].as_array().context("Missing V8 CPU nodes")?;
            let by_id: HashMap<_, _> = nodes
                .iter()
                .filter_map(|n| Some((n["id"].as_u64()?, n)))
                .collect();
            let mut todo = vec![(nodes.first().context("Empty V8 CPU profile")?, 0)];
            let mut visited = std::collections::HashSet::new();
            while let Some((node, parent)) = todo.pop() {
                ensure!(
                    visited.insert(node["id"].as_u64().context("Invalid node ID")?),
                    "Invalid V8 call tree"
                );
                let id = graph.add(
                    parent,
                    name(node),
                    node["hitCount"].as_u64().unwrap_or(0),
                    0,
                );
                for child in node["children"].as_array().into_iter().flatten() {
                    if let Some(n) = child.as_u64().and_then(|c| by_id.get(&c)) {
                        todo.push((n, id));
                    }
                }
            }
            report.note="V8 · Width shows sampled JavaScript stacks, including runtime and idle time. Counters include Node startup.".into();
        }
        Mode::Heap => {
            let mut todo = vec![(data.get("head").context("Missing V8 heap profile")?, 0)];
            while let Some((node, parent)) = todo.pop() {
                let id = graph.add(
                    parent,
                    name(node),
                    node["selfSize"].as_u64().unwrap_or(0),
                    0,
                );
                for child in node["children"].as_array().into_iter().flatten() {
                    todo.push((child, id));
                }
            }
            report.note="V8 · Sampled heap bytes by allocation site at shutdown. Sampling interval 4 KiB. Includes Node internals and excludes native malloc history.".into();
        }
    }
    for id in (1..graph.frames.len()).rev() {
        let parent = graph.frames[id].parent;
        graph.frames[parent].weight += graph.frames[id].weight;
    }
    let weight = graph.frames[0].weight;
    report.metrics.push(if report.mode == Mode::Heap {
        ("V8 sampled heap".into(), bytes(weight))
    } else {
        ("V8 samples".into(), weight.to_string())
    });
    Ok(())
}

pub(super) fn python_cpu(file: &Path, report: &mut Report) -> Result<()> {
    let data = read(file)?;
    let graph = &mut report.graph;
    for row in data.as_array().context("Missing Python stacks")? {
        let weight = row[1].as_u64().context("Missing Python sample count")?;
        graph.frames[0].weight += weight;
        let mut parent = 0;
        for f in row[0].as_array().context("Expected Python stack")? {
            parent = graph.add(parent, f.as_str().unwrap_or("?").to_owned(), weight, 0);
        }
    }
    report.note=if graph.frames[0].weight==0{"No Python stacks sampled. Try a longer workload. Process counters include interpreter startup."}
        else{"Python thread samples include waits and depend on the GIL. Up to 5,000 most frequent stacks. Process counters include profiler overhead."}.into();
    Ok(())
}
