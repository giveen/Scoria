//! Source ChatList.tree ordering and bounded fork indentation, without recursion.
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug)]
pub struct Node<'a> {
    pub id: &'a str,
    pub parent: Option<&'a str>,
    pub updated: i64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Row {
    pub index: usize,
    pub depth: usize,
}
#[derive(Clone, Copy, Debug)]
pub struct Group<'a> {
    pub pinned: bool,
    pub routine: bool,
    pub home: bool,
    pub folder: &'a str,
}
/// Only rows passed to the same original tree call may share ancestry.
pub fn same_group(left: Group<'_>, right: Group<'_>, plain: bool, case_insensitive: bool) -> bool {
    if left.pinned || right.pinned {
        return left.pinned && right.pinned;
    }
    if plain {
        return !left.routine && !right.routine;
    }
    if left.home || right.home {
        return left.home && right.home && !left.routine && !right.routine;
    }
    if case_insensitive {
        left.folder.to_lowercase() == right.folder.to_lowercase()
    } else {
        left.folder == right.folder
    }
}
const FORK_STEPS: usize = 2;

fn parent<'a>(node: &Node<'a>, ids: &HashSet<&str>) -> Option<&'a str> {
    node.parent
        .filter(|id| !id.is_empty() && *id != node.id && ids.contains(id))
}

fn latest<'a>(
    start: usize,
    nodes: &[Node<'a>],
    kids: &HashMap<&'a str, Vec<usize>>,
    cache: &mut HashMap<&'a str, i64>,
) -> i64 {
    if let Some(value) = cache.get(nodes[start].id) {
        return *value;
    }
    struct Frame {
        index: usize,
        next: usize,
        value: i64,
    }
    cache.insert(nodes[start].id, nodes[start].updated);
    let mut stack = vec![Frame {
        index: start,
        next: 0,
        value: nodes[start].updated,
    }];
    while let Some(frame) = stack.last_mut() {
        let children = kids
            .get(nodes[frame.index].id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        if let Some(&child) = children.get(frame.next) {
            frame.next += 1;
            if let Some(value) = cache.get(nodes[child].id) {
                frame.value = frame.value.max(*value);
            } else {
                cache.insert(nodes[child].id, nodes[child].updated);
                stack.push(Frame {
                    index: child,
                    next: 0,
                    value: nodes[child].updated,
                });
            }
        } else {
            let frame = stack.pop().unwrap();
            cache.insert(nodes[frame.index].id, frame.value);
            if let Some(parent) = stack.last_mut() {
                parent.value = parent.value.max(frame.value);
            }
        }
    }
    cache[nodes[start].id]
}
fn order<'a>(
    items: &mut [usize],
    nodes: &[Node<'a>],
    kids: &HashMap<&'a str, Vec<usize>>,
    cache: &mut HashMap<&'a str, i64>,
) {
    items.sort_by(|&a, &b| {
        let newest_b = latest(b, nodes, kids, cache);
        let newest_a = latest(a, nodes, kids, cache);
        newest_b
            .cmp(&newest_a)
            .then_with(|| nodes[b].updated.cmp(&nodes[a].updated))
    });
}
fn walk<'a>(
    start: usize,
    nodes: &[Node<'a>],
    kids: &HashMap<&'a str, Vec<usize>>,
    cache: &mut HashMap<&'a str, i64>,
    placed: &mut HashSet<&'a str>,
    out: &mut Vec<Row>,
) {
    let mut stack = vec![(start, 0usize)];
    while let Some((index, depth)) = stack.pop() {
        if !placed.insert(nodes[index].id) {
            continue;
        }
        out.push(Row {
            index,
            depth: depth.min(FORK_STEPS),
        });
        let mut children = kids.get(nodes[index].id).cloned().unwrap_or_default();
        order(&mut children, nodes, kids, cache);
        stack.extend(
            children
                .into_iter()
                .rev()
                .map(|child| (child, depth.saturating_add(1))),
        );
    }
}
pub fn tree(nodes: &[Node<'_>]) -> Vec<Row> {
    let ids: HashSet<_> = nodes.iter().map(|node| node.id).collect();
    let mut kids: HashMap<_, Vec<usize>> = HashMap::new();
    for (index, node) in nodes.iter().enumerate() {
        if let Some(id) = parent(node, &ids) {
            kids.entry(id).or_default().push(index);
        }
    }
    let mut cache = HashMap::new();
    let mut placed = HashSet::new();
    let mut out = Vec::with_capacity(nodes.len());
    let mut roots: Vec<_> = nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| parent(node, &ids).is_none())
        .map(|(index, _)| index)
        .collect();
    order(&mut roots, nodes, &kids, &mut cache);
    for root in roots {
        walk(root, nodes, &kids, &mut cache, &mut placed, &mut out);
    }
    let mut rest: Vec<_> = (0..nodes.len()).collect();
    order(&mut rest, nodes, &kids, &mut cache);
    for index in rest {
        walk(index, nodes, &kids, &mut cache, &mut placed, &mut out);
    }
    out
}
