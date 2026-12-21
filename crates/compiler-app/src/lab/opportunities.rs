//! Attribute each sample once to the nearest source location in the workload.
//! Keep the static evidence with its capture so later edits don't rewrite history.
use super::*;
use crate::{analysis, profile::Graph};
use std::collections::HashMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Opportunity {
    pub file: PathBuf,
    pub fingerprint: String,
    pub function: String,
    pub start: usize,
    pub end: usize,
    pub hot_line: usize,
    pub time: String,
    pub space: Option<String>,
    pub space_basis: Option<String>,
    pub weight: u64,
    pub percent: f64,
    pub lines: Vec<(usize, u64)>,
}

pub(super) fn rank(graph: &Graph, root: &Path, cancel: &Cancellation) -> Vec<Opportunity> {
    let Some(total) = graph.frames.first().map(|f| f.weight).filter(|t| *t > 0) else {
        return vec![];
    };
    let mut parents: Vec<Option<(PathBuf, usize)>> = vec![None];
    let mut locations = HashMap::new();
    let mut files = BTreeMap::<PathBuf, BTreeMap<usize, u64>>::new();
    for (id, frame) in graph.frames.iter().enumerate().skip(1) {
        if cancel.is_cancelled() {
            return vec![];
        }
        let site = locations
            .entry(&frame.name)
            .or_insert_with(|| {
                let (path, line) = location(&frame.name, root)?;
                let file = path.canonicalize().ok()?;
                file.starts_with(root).then_some((file, line))
            })
            .clone()
            .or_else(|| parents[frame.parent].clone());
        parents.push(site.clone());
        let weight = graph.own(id);
        if let Some((file, line)) = site
            && weight > 0
        {
            *files
                .entry(file.clone())
                .or_default()
                .entry(line)
                .or_default() += weight;
        }
    }
    let mut files: Vec<_> = files.into_iter().collect();
    files.sort_by_key(|(_, lines)| std::cmp::Reverse(lines.values().sum::<u64>()));
    let mut result = Vec::new();
    for (file, lines) in files.into_iter().take(128) {
        if cancel.is_cancelled() {
            break;
        }
        let Ok((fingerprint, scopes)) = analysis::profile_scopes(&file, cancel) else {
            continue;
        };
        let mut groups = BTreeMap::<usize, Vec<(usize, u64)>>::new();
        for (line, weight) in lines {
            if let Some((i, _)) = scopes
                .iter()
                .enumerate()
                .filter(|(_, s)| s.start <= line && line <= s.end)
                .min_by_key(|(_, s)| (s.module, s.end - s.start))
            {
                groups.entry(i).or_default().push((line, weight));
            }
        }
        for (i, mut lines) in groups {
            let scope = &scopes[i];
            lines.sort_by_key(|&(_, weight)| std::cmp::Reverse(weight));
            let weight = lines.iter().map(|x| x.1).sum::<u64>();
            lines.truncate(8);
            result.push(Opportunity {
                file: file.strip_prefix(root).unwrap().into(),
                fingerprint: fingerprint.clone(),
                function: scope.name.chars().take(160).collect(),
                start: scope.start,
                end: scope.end,
                hot_line: lines[0].0,
                lines,
                weight,
                percent: weight as f64 / total as f64 * 100.,
                time: scope.complexity(),
                space: scope.space_site().map(|x| x.0),
                space_basis: scope.space_site().map(|_| scope.space_basis().into()),
            });
        }
    }
    result.sort_by_key(|r| std::cmp::Reverse(r.weight));
    result.truncate(1000);
    result
}

#[test]
fn exclusive_samples_are_attributed_once_and_external_frames_stay_unmapped() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    std::fs::write(
        root.join("work.rs"),
        "fn outer(){\n inner();\n}\nfn inner(){\n for i in 0..n {}\n}\n",
    )?;
    let graph = crate::profile::samples(
        "Call graph:\n    100 thread\n      90 outer  (in demo) [0]  work.rs:2\n        70 inner  (in demo) [1]  work.rs:5\n          50 system\n",
    );
    let rows = rank(&graph, &root, &Cancellation::default());
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].function, "inner");
    assert_eq!(rows[0].weight, 70);
    assert_eq!(rows[1].weight, 20);
    assert_eq!(rows[1].percent, 20.);
    Ok(())
}
