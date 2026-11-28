// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Reading an enum whose variants carry data (`{"hours":{"n":3}}`) so that
//! one a newer build invented is a fallback, not an error (#1132).
//! `#[serde(other)]` covers a unit name only (`"fortnight"`): with data
//! (`{"fortnight":{…}}`) serde still fails, and with it the whole message.
//!
//! [`lenient!`] gives such an enum a `Deserialize` that reads it as its
//! derived twin does (`#[serde(remote = "…")]`, the same variants) and
//! takes anything else for the fallback. A known variant with data it
//! cannot read falls back too: a reader of an older build degrades, it
//! does not fail.

/// `lenient!(Every, "EveryWire", Every::Unknown)`: `Every` reads through its
/// twin `EveryWire` (`#[derive(Deserialize)] #[serde(remote = "Every")]`),
/// and whatever the twin does not read is `Every::Unknown`.
macro_rules! lenient {
    ($ty:ty, $twin:literal, $fallback:expr) => {
        impl<'de> serde::Deserialize<'de> for $ty {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                #[derive(serde::Deserialize)]
                #[serde(untagged)]
                enum Either {
                    Known(#[serde(with = $twin)] $ty),
                    Other(serde::de::IgnoredAny),
                }
                Ok(match Either::deserialize(d)? {
                    Either::Known(known) => known,
                    Either::Other(_) => $fallback,
                })
            }
        }
    };
}

pub(crate) use lenient;

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    #[derive(Debug, PartialEq, Serialize)]
    #[serde(rename_all = "snake_case")]
    enum Shape {
        Dot,
        Circle { r: u8 },
        Unknown,
    }

    #[derive(Deserialize)]
    #[serde(remote = "Shape", rename_all = "snake_case")]
    #[allow(dead_code)] // the twin is only read through, never built
    enum ShapeWire {
        Dot,
        Circle { r: u8 },
        Unknown,
    }

    lenient!(Shape, "ShapeWire", Shape::Unknown);

    #[test]
    fn known_variants_read_as_derived_and_anything_else_is_the_fallback() {
        let read = |s: &str| serde_json::from_str::<Shape>(s).unwrap();
        assert_eq!(read(r#""dot""#), Shape::Dot);
        assert_eq!(read(r#"{"circle":{"r":3}}"#), Shape::Circle { r: 3 });
        assert_eq!(read(r#""square""#), Shape::Unknown);
        assert_eq!(read(r#"{"square":{"side":2}}"#), Shape::Unknown);
        assert_eq!(read(r#"{"circle":{"r":"big"}}"#), Shape::Unknown, "a known one it cannot read degrades");
        let list: Vec<Shape> = serde_json::from_str(r#"["dot",{"star":5},{"circle":{"r":1}}]"#).unwrap();
        assert_eq!(list, [Shape::Dot, Shape::Unknown, Shape::Circle { r: 1 }]);
    }
}
