# `tomlfuse-parse`

[![Crates.io](https://img.shields.io/crates/v/tomlfuse-parse)](https://crates.io/crates/tomlfuse-parse) [![docs.rs](https://img.shields.io/docsrs/tomlfuse-parse)](https://docs.rs/tomlfuse-parse)

> A TOML 1.0 and 1.1 reader with no std and no allocator, giving events and a document over the caller's own text.

It reads one document from bytes you hold, tells a [`Visitor`] what it says in the order it says it, and leaves the whole document in an index you lend it, so the [`Document`] it gives back can be asked things afterwards too. It passes every valid and invalid case of the official toml-test suite for both TOML 1.0.0 and 1.1.0, as version 2.14.1 of the `toml-test-data` crate carries them. The text is read into tokens of [`murre-core`](https://github.com/orgrinrt/murre)'s vocabulary, the same tokens, spans and trivia murre's other readers use, and the index is taken through [`notko`](https://crates.io/crates/notko)'s [`Lend`] contract. murre-core builds on a pinned nightly, so this crate does too.

## Status

This is a release candidate of the first version, so the api may still move a bit before it settles.

## Usage

```bash
cargo add tomlfuse-parse
```

```rust
use core::convert::Infallible;
use tomlfuse_parse::{nodes_for, parse, KeyPath, Node, Options, Scalar, Version, Visitor};

const TEXT: &[u8] = b"name = \"tomlfuse\"\nport = 8080\n";

#[derive(Default)]
struct Port {
    at_port: bool,
    port: Option<i64>,
}

impl<'s> Visitor<'s> for Port {
    type Error = Infallible;

    fn key(&mut self, path: KeyPath<'s>) -> Result<(), Infallible> {
        self.at_port = path.raw() == "port";
        Ok(())
    }

    fn scalar(&mut self, value: Scalar<'s>) -> Result<(), Infallible> {
        if let (true, Scalar::Integer(n)) = (self.at_port, value) {
            self.port = Some(n);
        }
        Ok(())
    }
}

let mut nodes = [Node::EMPTY; nodes_for(TEXT.len())];
let mut port = Port::default();
parse(TEXT, Options::new(Version::V1_1_0), &mut nodes, &mut port).unwrap();
assert_eq!(port.port, Some(8080));
```

What would need a heap elsewhere lives in the [`Node`]s you lend it, an array, a slice or any storage of yours that implements [`Lend`]. [`nodes_for`] of the text's length is always enough and most documents use far less of it, though a node is 48 bytes and `nodes_for` gives one for every two bytes of text, so the lend it sizes comes to about 24 times the text. A lend that runs short stops the read with [`ErrorKind::Exhausted`] instead of a wrong answer, and `Document::used` tells how much a read actually filled, for sizing the next one closer. Every event method does nothing by default, and `()` is a visitor too, for when only the [`Document`] is wanted.

Keys and strings come out as spans of your text and get decoded only when asked, through [`Str`], while numbers and dates come out decoded already. From the document's `root`, an [`Entry`] is found by name with `child` and `get`, or by a dotted key written the way TOML writes one with `lookup`, and each one carries the spans of its key and value, so an edit can go straight to the text it changes. Nesting is read without recursion, so a read takes the same stack at any depth, and lookups and the duplicate checks stay logarithmic in a table's size whatever its keys are.

[`Visitor`]: https://docs.rs/tomlfuse-parse/latest/tomlfuse_parse/trait.Visitor.html
[`Node`]: https://docs.rs/tomlfuse-parse/latest/tomlfuse_parse/struct.Node.html
[`nodes_for`]: https://docs.rs/tomlfuse-parse/latest/tomlfuse_parse/fn.nodes_for.html
[`ErrorKind::Exhausted`]: https://docs.rs/tomlfuse-parse/latest/tomlfuse_parse/enum.ErrorKind.html#variant.Exhausted
[`Lend`]: https://docs.rs/tomlfuse-parse/latest/tomlfuse_parse/trait.Lend.html
[`Str`]: https://docs.rs/tomlfuse-parse/latest/tomlfuse_parse/struct.Str.html
[`Document`]: https://docs.rs/tomlfuse-parse/latest/tomlfuse_parse/struct.Document.html
[`Entry`]: https://docs.rs/tomlfuse-parse/latest/tomlfuse_parse/struct.Entry.html

## License

> The project is licensed under the **Mozilla Public License 2.0**.

`SPDX-License-Identifier: MPL-2.0`

> You can check out the full license [here](https://github.com/orgrinrt/tomlfuse/blob/main/LICENSE)
