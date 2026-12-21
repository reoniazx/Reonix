//! Statistics over independent launches. No warmups or discarded outliers.
use super::{benchmark::Case, *};
use benchmark::Statistics;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Performance {
    pub microbenchmark: bool,
    pub min_paired_speedup: Option<f64>,
    pub operations_per_launch: Option<u64>,
    pub size_is_operations: bool,
    pub max_median_ms: Option<f64>,
    pub max_p95_ms: Option<f64>,
    pub max_peak_rss_mib: Option<f64>,
    pub min_ops_per_second: Option<f64>,
    pub max_cv_percent: Option<f64>,
    pub rss_regression_percent: Option<f64>,
}

impl Performance {
    pub fn validate(&self, sizes: &[u64]) -> Result<()> {
        ensure!(
            !self.microbenchmark
                || (!self.size_is_operations && self.operations_per_launch.is_none()),
            "Microbenchmarks already measure one operation"
        );
        ensure!(
            self.operations_per_launch != Some(0),
            "operations_per_launch must be positive"
        );
        ensure!(
            !self.size_is_operations || (!sizes.is_empty() && self.operations_per_launch.is_none()),
            "size_is_operations requires sizes and excludes operations_per_launch"
        );
        ensure!(
            self.microbenchmark
                || self.min_ops_per_second.is_none()
                || self.size_is_operations
                || self.operations_per_launch.is_some(),
            "Throughput budget requires an operation count"
        );
        ensure!(
            self.microbenchmark || self.min_paired_speedup.is_none(),
            "min_paired_speedup requires microbenchmark"
        );
        for limit in [
            self.min_paired_speedup,
            self.max_median_ms,
            self.max_p95_ms,
            self.max_peak_rss_mib,
            self.min_ops_per_second,
            self.max_cv_percent,
            self.rss_regression_percent,
        ]
        .into_iter()
        .flatten()
        {
            ensure!(
                limit.is_finite() && limit >= 0.,
                "Performance limits must be finite and nonnegative"
            );
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub(crate) struct Check {
    pub metric: &'static str,
    pub value: Option<f64>,
    pub limit: f64,
    pub minimum: bool,
    pub passed: bool,
}

#[derive(Serialize)]
pub(crate) struct Insights {
    pub paired_speedup: Option<f64>,
    pub paired_speedup_ci95: Option<[f64; 2]>,
    pub baseline_ns_per_op: Option<f64>,
    pub median_ms: f64,
    pub p95_ms: f64,
    pub median_ci95_ms: Option<[f64; 2]>,
    pub cv_percent: Option<f64>,
    pub outlier_runs: Vec<usize>,
    pub drift_percent: Option<f64>,
    pub ops_per_second: Option<f64>,
    pub ns_per_op: Option<f64>,
    pub peak_rss_mib: Option<f64>,
    pub checks: Vec<Check>,
}

// Invert the two-sided sign test for the population median. The probability
// of fewer than k observations below it is a Binomial(n, 1/2) lower tail.
pub(super) fn interval(mut values: Vec<f64>, alpha: f64) -> Option<[f64; 2]> {
    let n = values.len();
    if !(1..=500).contains(&n) {
        return None;
    }
    let mut mass = 0.5_f64.powi(n as i32);
    let mut tail = 0.;
    let mut k = 0;
    while k < n / 2 && tail + mass <= alpha / 2. {
        tail += mass;
        mass *= (n - k) as f64 / (k + 1) as f64;
        k += 1;
    }
    if k == 0 {
        return None;
    }
    values.sort_by(f64::total_cmp);
    Some([values[k - 1], values[n - k]])
}

impl Case {
    pub fn insights(&self, config: &Performance) -> Insights {
        let times: Vec<_> = self
            .samples
            .iter()
            .map(|s| s.elapsed_seconds * 1000.)
            .collect();
        let stats = Statistics::of(&times).expect("validated benchmark times");
        let cv = (times.len() > 1 && stats.mean > 0.).then(|| stats.stddev / stats.mean * 100.);
        let half = times.len() / 2;
        let drift_percent = (half >= 3)
            .then(|| {
                let first = Statistics::of(&times[..half])?.median;
                let last = Statistics::of(&times[times.len() - half..])?.median;
                (first > 0.).then(|| (last / first - 1.) * 100.)
            })
            .flatten();
        let mut sorted = times.clone();
        sorted.sort_by(f64::total_cmp);
        let mut outlier_runs = Vec::new();
        if times.len() >= 8 {
            let low = sorted[times.len() / 4];
            let high = sorted[times.len() - 1 - times.len() / 4];
            let fence = (high - low) * 1.5;
            for (i, t) in times.iter().enumerate() {
                if *t < low - fence || *t > high + fence {
                    outlier_runs.push(i + 1);
                }
            }
        }
        let ops = if config.microbenchmark {
            Some(1)
        } else if config.size_is_operations {
            self.size
        } else {
            config.operations_per_launch
        }
        .map(|n| n as f64);
        let throughput = ops
            .filter(|_| stats.median > 0.)
            .map(|n| n * 1000. / stats.median);
        let rss = self
            .samples
            .iter()
            .try_fold(0_f64, |peak, s| {
                Some(peak.max(*s.counters.get("max RSS (bytes)")?))
            })
            .map(|bytes| bytes / 1048576.);
        let mut checks = Vec::new();
        for (metric, value, limit, minimum) in [
            ("Median ms", Some(stats.median), config.max_median_ms, false),
            ("P95 ms", Some(stats.p95), config.max_p95_ms, false),
            ("Peak RSS MiB", rss, config.max_peak_rss_mib, false),
            ("Ops/s", throughput, config.min_ops_per_second, true),
            ("CV %", cv, config.max_cv_percent, false),
        ] {
            if let Some(limit) = limit {
                checks.push(Check {
                    metric,
                    value,
                    limit,
                    minimum,
                    passed: value.is_some_and(|v| if minimum { v >= limit } else { v <= limit }),
                });
            }
        }
        let baseline = self
            .samples
            .iter()
            .filter_map(|s| s.counters.get("baseline ns/op").copied())
            .collect::<Vec<_>>();
        let ratios = self
            .samples
            .iter()
            .zip(&baseline)
            .map(|(s, b)| b / (s.elapsed_seconds * 1e9))
            .collect::<Vec<_>>();
        let paired_speedup = Statistics::of(&ratios).map(|s| s.median);
        if let Some(limit) = config.min_paired_speedup {
            checks.push(Check {
                metric: "Median paired speedup",
                value: paired_speedup,
                limit,
                minimum: true,
                passed: paired_speedup.is_some_and(|x| x >= limit),
            });
        }
        Insights {
            paired_speedup,
            paired_speedup_ci95: interval(ratios, 0.05),
            baseline_ns_per_op: Statistics::of(&baseline).map(|s| s.median),
            median_ms: stats.median,
            p95_ms: stats.p95,
            median_ci95_ms: interval(times, 0.05),
            cv_percent: cv,
            outlier_runs,
            drift_percent,
            ops_per_second: throughput,
            ns_per_op: ops.map(|n| stats.median * 1e6 / n),
            peak_rss_mib: rss,
            checks,
        }
    }
}

impl Benchmark {
    pub fn summary(&self) -> String {
        use std::fmt::Write;
        let mut text = format!(
            "# Benchmark · {}\n\n{} launches per input · {} warmups · build {:.3} s\n\n",
            self.recipe.name.replace(['\n', '\r'], " "),
            self.recipe.runs,
            self.recipe.warmups,
            self.build_seconds
        );
        let fmt = |v: Option<f64>| v.map_or_else(|| "—".into(), |x| format!("{x:.3}"));
        let (unit, scale) = if self.recipe.performance.microbenchmark {
            ("ns", 1e6)
        } else {
            ("ms", 1.)
        };
        text.push_str(&format!("| Input | Median {unit} | 95% interval {unit} | P95 {unit} | CV % | Drift % | Ops/s | ns/op | Peak RSS MiB | Outliers |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n"));
        let mut details = String::new();
        for case in &self.cases {
            let d = case.insights(&self.recipe.performance);
            let size = case.size.map_or("Default".into(), |n| n.to_string());
            let ci = d.median_ci95_ms.map_or("—".into(), |[a, b]| {
                format!("{:.3}–{:.3}", a * scale, b * scale)
            });
            writeln!(
                text,
                "| {size} | {:.3} | {ci} | {:.3} | {} | {} | {} | {} | {} | {} |",
                d.median_ms * scale,
                d.p95_ms * scale,
                fmt(d.cv_percent),
                fmt(d.drift_percent),
                fmt(d.ops_per_second),
                fmt(d.ns_per_op),
                fmt(d.peak_rss_mib),
                d.outlier_runs.len()
            )
            .unwrap();
            if let Some(speed) = d.paired_speedup {
                let interval = d
                    .paired_speedup_ci95
                    .map_or("unavailable".into(), |[a, b]| format!("{a:.3}–{b:.3}×"));
                writeln!(details,
                    "- {size} · in-process baseline {} ns/op · candidate {} ns/op · median paired speedup {speed:.3}× · 95% interval {interval}",
                    fmt(d.baseline_ns_per_op), fmt(d.ns_per_op)
                ).unwrap();
            }
            for c in d.checks {
                writeln!(
                    details,
                    "- {size} · {} · {} {} {} {}",
                    if c.passed { "PASS" } else { "FAIL" },
                    c.metric,
                    fmt(c.value),
                    if c.minimum { "≥" } else { "≤" },
                    c.limit
                )
                .unwrap();
            }
            if !case.stable_output() {
                writeln!(details, "- {size} · Output varied across launches").unwrap();
            }
        }
        let timing = if self.recipe.performance.microbenchmark {
            "In-process time per candidate operation. Process counters cover both variants and calibration."
        } else {
            "Times include process startup."
        };
        format!(
            "{text}\n{details}\n{timing} Outliers remain in all statistics. Drift compares the last half with the first.\n"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::benchmark::Sample;
    use super::*;
    #[test]
    fn exact_bounds_and_outliers_keep_every_sample() {
        assert_eq!(interval(vec![1.; 5], 0.05), None);
        assert_eq!(interval(vec![1.; 6], 0.025), None);
        assert_eq!(
            interval((1..=10).rev().map(f64::from).collect(), 0.05),
            Some([2., 9.])
        );
        let case = Case {
            size: None,
            samples: (0..10)
                .map(|i| Sample {
                    elapsed_seconds: if i == 9 { 0.1 } else { 0.001 },
                    counters: BTreeMap::new(),
                    stdout_hash: String::new(),
                    stdout_bytes: 0,
                })
                .collect(),
        };
        let d = case.insights(&Performance {
            operations_per_launch: Some(10),
            max_peak_rss_mib: Some(64.),
            ..Default::default()
        });
        assert_eq!(d.outlier_runs, [10]);
        assert_eq!(d.median_ms, 1.);
        assert_eq!(d.ops_per_second, Some(10000.));
        assert!(d.p95_ms > 50.);
        assert!(!d.checks[0].passed);
        assert_eq!(d.checks[0].value, None);
    }
    #[test]
    fn invalid_budgets_are_rejected() {
        for config in [
            r#"{"operations_per_launch":0}"#,
            r#"{"microbenchmark":true,"operations_per_launch":2}"#,
            r#"{"min_paired_speedup":1.5}"#,
            r#"{"size_is_operations":true}"#,
            r#"{"min_ops_per_second":10}"#,
            r#"{"max_p95_ms":-1}"#,
        ] {
            assert!(Recipe::parse(&format!(r#"{{"performance":{config}}}"#)).is_err());
        }
    }
}
