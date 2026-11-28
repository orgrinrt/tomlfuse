//! What a read leaves in the index, read back: every key, table and value of
//! the document, in the order the text has them.

use core::ops::Range;

use crate::index::{Kind, NONE};
use crate::key::Key;
use crate::parser::scalar_at;
use crate::string::{Str, StrKind};
use crate::{Node, Scalar, Version};

/// A document as [`parse`](crate::parse) read it: the text and the filled
/// part of the index, which holds every key, table and value with its span.
///
/// Nothing is copied out of the text: a key, a value's text and a string are
/// spans of it, and a scalar is decoded when it is asked for.
#[derive(Clone, Copy, Debug)]
pub struct Document<'s, 'n> {
    src: &'s str,
    version: Version,
    nodes: &'n [Node],
    root: Option<(usize, usize)>,
}

/// What an entry of a document holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    /// A table: the root, one with a `[header]` or named on the way to one,
    /// one made by dotted keys, or an element of an array of tables.
    Table,
    /// An inline table, `{ ... }`.
    InlineTable,
    /// A static array, `[ ... ]`.
    Array,
    /// An array of tables, made by `[[header]]`; its children are its tables.
    ArrayOfTables,
    /// A string, a number, a boolean or a date and time.
    Scalar,
}

/// One key, table, element or array item of a [`Document`], or its root.
#[derive(Clone, Copy, Debug)]
pub struct Entry<'s, 'n> {
    doc: Document<'s, 'n>,
    /// The node, or `NONE` for the root.
    n: u32,
}

/// The children of an [`Entry`], in the order the text has them.
#[derive(Clone, Debug)]
pub struct Children<'s, 'n> {
    doc: Document<'s, 'n>,
    next: u32,
}

impl<'s, 'n> Document<'s, 'n> {
    pub(crate) const fn new(
        src: &'s str,
        version: Version,
        nodes: &'n [Node],
        root: Option<(usize, usize)>,
    ) -> Self {
        Self {
            src,
            version,
            nodes,
            root,
        }
    }

    /// The text the document was read from.
    pub const fn text(&self) -> &'s str {
        self.src
    }

    /// How many nodes of the index the document fills.
    pub const fn used(&self) -> usize {
        self.nodes.len()
    }

    /// The root table.
    pub const fn root(&self) -> Entry<'s, 'n> {
        Entry {
            doc: *self,
            n: NONE,
        }
    }

    fn node(&self, n: u32) -> &'n Node {
        &self.nodes[n as usize]
    }
}

impl<'s, 'n> Entry<'s, 'n> {
    /// The document this entry is of.
    pub const fn document(&self) -> Document<'s, 'n> {
        self.doc
    }

    fn node(&self) -> Option<&'n Node> {
        (self.n != NONE).then(|| self.doc.node(self.n))
    }

    /// Its key, the last key of the path that named it; `None` for the root,
    /// an element of an array of tables and an item of an array.
    pub fn key(&self) -> Option<Key<'s>> {
        self.key_span().map(|r| Key::new(&self.doc.src[r]))
    }

    /// The span of its key in the text, as [`Entry::key`] has it.
    pub fn key_span(&self) -> Option<Range<usize>> {
        let node = self.node()?;
        (node.key_end > node.key_start).then_some(node.key_start as usize..node.key_end as usize)
    }

    /// The span of its value in the text. A key's is the value after its
    /// `=`; an item's, the item; a table's, from its header to the end of its
    /// last pair, and the root's from its first pair to its last. A table
    /// named only on the way to another, a table made by dotted keys, an
    /// array of tables, and a root with no pairs have none.
    pub fn value_span(&self) -> Option<Range<usize>> {
        let Some(node) = self.node() else {
            return self.doc.root.map(|(a, b)| a..b);
        };
        (node.value_start != NONE).then_some(node.value_start as usize..node.value_end as usize)
    }

    /// The text of its value, as [`Entry::value_span`] has it.
    pub fn value_text(&self) -> Option<&'s str> {
        self.value_span().map(|r| &self.doc.src[r])
    }

    /// What it holds.
    pub fn holds(&self) -> Holds {
        let Some(node) = self.node() else {
            return Holds::Table;
        };
        match node.kind {
            Kind::Implicit | Kind::Header | Kind::Dotted => Holds::Table,
            Kind::ArrayOfTables => Holds::ArrayOfTables,
            Kind::Element | Kind::Value | Kind::Item => {
                match self.value_text().map(str::as_bytes) {
                    Some([b'{', ..]) => Holds::InlineTable,
                    Some([b'[', ..]) if node.kind != Kind::Element => Holds::Array,
                    _ if node.kind == Kind::Element => Holds::Table,
                    _ => Holds::Scalar,
                }
            },
        }
    }

    /// Its value, decoded, where it holds a scalar.
    pub fn scalar(&self) -> Option<Scalar<'s>> {
        if self.holds() != Holds::Scalar {
            return None;
        }
        let start = self.value_span()?.start;
        scalar_at::<core::convert::Infallible>(self.doc.src, start, self.doc.version)
            .ok()
            .map(|(s, _)| s)
    }

    /// Its keys, elements or items, in the order the text has them.
    pub fn children(&self) -> Children<'s, 'n> {
        let next = match self.node() {
            Some(node) => node.first_child,
            // The first node a read makes is always a key or a header of the
            // root.
            None if self.doc.nodes.is_empty() => NONE,
            None => 0,
        };
        Children {
            doc: self.doc,
            next,
        }
    }

    /// The child named `name`, compared as decoded, so `"a b" = 1` is the
    /// child `a b`.
    pub fn child(&self, name: &str) -> Option<Entry<'s, 'n>> {
        let wanted = Str::new(name, StrKind::Literal);
        self.children()
            .find(|c| c.key().is_some_and(|k| k.name().eq_decoded(&wanted)))
    }
}

impl<'s, 'n> Iterator for Children<'s, 'n> {
    type Item = Entry<'s, 'n>;

    fn next(&mut self) -> Option<Entry<'s, 'n>> {
        if self.next == NONE {
            return None;
        }
        let n = self.next;
        self.next = self.doc.node(n).next_sibling;
        Some(Entry {
            doc: self.doc,
            n,
        })
    }
}
