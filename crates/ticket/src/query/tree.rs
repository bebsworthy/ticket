//! The matches of a query by parent (`ticket query --tree`).

use std::collections::{HashMap, HashSet};

/// A ticket of the output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub id: String,
    pub depth: usize,
    /// The line it hangs under: its nearest ancestor that is shown.
    pub parent: Option<String>,
    /// False for the ticket of an `under:` term, which is not below itself.
    pub matched: bool,
}

impl Line {
    pub fn flat(id: &str) -> Line {
        Line {
            id: id.to_string(),
            depth: 0,
            parent: None,
            matched: true,
        }
    }
}

/// `matches`, in board order, under each other and under `roots`; siblings
/// keep their order. At most `limit` matches, from the top of the tree.
/// `parents` is every ticket's parent; a match whose parent is not shown
/// hangs under the nearest ancestor that is.
pub fn nest(
    matches: &[String],
    roots: &[String],
    parents: &HashMap<String, String>,
    limit: usize,
) -> Vec<Line> {
    if matches.is_empty() {
        return Vec::new();
    }
    let matched: HashSet<&str> = matches.iter().map(String::as_str).collect();
    let mut shown = matched.clone();
    // The roots that are no match themselves come first.
    let mut order: Vec<&str> = Vec::with_capacity(matches.len());
    order.extend(
        roots
            .iter()
            .map(String::as_str)
            .filter(|id| shown.insert(id)),
    );
    order.extend(matches.iter().map(String::as_str));

    let mut nearest = Nearest {
        parents,
        shown: &shown,
        known: HashMap::new(),
    };
    let edges: Vec<(String, String)> = order
        .iter()
        .filter_map(|id| Some((nearest.of(id)?.to_string(), id.to_string())))
        .collect();
    let hangs: HashMap<&str, &str> = edges
        .iter()
        .map(|(parent, child)| (child.as_str(), parent.as_str()))
        .collect();
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    for (parent, child) in &edges {
        children.entry(parent).or_default().push(child);
    }

    let mut lines: Vec<Line> = Vec::new();
    let mut placed: HashSet<&str> = HashSet::new();
    let mut left = limit;
    // The tops, then what only a cycle of parents holds.
    let tops = order.iter().filter(|id| !hangs.contains_key(**id));
    for top in tops.chain(order.iter()) {
        let mut todo: Vec<(&str, Option<&str>, usize)> = vec![(top, None, 0)];
        while let Some((id, parent, depth)) = todo.pop() {
            if left == 0 || !placed.insert(id) {
                continue;
            }
            let is_match = matched.contains(id);
            left -= usize::from(is_match);
            lines.push(Line {
                id: id.to_string(),
                depth,
                parent: parent.map(str::to_string),
                matched: is_match,
            });
            let below = children.get(id).into_iter().flatten().rev();
            todo.extend(below.map(|child| (*child, Some(id), depth + 1)));
        }
    }
    lines
}

/// Finds the nearest shown ancestor; each ticket on the way is passed once.
struct Nearest<'a> {
    parents: &'a HashMap<String, String>,
    shown: &'a HashSet<&'a str>,
    known: HashMap<&'a str, Option<&'a str>>,
}

impl<'a> Nearest<'a> {
    fn of(&mut self, id: &str) -> Option<&'a str> {
        let mut way: Vec<&'a str> = Vec::new();
        let mut at = self.parents.get(id).map(String::as_str);
        let found = loop {
            match at {
                None => break None,
                Some(ancestor) if self.shown.contains(ancestor) => break Some(ancestor),
                Some(ancestor) => {
                    if let Some(known) = self.known.get(ancestor) {
                        break *known;
                    }
                    // A cycle comes back here and ends.
                    self.known.insert(ancestor, None);
                    way.push(ancestor);
                    at = self.parents.get(ancestor).map(String::as_str);
                }
            }
        };
        for ancestor in way {
            self.known.insert(ancestor, found);
        }
        found.filter(|ancestor| *ancestor != id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(matches: &[&str], roots: &[&str], parents: &[(&str, &str)], limit: usize) -> String {
        let own = |ids: &[&str]| ids.iter().map(ToString::to_string).collect::<Vec<_>>();
        let parents: HashMap<_, _> = parents
            .iter()
            .map(|(parent, child)| (child.to_string(), parent.to_string()))
            .collect();
        nest(&own(matches), &own(roots), &parents, limit)
            .iter()
            .map(|line| {
                let parent = line.parent.as_deref().unwrap_or("-");
                let mark = if line.matched { "" } else { "!" };
                format!("{}{}{mark}<{parent}", line.depth, line.id)
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn matches_hang_under_their_nearest_shown_ancestor() {
        let parents = [("a", "b"), ("b", "c"), ("c", "d"), ("a", "e"), ("x", "y")];
        let all = usize::MAX;
        assert_eq!(
            text(&["d", "e", "a", "y"], &[], &parents, all),
            "0a<- 1d<a 1e<a 0y<-"
        );
        assert_eq!(text(&["d", "c"], &[], &parents, all), "0c<- 1d<c");
        assert_eq!(text(&["d", "e"], &["a"], &parents, all), "0a!<- 1d<a 1e<a");
        // A root below another one.
        assert_eq!(
            text(&["c", "d", "e"], &["b", "a"], &parents, all),
            "0a!<- 1b!<a 2c<b 3d<c 1e<a"
        );
        assert_eq!(
            text(&["d", "e", "y"], &["a"], &parents, 2),
            "0a!<- 1d<a 1e<a"
        );
        assert_eq!(text(&[], &["a"], &parents, all), "");
    }

    #[test]
    fn a_cycle_of_parents_and_a_deep_line_end() {
        let ring = [("a", "b"), ("b", "c"), ("c", "a"), ("c", "d")];
        assert_eq!(
            text(&["a", "b", "d"], &[], &ring, usize::MAX),
            "0a<- 1b<a 2d<b"
        );
        assert_eq!(text(&["d", "a"], &[], &ring, usize::MAX), "0a<- 1d<a");
        assert_eq!(text(&["d"], &[], &ring, usize::MAX), "0d<-");
        let deep: HashMap<String, String> = (0..20_000)
            .map(|at| ((at + 1).to_string(), at.to_string()))
            .collect();
        let ids: Vec<String> = (0..=20_000).rev().map(|at: i32| at.to_string()).collect();
        let lines = nest(&ids, &[], &deep, usize::MAX);
        assert_eq!(lines.last().map(|line| line.depth), Some(20_000));
    }
}
