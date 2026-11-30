//! The keys of one table as a balanced search tree over the index's own
//! nodes, so finding a key, and with it every duplicate check, takes a number
//! of comparisons logarithmic in the table's size whatever the keys are.
//!
//! It is an AA tree (Andersson, "Balanced search trees made simple", 1993),
//! ordered by the key's hash and then by its decoded name. The order is total
//! over distinct names, so keys whose hashes collide cost a comparison of
//! their names and no more. Its height is at most `2 log2(n + 1)`, so the
//! insertion's recursion is at most 64 frames deep for any index a 32-bit
//! offset can address.

use core::cmp::Ordering;

use crate::index::NONE;
use crate::key::Key;
use crate::string::Str;
use crate::Node;

/// What a tree reads of the index: the text its keys lie in, and its nodes.
pub(crate) struct Keys<'a, 's> {
    pub(crate) src:   &'s str,
    pub(crate) nodes: &'a [Node],
}

fn key_of<'s>(src: &'s str, node: &Node) -> Key<'s> {
    Key::new(&src[node.key_start as usize .. node.key_end as usize])
}

/// Where a name falls against node `n`: by hash, then by the decoded name,
/// with `raw`, the name as written where it is in the text, settling an
/// equal spelling without decoding.
fn order(src: &str, nodes: &[Node], hash: u32, name: Str<'_>, raw: &str, n: u32) -> Ordering {
    let node = &nodes[n as usize];
    // The fault takes two names with one hash for one name, so a pair that
    // collides is refused as a duplicate.
    #[cfg(tomlfuse_parse_fault = "hash_tie")]
    let _ = (src, &name, raw);
    #[cfg(tomlfuse_parse_fault = "hash_tie")]
    return hash.cmp(&node.hash);
    #[cfg(not(tomlfuse_parse_fault = "hash_tie"))]
    hash.cmp(&node.hash).then_with(|| {
        let other = key_of(src, node);
        if raw == other.raw() {
            Ordering::Equal
        } else {
            name.chars().cmp(other.name().chars())
        }
    })
}

impl Keys<'_, '_> {
    /// The node of the tree rooted at `root` named `key`, and how many
    /// comparisons finding it took.
    pub(crate) fn find(
        &self,
        root: u32,
        name: Str<'_>,
        raw: &str,
        hash: u32,
    ) -> (Option<u32>, u32) {
        let (mut t, mut steps) = (root, 0);
        while t != NONE {
            steps += 1;
            t = match order(self.src, self.nodes, hash, name, raw, t) {
                Ordering::Less => self.nodes[t as usize].left,
                Ordering::Greater => self.nodes[t as usize].right,
                Ordering::Equal => return (Some(t), steps),
            };
        }
        (None, steps)
    }
}

/// Puts node `n`, whose key the tree does not hold, into the tree rooted at
/// `t`, and gives the new root and the comparisons it took.
pub(crate) fn insert(src: &str, nodes: &mut [Node], t: u32, n: u32) -> (u32, u32) {
    if t == NONE {
        nodes[n as usize].level = 1;
        return (n, 0);
    }
    let node = nodes[n as usize];
    let key = key_of(src, &node);
    let (t, steps) = if order(src, nodes, node.hash, key.name(), key.raw(), t) == Ordering::Less {
        let (l, s) = insert(src, nodes, nodes[t as usize].left, n);
        nodes[t as usize].left = l;
        (t, s)
    } else {
        let (r, s) = insert(src, nodes, nodes[t as usize].right, n);
        nodes[t as usize].right = r;
        (t, s)
    };
    let t = skew(nodes, t);
    (split(nodes, t), steps + 1)
}

/// A left child on the same level becomes the parent.
fn skew(nodes: &mut [Node], t: u32) -> u32 {
    let l = nodes[t as usize].left;
    if l == NONE || nodes[l as usize].level != nodes[t as usize].level {
        return t;
    }
    nodes[t as usize].left = nodes[l as usize].right;
    nodes[l as usize].right = t;
    l
}

/// Two right children on the same level lift the middle one a level.
fn split(nodes: &mut [Node], t: u32) -> u32 {
    let r = nodes[t as usize].right;
    if r == NONE {
        return t;
    }
    let rr = nodes[r as usize].right;
    if rr == NONE || nodes[rr as usize].level != nodes[t as usize].level {
        return t;
    }
    nodes[t as usize].right = nodes[r as usize].left;
    nodes[r as usize].left = t;
    nodes[r as usize].level += 1;
    r
}
