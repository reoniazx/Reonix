//! Saved CPU/heap captures, flat hotspots, and differences in stack share.
use super::*;
use crate::profile::{self, Mode};
use std::collections::HashMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Capture {
    pub recipe: Recipe,
    pub size: Option<u64>,
    pub created: u64,
    #[serde(default)]
    pub input_fingerprint: Option<String>,
    #[serde(default)]
    pub test_selection: Option<Vec<String>>,
    #[serde(default)]
    pub opportunities: Vec<opportunities::Opportunity>,
    pub report: profile::Report,
}

#[derive(Default, Debug)]
pub(crate) struct Hotspot {
    pub label: String,
    pub inclusive: u64,
    pub own: u64,
}

impl Capture {
    pub fn load(path: &Path) -> Result<Self> {
        ensure!(
            path.metadata()?.len() <= 64 * 1024 * 1024,
            "Profile is too large"
        );
        let capture: Self = serde_json::from_slice(&std::fs::read(path)?)?;
        let frames = &capture.report.graph.frames;
        ensure!(!frames.is_empty(), "Profile has no root");
        for (id, frame) in frames.iter().enumerate() {
            ensure!(id == 0 || frame.parent < id, "Invalid frame parent");
            ensure!(
                frame
                    .children
                    .iter()
                    .all(|&child| child > id && frames.get(child).is_some_and(|f| f.parent == id)),
                "Invalid frame children"
            );
        }
        Ok(capture)
    }

    pub fn hotspots(&self) -> Vec<Hotspot> {
        let graph = &self.report.graph;
        let mut map = HashMap::<&str, Hotspot>::new();
        for (id, frame) in graph.frames.iter().enumerate().skip(1) {
            let row = map.entry(&frame.name).or_insert_with(|| Hotspot {
                label: frame.name.clone(),
                ..Default::default()
            });
            row.own = row.own.saturating_add(graph.own(id));
            // Recursive frames are counted once in inclusive symbol totals.
            let mut parent = frame.parent;
            let mut recursive = false;
            while parent != 0 {
                if graph.frames[parent].name == frame.name {
                    recursive = true;
                    break;
                }
                parent = graph.frames[parent].parent;
            }
            if !recursive {
                row.inclusive = row.inclusive.saturating_add(frame.weight);
            }
        }
        let mut rows: Vec<_> = map.into_values().collect();
        rows.sort_by(|a, b| {
            b.own
                .cmp(&a.own)
                .then(b.inclusive.cmp(&a.inclusive))
                .then(a.label.cmp(&b.label))
        });
        rows
    }
}

pub(crate) fn capture(
    recipe: Recipe,
    mode: Mode,
    directory: &Path,
    token: &Cancellation,
    mut log: impl FnMut(String),
) -> Result<Capture> {
    log("Preparing workload…".into());
    let prepared = recipe.prepare(token, |text| log(text.to_owned()))?;
    let size = recipe.profile_input();
    let launch = prepared.launch(&recipe, size);
    log(format!("Capturing {mode:?} profile…"));
    let report = profile::capture_command(
        mode,
        &launch,
        recipe.name.clone(),
        directory,
        recipe.timeout(),
        recipe.stdin.as_deref(),
        token,
        |_, text| log(text.to_owned()),
    )?;
    ensure!(!token.is_cancelled(), "Capture cancelled");
    let input_fingerprint = recipe.stdin.as_deref().map(fingerprint_file).transpose()?;
    log("Matching profile stacks to project functions…".into());
    let opportunities = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(32 * 1024 * 1024)
            .spawn_scoped(scope, || {
                opportunities::rank(&report.graph, &recipe.directory, token)
            })
            .ok()
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default()
    });
    ensure!(!token.is_cancelled(), "Capture cancelled");
    let capture = Capture {
        opportunities,
        recipe,
        size,
        created: timestamp(),
        input_fingerprint,
        test_selection: prepared.test_selection(),
        report,
    };
    write_json(&directory.join("capture.json"), &capture)?;
    Ok(capture)
}

/// Union of the two stack trees, weighted by the maximum normalized self share.
/// A frame's width is the sum of these weights below it; hue is the signed
/// change in its actual inclusive share.
#[derive(Debug)]
pub(crate) struct DifferentialFrame {
    pub label: String,
    pub before: f64,
    pub after: f64,
    pub width: f64,
    pub children: Vec<usize>,
}

pub(crate) fn differential(before: &Capture, after: &Capture) -> Result<Vec<DifferentialFrame>> {
    ensure!(
        before.report.mode == after.report.mode && compatible(before, after),
        "Profile mode or workload differs"
    );
    build_diff(before, after)
}

pub(crate) fn compatible(before: &Capture, after: &Capture) -> bool {
    let a = &before.recipe;
    let b = &after.recipe;
    before.input_fingerprint == after.input_fingerprint
        && before.size == after.size
        && a.directory == b.directory
        && a.command == b.command
        && a.args == b.args
        && a.env == b.env
        && a.stdin == b.stdin
        && testing::same_scope(&a.rust_tests, &b.rust_tests)
        && a.python_tests == b.python_tests
        && before.test_selection == after.test_selection
        && a.cargo.as_ref().map(|c| (&c.package, &c.bin))
            == b.cargo.as_ref().map(|c| (&c.package, &c.bin))
}

