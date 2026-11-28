// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Fenced code inside containers (a quote, a list item, both): closed
//! when its closing fence came, and left as written while it streams.

use nova_markdown::{parse, Block, Code};

fn first_code(blocks: &[Block]) -> Option<&Code> {
    blocks.iter().find_map(|b| match b {
        Block::Code(c) => Some(c),
        Block::Quote(q) => first_code(q),
        Block::List(l) => l.items.iter().find_map(|i| first_code(&i.blocks)),
        _ => None,
    })
}

fn code(src: &str) -> &'static Code {
    let doc = Box::leak(Box::new(parse(src)));
    first_code(&doc.blocks).unwrap_or_else(|| panic!("no code block in {src:?}: {doc:?}"))
}

/// `Code::closed` gates highlighting and SVG/Mermaid previews in
/// Помощник: a fence closed inside a container says so.
#[test]
fn a_closed_fence_in_a_container_is_closed() {
    for src in [
        "> Пример:\n>\n> ```rust\n> fn main() {}\n> ```\n\nДальше текст.",
        ">```rust\n>fn main() {}\n>```",
        "> > ```rust\n> > fn main() {}\n> > ```",
        "- пункт\n\n  ```rust\n  fn main() {}\n  ```\n- ещё",
        "- ```rust\n  fn main() {}\n  ```",
        "1. > ```rust\n   > fn main() {}\n   > ```",
    ] {
        let c = code(src);
        assert_eq!((c.lang.as_str(), c.text.as_str()), ("rust", "fn main() {}"), "{src:?}");
        assert!(c.closed, "the closing fence arrived: {src:?} → {c:?}");
    }
}

/// A fence that has not closed yet is still open in a container, and a
/// content line that only looks like a quoted fence closes nothing.
#[test]
fn an_open_fence_in_a_container_is_open() {
    for src in ["> ```rust\n> fn main() {}", "- ```rust\n  fn main() {}", "```text\n> ```"] {
        assert!(!code(src).closed, "{src:?} → {:?}", code(src));
    }
}

/// While an answer streams, an open fence in a container is code: a `**`
/// in it is not «closed for now».
#[test]
fn streaming_code_in_a_container_is_left_as_written() {
    for (src, text) in [
        ("> ```python\n> x = 2 **y", "x = 2 **y"),
        ("- ```python\n  x = 2 **y", "x = 2 **y"),
        ("1. шаг\n\n   ```python\n   x = 2 **y", "x = 2 **y"),
        ("- a\n  - ```python\n    x = 2 **y", "x = 2 **y"),
    ] {
        assert_eq!(code(src).text, text, "nothing added to the code of {src:?}");
    }
}
