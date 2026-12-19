//! One row per terminal allocation path. Inclusive ancestors would double count.
use super::{Mode, Report};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Lifetime {
    pub freed_bytes: u64,
    pub caller: Option<usize>,
    pub live_bytes: u64,
    pub live_blocks: u64,
    pub peak_bytes: u64,
    pub largest_bytes: u64,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rank {
    #[default]
    Bytes,
    Live,
    Peak,
    Largest,
    Blocks,
    Freed,
}

#[derive(Default)]
pub struct AllocationView {
    pub rank: Rank,
    pub offset: usize,
    pub target_only: bool,
    pub selected: Option<usize>,
}

#[derive(Serialize)]
pub struct Site<'a> {
    pub id: usize,
    pub symbol: &'a str,
    pub has_target_frame: Option<bool>,
    pub bytes: u64,
    pub blocks: Option<u64>,
    pub live_bytes: Option<u64>,
    pub live_blocks: Option<u64>,
    pub peak_bytes: Option<u64>,
    pub largest_bytes: Option<u64>,
    pub freed_bytes: Option<u64>,
}

impl Site<'_> {
    pub fn value(&self, rank: Rank) -> u64 {
        match rank {
            Rank::Bytes => Some(self.bytes),
            Rank::Blocks => self.blocks,
            Rank::Live => self.live_bytes,
            Rank::Peak => self.peak_bytes,
            Rank::Largest => self.largest_bytes,
            Rank::Freed => self.freed_bytes,
        }
        .unwrap_or_default()
    }
}

impl Report {
    pub fn basis(&self) -> &'static str {
        if !self.graph.lifetimes.is_empty() || !self.heap_history.is_empty() {
            "allocated"
        } else if self.metrics.iter().any(|(k, _)| k == "Python live") {
            "python_live"
        } else if self.metrics.iter().any(|(k, _)| k == "V8 sampled heap") {
            "v8_sampled"
        } else {
            "recorded"
        }
    }

    pub fn ranks(&self) -> &'static [Rank] {
        use Rank::*;
        if !self.graph.lifetimes.is_empty() {
            &[Bytes, Live, Peak, Largest, Blocks, Freed]
        } else if self.graph.frames.first().is_some_and(|f| f.calls > 0) {
            &[Bytes, Blocks]
        } else {
            &[Bytes]
        }
    }

    pub fn callers(&self, id: usize) -> impl Iterator<Item = &str> {
        std::iter::successors(Some(id), |&i| Some(self.graph.frames[i].parent))
            .take_while(|&i| i != 0)
            .map(|i| self.graph.frames[i].name.as_str())
    }

    pub fn sites(&self, rank: Rank, query: &str) -> Vec<Site<'_>> {
        if self.mode != Mode::Heap {
            return vec![];
        }
        let graph = &self.graph;
        let python = self.basis() == "python_live";
        let query = query.trim().to_lowercase();
        let mut rows = Vec::new();
        for (id, frame) in graph.frames.iter().enumerate().skip(1) {
            let bytes = graph.own(id);
            if bytes == 0 && frame.calls == 0 {
                continue;
            }
            let blocks = (graph.frames[0].calls > 0).then(|| {
                frame.children.iter().fold(frame.calls, |n, &child| {
                    n.saturating_sub(graph.frames[child].calls)
                })
            });
            if bytes == 0 && blocks.unwrap_or_default() == 0 {
                continue;
            }
            if !query.is_empty() && !self.callers(id).any(|s| s.to_lowercase().contains(&query)) {
                continue;
            }
            let stats = graph.lifetimes.get(&id);
            let symbol = stats
                .and_then(|s| s.caller)
                .and_then(|i| graph.frames.get(i))
                .unwrap_or(frame)
                .name
                .as_str();
            rows.push(Site {
                id,
                symbol,
                has_target_frame: stats.map(|s| s.caller.is_some()),
                bytes,
                blocks,
                live_bytes: stats.map(|s| s.live_bytes).or(python.then_some(bytes)),
                live_blocks: stats.map(|s| s.live_blocks).or(blocks.filter(|_| python)),
                peak_bytes: stats.map(|s| s.peak_bytes),
                largest_bytes: stats.map(|s| s.largest_bytes),
                freed_bytes: stats.map(|s| s.freed_bytes),
            });
        }
        rows.sort_unstable_by_key(|r| {
            (
                std::cmp::Reverse(r.value(rank)),
                std::cmp::Reverse(r.bytes),
                r.id,
            )
        });
        rows
    }
}
