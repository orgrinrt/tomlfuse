//! The index of what a document defines, in a slice the caller gives: one
//! node per table, key and array item, linked parent to children in the order
//! the text has them, each with the span of its key and of its value.

use crate::key::Key;
use crate::{Error, ErrorKind};

pub(crate) const NONE: u32 = u32::MAX;

/// How a node came to be, which decides what may still extend it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Made on the way to a header further down; one header may define it.
    Implicit,
    /// Defined by its own `[header]`.
    Header,
    /// Made by a dotted key; more dotted keys of the same table extend it.
    Dotted,
    /// A key given a value: a scalar, a static array or an inline table.
    /// Nothing extends it.
    Value,
    /// `[[header]]`; its children are its elements, and a header through it
    /// reaches its last one.
    ArrayOfTables,
    /// One table of an array of tables, or an inline table in a static
    /// array. Keyless.
    Element,
    /// An item of a static array that is not an inline table. Keyless.
    Item,
}

/// One slot of the index [`parse`](crate::parse) keeps of a document.
///
/// The caller makes the slice and fills it with [`Node::EMPTY`];
/// [`nodes_for`](crate::nodes_for) of the text's length is always enough. A
/// node is 36 bytes, and what it holds is the reader's own; a
/// [`Document`](crate::Document) reads it.
#[derive(Clone, Copy, Debug)]
pub struct Node {
    pub(crate) first_child: u32,
    pub(crate) next_sibling: u32,
    pub(crate) last_child: u32,
    pub(crate) key_start: u32,
    pub(crate) key_end: u32,
    pub(crate) value_start: u32,
    pub(crate) value_end: u32,
    pub(crate) hash: u32,
    pub(crate) kind: Kind,
}

impl Node {
    /// An unused slot.
    pub const EMPTY: Node = Node {
        first_child: NONE,
        next_sibling: NONE,
        last_child: NONE,
        key_start: 0,
        key_end: 0,
        value_start: NONE,
        value_end: NONE,
        hash: 0,
        kind: Kind::Value,
    };
}

pub(crate) struct Index<'s, 'n> {
    src: &'s str,
    nodes: &'n mut [Node],
    len: u32,
    root_first: u32,
    root_last: u32,
}

impl<'s, 'n> Index<'s, 'n> {
    pub(crate) fn new(src: &'s str, nodes: &'n mut [Node]) -> Self {
        Self {
            src,
            nodes,
            len: 0,
            root_first: NONE,
            root_last: NONE,
        }
    }

    pub(crate) const fn len(&self) -> u32 {
        self.len
    }

    pub(crate) fn into_nodes(self) -> &'n mut [Node] {
        self.nodes
    }

    pub(crate) fn kind(&self, n: u32) -> Kind {
        self.nodes[n as usize].kind
    }

    pub(crate) fn set_kind(&mut self, n: u32, kind: Kind) {
        self.nodes[n as usize].kind = kind;
    }

    /// The last element of an array of tables.
    pub(crate) fn last_element(&self, n: u32) -> u32 {
        self.nodes[n as usize].last_child
    }

    /// Where the value of `n` starts; a table's starts at its header.
    pub(crate) fn open(&mut self, n: u32, at: usize) {
        self.nodes[n as usize].value_start = at as u32;
        self.nodes[n as usize].value_end = at as u32;
    }

    /// Where the value of `n` ends, so far.
    pub(crate) fn close(&mut self, n: u32, at: usize) {
        self.nodes[n as usize].value_end = at as u32;
    }

    fn first(&self, parent: u32) -> u32 {
        if parent == NONE {
            self.root_first
        } else {
            self.nodes[parent as usize].first_child
        }
    }

    /// The child of `parent` (`NONE` for the root) named `key`.
    pub(crate) fn find(&self, parent: u32, key: &Key<'_>, hash: u32) -> Option<u32> {
        let mut n = self.first(parent);
        while n != NONE {
            let node = &self.nodes[n as usize];
            if node.hash == hash && node.key_end > node.key_start {
                let name = Key::new(&self.src[node.key_start as usize..node.key_end as usize]);
                if name.same_name(key) {
                    return Some(n);
                }
            }
            n = node.next_sibling;
        }
        None
    }

    /// `node` as the last child of `parent` (`NONE` for the root).
    fn append<E>(&mut self, parent: u32, node: Node, at: usize) -> Result<u32, Error<E>> {
        let n = self.len;
        let slot = self.nodes.get_mut(n as usize).ok_or(Error {
            kind: ErrorKind::OutOfNodes,
            at,
        })?;
        *slot = node;
        self.len += 1;
        let last = if parent == NONE {
            self.root_last
        } else {
            self.nodes[parent as usize].last_child
        };
        if last == NONE {
            if parent == NONE {
                self.root_first = n;
            } else {
                self.nodes[parent as usize].first_child = n;
            }
        } else {
            self.nodes[last as usize].next_sibling = n;
        }
        if parent == NONE {
            self.root_last = n;
        } else {
            self.nodes[parent as usize].last_child = n;
        }
        Ok(n)
    }

    /// A new child of `parent` named `key`, where `key` lies in the text.
    pub(crate) fn child<E>(
        &mut self,
        parent: u32,
        key: &Key<'s>,
        hash: u32,
        kind: Kind,
    ) -> Result<u32, Error<E>> {
        let start = key.raw().as_ptr() as usize - self.src.as_ptr() as usize;
        let node = Node {
            key_start: start as u32,
            key_end: (start + key.raw().len()) as u32,
            hash,
            kind,
            ..Node::EMPTY
        };
        self.append(parent, node, start)
    }

    /// A new keyless child of `parent`: an element or an item.
    pub(crate) fn keyless<E>(
        &mut self,
        parent: u32,
        kind: Kind,
        at: usize,
    ) -> Result<u32, Error<E>> {
        let node = Node {
            kind,
            ..Node::EMPTY
        };
        self.append(parent, node, at)
    }
}
