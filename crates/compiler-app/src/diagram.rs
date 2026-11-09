//! Deterministic layouts derived only from the replayed visual state.
use compiler_core::trace::*;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
};

#[derive(Clone, Debug)]
pub struct GraphNode {
    pub item: Arc<VisualItem>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub rows: Vec<Arc<VisualItem>>,
}
#[derive(Clone, Debug)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub label: String,
}
#[derive(Clone, Debug, Default)]
pub struct Diagram {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<Edge>,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DetailMode {
    #[default]
    Main,
    Alternate,
}

impl Diagram {
    pub fn build(state: &VisualState, phase: Phase, mode: DetailMode) -> Self {
        let items: Vec<_> = state
            .items
            .values()
            .filter(|v| v.phase == phase)
            .cloned()
            .collect();
        let mut diagram = match phase {
            Phase::Lexing => Self::grid(items, 112., 54., 6),
            Phase::Parsing => Self::tree(
                items
                    .into_iter()
                    .filter(|v| v.kind == ItemKind::Ast)
                    .collect(),
                false,
            ),
            Phase::Semantic => {
                if mode == DetailMode::Main {
                    Self::tree(
                        items
                            .into_iter()
                            .filter(|v| matches!(v.kind, ItemKind::Scope | ItemKind::Symbol))
                            .collect(),
                        true,
                    )
                } else {
                    Self::tree(
                        items
                            .into_iter()
                            .filter(|v| v.kind == ItemKind::Ast)
                            .collect(),
                        false,
                    )
                }
            }
            Phase::Ir | Phase::Optimization => Self::cfg(items, true),
            Phase::Codegen => {
                if mode == DetailMode::Alternate {
                    Self::grid(
                        items
                            .into_iter()
                            .filter(|v| v.kind == ItemKind::StackSlot)
                            .collect(),
                        244.,
                        58.,
                        2,
                    )
                } else {
                    Self::assembly(items, state, true)
                }
            }
            Phase::Native => Self::grid(items, 300., 80., 1),
        };
        for node in &diagram.nodes {
            diagram.width = diagram.width.max(node.x + node.width + 40.);
            diagram.height = diagram.height.max(node.y + node.height + 40.);
        }
        diagram
    }
    pub fn build_rust(state: &VisualState, phase: Phase) -> Self {
        let items = state
            .items
            .values()
            .filter(|item| item.phase == phase)
            .cloned()
            .collect();
        let mut graph = match phase {
            Phase::Lexing => Self::grid(items, 136., 54., 5),
            Phase::Parsing | Phase::Semantic => Self::tree(items, false),
            Phase::Ir | Phase::Optimization => Self::cfg(items, false),
            Phase::Codegen => Self::assembly(items, state, false),
            Phase::Native => Self::grid(items, 340., 100., 1),
        };
        for node in &graph.nodes {
            graph.width = graph.width.max(node.x + node.width + 40.);
            graph.height = graph.height.max(node.y + node.height + 40.);
        }
        graph
    }
    fn grid(items: Vec<Arc<VisualItem>>, width: f32, height: f32, columns: usize) -> Self {
        Self {
            nodes: items
                .into_iter()
                .enumerate()
                .map(|(i, item)| GraphNode {
                    item,
                    x: 32. + (i % columns) as f32 * (width + 16.),
                    y: 32. + (i / columns) as f32 * (height + 16.),
                    width,
                    height,
                    rows: vec![],
                })
                .collect(),
            ..Self::default()
        }
    }
    fn tree(items: Vec<Arc<VisualItem>>, by_parent: bool) -> Self {
        let lookup: BTreeMap<_, _> = items.iter().map(|v| (v.id, v.clone())).collect();
        let mut children: BTreeMap<ArtifactId, Vec<ArtifactId>> = BTreeMap::new();
        let mut child_ids = BTreeSet::new();
        for item in &items {
            if by_parent {
                if let Some(parent) = item.parent.filter(|v| lookup.contains_key(v)) {
                    children.entry(parent).or_default().push(item.id);
                    child_ids.insert(item.id);
                }
            } else {
                for child in item.links.iter().filter(|id| lookup.contains_key(id)) {
                    children.entry(item.id).or_default().push(*child);
                    child_ids.insert(*child);
                }
            }
        }
        let roots: Vec<_> = items
            .iter()
            .filter(|v| !child_ids.contains(&v.id))
            .map(|v| v.id)
            .collect();
        let mut result = Self::default();
        let mut next_x = 32.;
        let mut index = BTreeMap::new();
        fn visit(
            id: ArtifactId,
            depth: usize,
            lookup: &BTreeMap<ArtifactId, Arc<VisualItem>>,
            children: &BTreeMap<ArtifactId, Vec<ArtifactId>>,
            result: &mut Diagram,
            next_x: &mut f32,
            index: &mut BTreeMap<ArtifactId, usize>,
        ) -> f32 {
            if let Some(i) = index.get(&id) {
                return result.nodes[*i].x;
            }
            let mut child_positions = vec![];
            if let Some(kids) = children.get(&id) {
                for child in kids {
                    child_positions.push(visit(
                        *child,
                        depth + 1,
                        lookup,
                        children,
                        result,
                        next_x,
                        index,
                    ));
                }
            }
            let x = if child_positions.is_empty() {
                let value = *next_x;
                *next_x += 156.;
                value
            } else {
                (child_positions[0] + child_positions[child_positions.len() - 1]) * 0.5
            };
            let i = result.nodes.len();
            result.nodes.push(GraphNode {
                item: lookup[&id].clone(),
                x,
                y: 32. + depth as f32 * 82.,
                width: 136.,
                height: 54.,
                rows: vec![],
            });
            index.insert(id, i);
            x
        }
        for id in roots {
            visit(
                id,
                0,
                &lookup,
                &children,
                &mut result,
                &mut next_x,
                &mut index,
            );
            next_x += 24.;
        }
        for (parent, kids) in children {
            for child in kids {
                if let (Some(from), Some(to)) = (index.get(&parent), index.get(&child)) {
                    result.edges.push(Edge {
                        from: *from,
                        to: *to,
                        label: String::new(),
                    });
                }
            }
        }
        result
    }
    fn cfg(items: Vec<Arc<VisualItem>>, boolean_edges: bool) -> Self {
        let blocks: Vec<_> = items
            .iter()
            .filter(|v| v.kind == ItemKind::Block)
            .cloned()
            .collect();
        let lookup: BTreeMap<_, _> = blocks.iter().map(|v| (v.id, v.clone())).collect();
        let mut levels = BTreeMap::new();
        let mut queue = VecDeque::new();
        if let Some(first) = blocks.first() {
            queue.push_back((first.id, 0usize));
        }
        while let Some((id, depth)) = queue.pop_front() {
            if levels.contains_key(&id) {
                continue;
            }
            levels.insert(id, depth);
            if let Some(item) = lookup.get(&id) {
                for child in item.links.iter().filter(|id| lookup.contains_key(id)) {
                    queue.push_back((*child, depth + 1));
                }
            }
        }
        let max_level = levels.values().copied().max().unwrap_or(0);
        for block in &blocks {
            levels.entry(block.id).or_insert(max_level + 1);
        }
        let mut layers: BTreeMap<usize, Vec<Arc<VisualItem>>> = BTreeMap::new();
        for block in blocks {
            layers.entry(levels[&block.id]).or_default().push(block);
        }
        let mut result = Self::default();
        let mut index = BTreeMap::new();
        let mut y = 32.;
        for layer in layers.values() {
            let mut max_height = 0f32;
            for (column, block) in layer.iter().enumerate() {
                let rows = items
                    .iter()
                    .filter(|v| v.parent == Some(block.id))
                    .cloned()
                    .collect::<Vec<_>>();
                let height = 78. + rows.len() as f32 * 24.;
                max_height = max_height.max(height);
                index.insert(block.id, result.nodes.len());
                result.nodes.push(GraphNode {
                    item: block.clone(),
                    x: 32. + column as f32 * 346.,
                    y,
                    width: 310.,
                    height,
                    rows,
                });
            }
            y += max_height + 70.;
        }
        for node in &result.nodes {
            for (i, target) in node.item.links.iter().enumerate() {
                if let Some(to) = index.get(target) {
                    result.edges.push(Edge {
                        from: index[&node.item.id],
                        to: *to,
                        label: if boolean_edges && node.item.links.len() == 2 {
                            if i == 0 {
                                "true".into()
                            } else {
                                "false".into()
                            }
                        } else {
                            String::new()
                        },
                    });
                }
            }
        }
        result
    }
    fn assembly(items: Vec<Arc<VisualItem>>, state: &VisualState, connect_groups: bool) -> Self {
        let instructions: Vec<_> = items
            .into_iter()
            .filter(|v| v.kind == ItemKind::Assembly)
            .collect();
        let mut groups: Vec<(Option<ArtifactId>, Vec<Arc<VisualItem>>)> = vec![];
        for item in instructions {
            let origin = item.links.first().copied();
            if groups.last().is_some_and(|g| g.0 == origin) {
                groups
                    .last_mut()
                    .expect("assembly group exists")
                    .1
                    .push(item);
            } else {
                groups.push((origin, vec![item]));
            }
        }
        let mut result = Self::default();
        let mut y = 32.;
        for (origin, rows) in groups {
            let item = if let Some(item) = origin.and_then(|id| state.items.get(&id)) {
                item.clone()
            } else {
                let mut generated = rows[0].as_ref().clone();
                generated.label = "Function frame / control flow".into();
                Arc::new(generated)
            };
            let height = 50. + rows.len() as f32 * 24.;
            let index = result.nodes.len();
            result.nodes.push(GraphNode {
                item,
                x: 40.,
                y,
                width: 400.,
                height,
                rows,
            });
            if connect_groups && index > 0 {
                result.edges.push(Edge {
                    from: index - 1,
                    to: index,
                    label: String::new(),
                });
            }
            y += height + 40.;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn graphs_cover_replayed_artifacts() {
        let report = compiler_core::compile(compiler_core::FACTORIAL, &Default::default());
        for phase in Phase::ALL {
            if let Some(cursor) = report.trace.last_in(phase) {
                let state = report.trace.state_at(cursor);
                let diagram = Diagram::build(&state, phase, DetailMode::Main);
                assert!(!diagram.nodes.is_empty(), "{phase:?}");
                for edge in &diagram.edges {
                    assert!(edge.from < diagram.nodes.len() && edge.to < diagram.nodes.len());
                }
                for node in &diagram.nodes {
                    assert!(node.x >= 0. && node.y >= 0. && node.height > 0.);
                }
            }
        }
    }
}
