# Reading tomlfuse's own TOML through tomlfuse-parse

What of `tomlfuse` and `tomlfuse-core` reads through the `toml` crate today,
what would move to `tomlfuse-parse`, and which public items would change
shape. Read at `d840482`.

## What reads through `toml` today

Only `tomlfuse-core`, which depends on `toml = "^0.8"` (TOML 1.0.0).

- `source.rs`: `Source::parse` turns the text into a `toml::Value` and keeps
  it; `Source::read` and `Source::locate` go through it.
- `value.rs`: `bind_value` walks a `toml::Value` into a `Ty` and a `Lit`.
- `fields.rs` and `field.rs`: the walk over tables that `bind` drives, each
  `Field` borrowing a `&toml::Value`.
- `widths.rs`: `check_used` matches the width rules against the root value.
- `error.rs`: `Error::Unparseable` carries the parser's `toml::de::Error`.

`comments.rs` scans the text itself and reads nothing through `toml`. The
macro crate, `tomlfuse`, parses no TOML: its `.value()` in `input.rs` is a
`syn` literal's. Its only use of `toml` is the dev-dependency
`tests/integration_test_package.rs` reads `Cargo.toml` with to know what to
expect.

## What moves

- `Source` keeps the text and a node index of `nodes_for(text.len())` nodes
  instead of a `toml::Value`, and hands out the `Document` over them.
- The walks in `bind`, `fields`, `field`, `value` and `widths` go over
  `Entry` and `Holds` instead of `Value`'s variants. A string comes out of
  `Scalar::String` still a span, decoded into a `String` where it is bound;
  integers, floats, booleans and datetimes come decoded.
- `Error::Unparseable` carries `tomlfuse-parse`'s error, with its byte offset.
- `toml` leaves `tomlfuse-core`'s dependencies. The root's dev-dependency can
  stay, since a test reading the expected values another way is a control,
  or go through the same reader.
- The version read: `toml` 0.8 reads TOML 1.0.0. Reading `Version::V1_0_0`
  keeps what is accepted as it is; `V1_1_0` accepts more.

## Public items that change shape

Three, all in `tomlfuse-core`, so the build stops at this note.

- `Source::value(&self) -> &toml::Value`. There is no `toml::Value` to give
  back; its place is a `Source::document(&self) -> Document<'_, '_>`.
- `bind_value(key: &str, value: &toml::Value, width: Option<Width>)`. Its
  value becomes an `Entry`.
- `Error::Unparseable { given, source: toml::de::Error }`. The field's type
  becomes `tomlfuse_parse::Error`.

`Field` and `Fields` take a `&toml::Value` too, but their module is private,
so they change without a public change.

## A second change, in `tomlfuse-parse`

`Source` owns the text and the nodes and hands out a view later, but a
`Document` comes only from `parse` today. Either `Source::document` parses
again on each call, which costs a parse per use, or `tomlfuse-parse` gains a
way to give the `Document` of an index a parse already filled, which is a new
public item of that crate.