fn build_diff(before: &Capture, after: &Capture) -> Result<Vec<DifferentialFrame>> {
    let mut result = vec![DifferentialFrame {
        label: "All stacks".into(),
        before: 0.,
        after: 0.,
        width: 0.,
        children: vec![],
    }];
    let mut index = HashMap::<(usize, String), usize>::new();
    let mut parents = vec![0];
    let mut self_shares = vec![(0.0f64, 0.0f64)];
    for (is_after, capture) in [(false, before), (true, after)] {
        let graph = &capture.report.graph;
        let total = graph.frames[0].weight as f64;
        ensure!(total > 0., "Both profiles require recorded stacks");
        parents.clear();
        parents.push(0);
        if is_after {
            result[0].after = 1.;
            self_shares[0].1 = graph.own(0) as f64 / total;
        } else {
            result[0].before = 1.;
            self_shares[0].0 = graph.own(0) as f64 / total;
        }
        for (id, frame) in graph.frames.iter().enumerate().skip(1) {
            let parent = parents[frame.parent];
            let child = *index
                .entry((parent, frame.name.clone()))
                .or_insert_with(|| {
                    let next = result.len();
                    result.push(DifferentialFrame {
                        label: frame.name.clone(),
                        before: 0.,
                        after: 0.,
                        width: 0.,
                        children: vec![],
                    });
                    result[parent].children.push(next);
                    self_shares.push((0., 0.));
                    next
                });
            parents.push(child);
            let own = graph.own(id) as f64 / total;
            let weight = frame.weight as f64 / total;
            if is_after {
                result[child].after += weight;
                self_shares[child].1 += own;
            } else {
                result[child].before += weight;
                self_shares[child].0 += own;
            }
        }
    }
    for id in (0..result.len()).rev() {
        result[id].width = self_shares[id].0.max(self_shares[id].1)
            + result[id]
                .children
                .iter()
                .map(|&c| result[c].width)
                .sum::<f64>();
    }
    Ok(result)
}

/// Parse source locations supplied by native, Python and V8 profilers.
pub(crate) fn location(label: &str, directory: &Path) -> Option<(PathBuf, usize)> {
    let candidate = label
        .rsplit_once("  ")
        .map_or(label, |(_, tail)| tail)
        .trim();
    let candidate = candidate.strip_prefix("file://").unwrap_or(candidate);
    let (path, line) = candidate.rsplit_once(':')?;
    let line = line.trim_end_matches(')').parse::<usize>().ok()?;
    let path = directory.join(path.trim_start_matches('('));
    (line > 0 && path.is_file()).then_some((path, line))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn differential_keeps_removed_and_added_stacks_and_self_weight() -> Result<()> {
        let recipe = Recipe::default();
        let before = Capture {
            opportunities: vec![],
            recipe: recipe.clone(),
            size: None,
            created: 0,
            input_fingerprint: None,
            test_selection: None,
            report: profile::Report {
                mode: Mode::Cpu,
                target: "fixture".into(),
                metrics: vec![],
                note: String::new(),
                heap_history: vec![],
                graph: profile::samples(
                    "Call graph:\n    100 worker\n      80 old\n      20 common\n",
                ),
            },
        };
        let mut after = before.clone();
        after.recipe = recipe;
        after.report.graph =
            profile::samples("Call graph:\n    100 worker\n      30 new\n      70 common\n");
        let diff = differential(&before, &after)?;
        let old = diff.iter().find(|f| f.label == "old").unwrap();
        let new = diff.iter().find(|f| f.label == "new").unwrap();
        assert_eq!((old.before, old.after), (0.8, 0.));
        assert_eq!((new.before, new.after), (0., 0.3));
        assert!((diff[0].width - 1.8).abs() < 1e-12);
        Ok(())
    }

    #[test]
    #[ignore = "Requires local Python and macOS profiling tools"]
    fn live_lab_profile_arguments_environment_and_stdin() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let script = dir.path().join("work.py");
        let input = dir.path().join("input");
        std::fs::write(&input, "ready")?;
        std::fs::write(
            &script,
            "import os,sys,time\nassert sys.argv[1]=='lab' and os.environ['LAB_INPUT']=='ok' and sys.stdin.read()=='ready'\ndata=bytearray(100000)\nend=time.monotonic()+0.12\nwhile time.monotonic()<end: pass\n",
        )?;
        let recipe = Recipe {
            directory: dir.path().into(),
            command: vec!["python3".into(), script.to_string_lossy().into_owned()],
            args: vec!["lab".into()],
            env: BTreeMap::from([("LAB_INPUT".into(), "ok".into())]),
            stdin: Some(input),
            timeout_seconds: 10,
            ..Default::default()
        };
        for mode in [Mode::Cpu, Mode::Heap] {
            let capture = capture(
                recipe.clone(),
                mode,
                dir.path(),
                &Cancellation::default(),
                |_| {},
            )?;
            assert!(
                capture.report.graph.frames[0].weight > 0,
                "{:?}",
                capture.report.note
            );
            assert!(
                capture
                    .hotspots()
                    .iter()
                    .any(|h| h.label.contains("work.py"))
            );
            let saved = Capture::load(&dir.path().join("capture.json"))?;
            assert!(
                differential(&saved, &capture)?
                    .iter()
                    .all(|f| f.before == f.after)
            );
        }
        Ok(())
    }
}
