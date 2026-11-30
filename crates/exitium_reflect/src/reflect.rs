//! The [`Reflect`] trait, its static side [`Typed`], and the leaf types
//! [`ValueRef`] and [`ValueError`].
//!
//! `Reflect` is object safe: generic code holds `&dyn Reflect`, asks for the
//! kind with [`Reflect::reflect_ref`] and never downcasts to learn a shape.
//! Static methods cannot be called on a trait object, so "the info of `T`
//! without an instance" lives on [`Typed`] and "a default `T`" is the
//! `ReflectDefault` type data in the registry.

use std::any::Any;
use std::fmt;

use crate::info::{TypeInfo, ValueRepr};
use crate::kinds::{Enum, List, Map, OptionReflect, Struct, TupleStruct};

/// Everything reflected implements this. Reflected types are also `Clone`,
/// because [`Reflect::clone_boxed`] is `Box::new(self.clone())`.
pub trait Reflect: Any + Send + Sync {
    /// Instance side of [`Typed::type_info`]. Named differently on purpose:
    /// with both traits in scope one shared name would be ambiguous (E0034).
    fn reflect_type_info(&self) -> &'static TypeInfo;
    /// Concrete types: `Some(own info)`. Dynamic types: the type they
    /// represent, if known.
    fn represented_type_info(&self) -> Option<&'static TypeInfo>;

    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn into_any(self: Box<Self>) -> Box<dyn Any>;
    fn as_reflect(&self) -> &dyn Reflect;
    fn as_reflect_mut(&mut self) -> &mut dyn Reflect;

    /// The kind view of this value.
    fn reflect_ref(&self) -> ReflectRef<'_>;
    fn reflect_mut(&mut self) -> ReflectMut<'_>;

    /// Patch `self` from `other`, restricted to what `other` contains. Not
    /// atomic: on error `self` may be partly changed, so callers that need to
    /// roll back take a [`clone_boxed`](Self::clone_boxed) snapshot first.
    fn apply(&mut self, other: &dyn Reflect) -> Result<(), ApplyError>;
    /// Replace the whole value; hands the value back on a type mismatch.
    fn set(&mut self, value: Box<dyn Reflect>) -> Result<(), Box<dyn Reflect>>;
    /// Deep copy, used for undo snapshots and prefab instancing.
    fn clone_boxed(&self) -> Box<dyn Reflect>;
    /// Structural equality; `None` when the two cannot be compared (different
    /// kinds). Floats compare as `PartialEq` does, so NaN is never equal.
    fn reflect_eq(&self, other: &dyn Reflect) -> Option<bool>;

    /// The leaf of a `Value` kind, by value, so a validated newtype whose
    /// inner field cannot be borrowed still has one. `None` for other kinds.
    fn value_ref(&self) -> Option<ValueRef<'_>> {
        None
    }
    /// Validated write of a leaf. A `Value` checks the repr and its own
    /// invariant, and stores nothing on error. `set`, `apply`, `from_reflect`
    /// and the decoders reach a `Value` only through this.
    fn set_value(&mut self, value: ValueRef<'_>) -> Result<(), ValueError> {
        let _ = value;
        Err(ValueError::NotAValue)
    }
}

/// Static side of [`Reflect`]: `T::type_info()` needs no instance.
pub trait Typed: Reflect {
    fn type_info() -> &'static TypeInfo;
}

/// Rebuild a concrete value from any reflected one, typically a dynamic value
/// produced by a deserializer. `None` when the shapes do not match.
pub trait FromReflect: Sized + Reflect {
    fn from_reflect(value: &dyn Reflect) -> Option<Self>;
}

