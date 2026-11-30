//! Schema-level rules over [`TypeInfo`] that more than one consumer needs.
//!
//! For now this is transparent resolution, which the registry checks at
//! registration and the schema hash (slice #36) uses to make a `transparent`
//! type invisible. The hash itself lands here with that slice.

use std::any::TypeId;
use std::fmt;

use crate::info::TypeInfo;

/// Why a type's schema cannot be resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchemaError {
    /// A chain of `transparent` types loops back on itself
    /// (`#[reflect(transparent)] struct L(Box<L>)`), so it has no inner type.
    /// `name` is a type on the loop.
    TransparentCycle { name: &'static str },
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TransparentCycle { name } => {
                write!(f, "transparent type {name} wraps itself")
            }
        }
    }
}

impl std::error::Error for SchemaError {}

/// Follows `transparent` wrappers from `info` to the first type that is not
/// one (`Box<Gold>` with `transparent struct Gold(f64)` resolves to `f64`).
/// A type that is not transparent resolves to itself.
pub fn resolve_transparent(info: &'static TypeInfo) -> Result<&'static TypeInfo, SchemaError> {
    let mut current = info;
    let mut visited: Vec<TypeId> = Vec::new();
    while let Some(field) = current.transparent_field() {
        if visited.contains(&current.type_id()) {
            return Err(SchemaError::TransparentCycle {
                name: current.name(),
            });
        }
        visited.push(current.type_id());
        current = field.ty.info();
    }
    Ok(current)
}
