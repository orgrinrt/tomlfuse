//! Nesting is read without recursion, so a read takes the same stack at any
//! depth, and `max_depth` bounds the nesting a document may have and nothing
//! else. Held by reading deep documents on a thread with a small stack.

use std::thread;

use tomlfuse_parse::{nodes_for, parse, ErrorKind, Node, Options, Version};

/// A thread stack far smaller than one frame per level of a deep document.
const SMALL_STACK: usize = 16 * 1024;

fn read(text: &str, max_depth: u32) -> Result<usize, ErrorKind> {
    let mut nodes = vec![Node::EMPTY; nodes_for(text.len())];
    let mut options = Options::new(Version::V1_1_0);
    options.max_depth = max_depth;
    parse(text.as_bytes(), options, &mut nodes[..], &mut ())
        .map(|d| d.used())
        .map_err(|e| e.kind)
}

fn arrays(depth: usize) -> String {
    format!("a = {}{}\n", "[".repeat(depth), "]".repeat(depth))
}

fn tables(depth: usize) -> String {
    format!(
        "a = {}{}\n",
        "{ b = ".repeat(depth - 1) + "{",
        " }".repeat(depth)
    )
}

fn on_a_small_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    thread::Builder::new()
        .stack_size(SMALL_STACK)
        .spawn(f)
        .expect("a thread")
        .join()
        .expect("the read ran on a small stack")
}

#[test]
fn arrays_and_inline_tables_nest_to_the_bound_and_no_further() {
    for (what, make) in [("arrays", arrays as fn(usize) -> String), ("inline tables", tables)] {
        assert!(read(&make(128), 128).is_ok(), "{what} at 128");
        assert_eq!(
            read(&make(129), 128),
            Err(ErrorKind::TooDeep),
            "{what} at 129"
        );
    }
}

#[test]
fn a_read_at_the_default_bound_fits_a_small_stack() {
    let got = on_a_small_stack(|| (read(&arrays(128), 128), read(&tables(128), 128)));
    assert!(got.0.is_ok() && got.1.is_ok(), "{got:?}");
}

#[test]
fn a_read_far_past_the_default_bound_takes_no_more_stack() {
    let got = on_a_small_stack(|| {
        (
            read(&arrays(200_000), u32::MAX),
            read(&tables(50_000), u32::MAX),
        )
    });
    assert!(got.0.is_ok() && got.1.is_ok(), "{got:?}");
}