/// A borrowed view of a value as its kind. Exhaustive, so a consumer that
/// matches it handles every reflected shape.
pub enum ReflectRef<'a> {
    Struct(&'a dyn Struct),
    TupleStruct(&'a dyn TupleStruct),
    Enum(&'a dyn Enum),
    List(&'a dyn List),
    Map(&'a dyn Map),
    Option(&'a dyn OptionReflect),
    /// A leaf; read it with [`Reflect::value_ref`].
    Value(&'a dyn Reflect),
}

/// [`ReflectRef`] with mutable borrows.
pub enum ReflectMut<'a> {
    Struct(&'a mut dyn Struct),
    TupleStruct(&'a mut dyn TupleStruct),
    Enum(&'a mut dyn Enum),
    List(&'a mut dyn List),
    Map(&'a mut dyn Map),
    Option(&'a mut dyn OptionReflect),
    Value(&'a mut dyn Reflect),
}

/// A leaf value: one variant per [`ValueRepr`], scalars by value, text borrowed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ValueRef<'a> {
    Unit,
    Bool(bool),
    Char(char),
    I8(i8),
    I16(i16),
    I32(i32),
    I64(i64),
    I128(i128),
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    U128(u128),
    F32(f32),
    F64(f64),
    String(&'a str),
}

impl ValueRef<'_> {
    pub fn repr(&self) -> ValueRepr {
        match self {
            Self::Unit => ValueRepr::Unit,
            Self::Bool(_) => ValueRepr::Bool,
            Self::Char(_) => ValueRepr::Char,
            Self::I8(_) => ValueRepr::I8,
            Self::I16(_) => ValueRepr::I16,
            Self::I32(_) => ValueRepr::I32,
            Self::I64(_) => ValueRepr::I64,
            Self::I128(_) => ValueRepr::I128,
            Self::U8(_) => ValueRepr::U8,
            Self::U16(_) => ValueRepr::U16,
            Self::U32(_) => ValueRepr::U32,
            Self::U64(_) => ValueRepr::U64,
            Self::U128(_) => ValueRepr::U128,
            Self::F32(_) => ValueRepr::F32,
            Self::F64(_) => ValueRepr::F64,
            Self::String(_) => ValueRepr::String,
        }
    }
}

/// Why [`Reflect::set_value`] refused a leaf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueError {
    /// The target is not a `Value` kind.
    NotAValue,
    WrongRepr {
        expected: ValueRepr,
        found: ValueRepr,
    },
    /// The repr matched but the type's invariant did not (NaN into a `Num`).
    Invalid {
        type_name: &'static str,
        reason: &'static str,
    },
}

impl fmt::Display for ValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAValue => f.write_str("the target is not a value"),
            Self::WrongRepr { expected, found } => {
                write!(f, "expected a {expected:?} value, found {found:?}")
            }
            Self::Invalid { type_name, reason } => write!(f, "invalid {type_name}: {reason}"),
        }
    }
}

impl std::error::Error for ValueError {}

/// Why [`Reflect::apply`] (or a `Map` insert) failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyError {
    /// The two values have incompatible types (stable names).
    TypeMismatch {
        expected: &'static str,
        found: &'static str,
    },
    /// Switching an enum variant needs a field that has no default.
    MissingField {
        type_name: &'static str,
        field: &'static str,
    },
    /// A leaf failed its type's validation; the leaf is unchanged.
    Invalid(ValueError),
}

impl fmt::Display for ApplyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TypeMismatch { expected, found } => {
                write!(f, "cannot apply a {found} onto a {expected}")
            }
            Self::MissingField { type_name, field } => {
                write!(f, "{type_name} needs field `{field}`, which has no default")
            }
            Self::Invalid(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for ApplyError {}

/// [`Reflect::apply`] for every `Value` kind: read `other`'s leaf and write it
/// through `target`'s validating [`Reflect::set_value`].
pub(crate) fn apply_value(target: &mut dyn Reflect, other: &dyn Reflect) -> Result<(), ApplyError> {
    let mismatch = ApplyError::TypeMismatch {
        expected: target.reflect_type_info().name(),
        found: other.reflect_type_info().name(),
    };
    let leaf = other.value_ref().ok_or(mismatch)?;
    target.set_value(leaf).map_err(|err| match err {
        ValueError::Invalid { .. } => ApplyError::Invalid(err),
        ValueError::NotAValue | ValueError::WrongRepr { .. } => mismatch,
    })
}
