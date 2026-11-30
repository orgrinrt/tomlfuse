//! What a read leaves in the index, read back: every key, table and value of
//! the document, in the order the text has them.

use core::ops::Range;

use murre_core::Text;
use notko::Outcome;

use crate::index::{Kind, Root, NONE};
use crate::key::{hash_name, Key, KeyPath};
use crate::lex::Lexer;
use crate::parser::scalar;
use crate::string::{Str, StrKind};
use crate::tree::Keys;
use crate::{Node, Scalar, Version};

/// A document as [`parse`](crate::parse) read it: the text and the filled
/// part of the index, which holds every key, table and value with its span.
///
/// Nothing is copied out of the text: a key, a value's text and a string are
/// spans of it, and a scalar is decoded when it is asked for.
#[derive(Clone, Copy, Debug)]
pub struct Document<'s, 'n> {
    src:     &'s str,
    version: Version,
    nodes:   &'n [Node],
    span:    Option<(usize, usize)>,
    root:    Root,
    steps:   u64,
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
    n:   u32,
}

/// The children of an [`Entry`], in the order the text has them.
#[derive(Clone, Debug)]
pub struct Children<'s, 'n> {
    doc:  Document<'s, 'n>,
    next: u32,
}

impl<'s, 'n> Document<'s, 'n> {
    pub(crate) const fn new(
        src: &'s str,
        version: Version,
        nodes: &'n [Node],
        span: Option<(usize, usize)>,
        root: Root,
        steps: u64,
    ) -> Self {
        Self {
            src,
            version,
            nodes,
            span,
            root,
            steps,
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

    /// A hook for this crate's own tests and no part of its API: it may
    /// change or go in any release.
    ///
    /// It counts the comparisons of one key with another the read made,
    /// finding and placing every key: each is the two hashes and, where they
    /// tie, the two names. Each table keeps its keys in a balanced search
    /// tree, so a table of `n` keys costs at most about `2 log2(n + 1)` of
    /// them per key whatever the keys are. What one comparison reads of two
    /// tied names is not counted; it is bounded by the shorter name.
    #[doc(hidden)]
    pub const fn test_hook_key_comparisons(&self) -> u64 {
        self.steps
    }

    /// The root table.
    pub const fn root(&self) -> Entry<'s, 'n> {
        Entry {
            doc: *self,
            n:   NONE,
        }
    }

    /// The entry a path of names leads to from the root, each name compared
    /// as decoded, so a name holding a dot is one segment: `["a.b", "c"]` is
    /// `"a.b".c`.
    pub fn get<'p>(&self, path: impl IntoIterator<Item = &'p str>) -> Option<Entry<'s, 'n>> {
        self.root().get(path)
    }

    /// The entry a dotted key leads to from the root, each key compared as
    /// decoded, so a quoted key holding a dot is one segment: `"a.b".c`.
    pub fn lookup(&self, path: KeyPath<'_>) -> Option<Entry<'s, 'n>> {
        self.root().lookup(path)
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
        (node.key_end > node.key_start).then_some(node.key_start as usize .. node.key_end as usize)
    }

    /// The span of its value in the text. A key's is the value after its
    /// `=`; an item's, the item; a table's, from its header to the end of its
    /// last pair, and the root's from its first pair to its last. A table
    /// named only on the way to another, a table made by dotted keys, an
    /// array of tables, and a root with no pairs have none.
    pub fn value_span(&self) -> Option<Range<usize>> {
        let Some(node) = self.node() else {
            return self.doc.span.map(|(a, b)| a .. b);
        };
        (node.value_start != NONE).then_some(node.value_start as usize .. node.value_end as usize)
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
        // The value read again from where it starts, by the same token stage
        // that read it first.
        let Outcome::Ok(rest) = Text::new(&self.doc.src[self.value_span()?.start ..]) else {
            return None;
        };
        scalar::<core::convert::Infallible>(&mut Lexer::new(rest, self.doc.version)).ok()
    }

    /// Its keys, elements or items, in the order the text has them.
    pub fn children(&self) -> Children<'s, 'n> {
        let next = match self.node() {
            Some(node) => node.first_child,
            None => self.doc.root.first,
        };
        Children {
            doc: self.doc,
            next,
        }
    }

    /// The child named `name`, compared as decoded, so `"a b" = 1` is the
    /// child `a b`. Found through the table's search tree, in a number of
    /// comparisons logarithmic in its keys.
    pub fn child(&self, name: &str) -> Option<Entry<'s, 'n>> {
        let wanted = Str::new(name, StrKind::Literal);
        // No key in the text is written as nothing, so an empty spelling
        // never settles a comparison and every one goes by the decoded name.
        self.named(wanted, "", hash_name(wanted))
    }

    /// The child the key `key` names, compared as decoded; its spelling
    /// settles a comparison with a key spelled the same in the text.
    fn child_by_key(&self, key: &Key<'_>) -> Option<Entry<'s, 'n>> {
        self.named(key.name(), key.raw(), key.hash())
    }

    /// The child of decoded name `name`, spelled `raw`, through the table's
    /// search tree.
    fn named(&self, name: Str<'_>, raw: &str, hash: u32) -> Option<Entry<'s, 'n>> {
        let tree = match self.node() {
            Some(node) => node.tree,
            None => self.doc.root.tree,
        };
        let keys = Keys {
            src:   self.doc.src,
            nodes: self.doc.nodes,
        };
        let (found, _) = keys.find(tree, name, raw, hash);
        found.map(|n| {
            Entry {
                doc: self.doc,
                n,
            }
        })
    }

    /// The entry a path of names leads to from this one, each name compared
    /// as decoded.
    pub fn get<'p>(&self, path: impl IntoIterator<Item = &'p str>) -> Option<Entry<'s, 'n>> {
        path.into_iter().try_fold(*self, |e, name| e.child(name))
    }

    /// The entry a dotted key leads to from this one, each key compared as
    /// decoded: `t."u v"` is the child `u v` of the child `t`.
    pub fn lookup(&self, path: KeyPath<'_>) -> Option<Entry<'s, 'n>> {
        path.keys().try_fold(*self, |e, key| e.child_by_key(&key))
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
