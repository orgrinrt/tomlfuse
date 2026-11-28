# `tomlfuse-parse`

[![Crates.io](https://img.shields.io/crates/v/tomlfuse-parse)](https://crates.io/crates/tomlfuse-parse) [![docs.rs](https://img.shields.io/docsrs/tomlfuse-parse)](https://docs.rs/tomlfuse-parse)

> Read TOML 1.0 and 1.1 with no std and no allocator, as events and as a document over the caller's own text.

It reads one document from bytes you hold and tells a [`Visitor`] what it says, in the order it says it, and leaves the whole document in an index you hand in. It is `#![no_std]`, never allocates and has no dependencies, and it passes every valid and invalid case of the official toml-test suite for both TOML 1.0.0 and 1.1.0, as version 2.14.1 of the `toml-test-data` crate carries them. It builds on stable Rust from 1.88 on, and its tests build it on 1.88 to keep that true. Keys and strings come out as spans of your text and are decoded only when you ask, numbers and dates come out decoded.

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

What would need a heap elsewhere lives in [`Node`]s you lend it, an array, a slice or any storage of yours that implements [`Lend`]: every key, table, element and array item the document has, with the span of each key and value, which the read checks for a key or a table defined twice. [`nodes_for`] of the text's length is always enough, and most documents use far less, so a short lend is an [`ErrorKind::Exhausted`] saying how many nodes it held and the least it wanted, rather than a wrong answer. A node is 48 bytes and `nodes_for` gives one for every two bytes of text, so the lend it sizes is about 24 times the text; `Document::used` says how much of it a read filled, for a caller that wants to size the next one closer. Every event method has a default that does nothing, and returning an error from one stops the read with your error and the byte offset it stopped at. `()` is a visitor too, for reading a document without being told anything along the way.

`parse` gives back the [`Document`] it read, which reads the index back: from its `root`, each [`Entry`] has a `child` by decoded name, a `get` along a path of names, a `lookup` along a dotted key written the way TOML writes one (`KeyPath::parse` reads it, so `server."host.name"` is two keys), its `children` in the order the text has them, what it `holds`, the spans of its key and its value, and its `scalar` decoded on demand. A table's span runs from its header to the end of its last pair, so an edit can go straight to the text it changes.

A string arrives as a [`Str`], which borrows straight from the text with `as_borrowed` when there is nothing to decode, walks its characters one at a time with `chars`, or decodes into a buffer of yours with `decode_into`, which tells you the size it needs when the buffer is short. Arrays and inline tables nest to `Options::max_depth` and are read without recursion, so a read takes the same stack at any depth. Each table keeps its keys in a balanced search tree inside the index, so a lookup and the duplicate checks cost comparisons logarithmic in its size whatever the keys are, and a float is read at any length and with any exponent, rounding to the nearest `f64`.

[`Visitor`]: https://docs.rs/tomlfuse-parse/latest/tomlfuse_parse/trait.Visitor.html
[`Node`]: https://docs.rs/tomlfuse-parse/latest/tomlfuse_parse/struct.Node.html
[`nodes_for`]: https://docs.rs/tomlfuse-parse/latest/tomlfuse_parse/fn.nodes_for.html
[`ErrorKind::Exhausted`]: https://docs.rs/tomlfuse-parse/latest/tomlfuse_parse/enum.ErrorKind.html#variant.Exhausted
[`Lend`]: https://docs.rs/tomlfuse-parse/latest/tomlfuse_parse/trait.Lend.html
[`Str`]: https://docs.rs/tomlfuse-parse/latest/tomlfuse_parse/struct.Str.html
[`Document`]: https://docs.rs/tomlfuse-parse/latest/tomlfuse_parse/struct.Document.html
[`Entry`]: https://docs.rs/tomlfuse-parse/latest/tomlfuse_parse/struct.Entry.html

## License

> The project is licensed under the Mozilla Public License 2.0.

`SPDX-License-Identifier: MPL-2.0`

> You can check out the full license [here](https://github.com/orgrinrt/tomlfuse/blob/dev/LICENSE)
