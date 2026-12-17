//! Lock changes select the reverse dependency closure in both resolutions.
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
struct Lock {
    version: u32,
    package: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    name: String,
    version: String,
    source: Option<String>,
    #[serde(default)]
    dependencies: Vec<String>,
}
#[derive(Default)]
pub(crate) struct Graph {
    roots: BTreeMap<String, Vec<usize>>,
    edges: Vec<Vec<usize>>,
    rows: Vec<String>,
}

pub(crate) fn graph(text: &str) -> Option<Graph> {
    let lock = toml::from_str::<Lock>(text).ok().filter(|lock| matches!(lock.version, 3 | 4))?;
    let mut rows = BTreeMap::new();
    for row in lock.package {
        let source = row.source.as_ref().map_or(String::new(), |s| format!(" ({s})"));
        let key = format!("{} {}{source}", row.name, row.version);
        if rows.insert(key, row).is_some() {
            return None;
        }
    }
    // Sorted indices preserve the receipt order for both packages and dependencies.
    let keys: Vec<_> = rows.keys().map(String::as_str).collect();
    // A lock reference may stop at any space, provided it identifies one row.
    let mut references = BTreeMap::new();
    for (index, &key) in keys.iter().enumerate() {
        for end in key.match_indices(' ').map(|(end, _)| end).chain([key.len()]) {
            references.entry(&key[..end]).and_modify(|slot| *slot = None).or_insert(Some(index));
        }
    }
    let mut graph = Graph::default();
    for (index, (key, row)) in rows.iter().enumerate() {
        graph.roots.entry(row.name.clone()).or_default().push(index);
        let mut edges = BTreeSet::new();
        for name in &row.dependencies {
            edges.insert(references.get(name.as_str()).copied().flatten()?);
        }
        let dependencies: BTreeSet<_> = edges.iter().map(|&i| keys[i]).collect();
        graph.rows.push(format!("{:?}", (key, dependencies)));
        graph.edges.push(edges.into_iter().collect());
    }
    Some(graph)
}

pub(crate) fn projection(text: &str, names: &BTreeSet<&str>) -> Option<String> {
    project(&graph(text)?, names)
}

pub(crate) fn project(graph: &Graph, names: &BTreeSet<&str>) -> Option<String> {
    let mut selected = vec![None; graph.rows.len()];
    let mut pending = Vec::new();
    for roots in names.iter().filter_map(|name| graph.roots.get(*name)) {
        pending.extend_from_slice(roots);
    }
    while let Some(index) = pending.pop() {
        if selected[index].is_none() {
            selected[index] = Some(graph.rows[index].as_str());
            pending.extend_from_slice(&graph.edges[index]);
        }
    }
    let rows: Vec<_> = selected.into_iter().flatten().collect();
    Some(format!("[{}]", rows.join(", ")))
}
