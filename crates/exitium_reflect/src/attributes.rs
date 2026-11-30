//! [`Attributes`]: the `#[reflect(...)]` hints on a type, field or variant.
//!
//! A closed struct on purpose, so a reader finds every attribute with one
//! go-to-definition. None of them is part of the schema hash. Open-ended hints
//! (`custom(widget = "color")`, `custom(list_key = true)`) go in `custom`.

use crate::reflect::Reflect;

#[derive(Debug, Clone, Default)]
pub struct Attributes {
    /// Numeric bounds for sliders and JSON Schema. A hint: writes are not clamped.
    pub range: Option<Range>,
    /// Human text; consumers fall back to the docs when it is absent.
    pub tooltip: Option<&'static str>,
    /// Hidden from the inspector only. Still serialized and in MCP schemas.
    pub hidden: bool,
    /// The value used when a field is missing from dynamic or serialized data.
    pub default: Option<fn() -> Box<dyn Reflect>>,
    /// Extensible key/value hints, in declaration order.
    pub custom: Box<[(&'static str, AttrValue)]>,
}

impl Attributes {
    /// The first `custom` entry named `key`.
    pub fn custom(&self, key: &str) -> Option<&AttrValue> {
        self.custom
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| value)
    }
}

/// `range(min = a, max = b, step = s)`. Stored as `f64`, so integer bounds
/// beyond 2^53 are hints, not exact limits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    pub min: f64,
    pub max: f64,
    pub step: Option<f64>,
}

/// The value of one `custom` entry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AttrValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(&'static str),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_finds_the_first_entry_by_key() {
        let attrs = Attributes {
            custom: Box::new([
                ("widget", AttrValue::Str("color")),
                ("list_key", AttrValue::Bool(true)),
                ("widget", AttrValue::Str("ignored")),
            ]),
            ..Attributes::default()
        };
        assert_eq!(attrs.custom("widget"), Some(&AttrValue::Str("color")));
        assert_eq!(attrs.custom("list_key"), Some(&AttrValue::Bool(true)));
        assert_eq!(attrs.custom("tooltip"), None);
    }
}
