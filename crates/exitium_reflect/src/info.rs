//! Static type metadata ([`TypeInfo`]): what a type *is*.
//!
//! A `TypeInfo` is built once per type and then only read, so it is `'static`
//! and shared by every thread. Strings are `&'static str`; field and variant
//! lists are owned boxed slices. Other types are referenced through
//! [`TypeRef`], a function pointer rather than a `&'static TypeInfo`, so a
//! recursive type (`struct Tree { kids: Vec<Tree> }`) can describe itself.

use std::any::{Any, TypeId};
use std::num::NonZeroU32;

use crate::attributes::Attributes;
use crate::reflect::Typed;

/// The shape of a reflected type: one variant per kind.
#[derive(Debug)]
pub enum TypeInfo {
    Struct(StructInfo),
    TupleStruct(TupleStructInfo),
    Enum(EnumInfo),
    List(ListInfo),
    Map(MapInfo),
    Option(OptionInfo),
    Value(ValueInfo),
}

impl TypeInfo {
    /// The data every kind has: id, stable name, docs, version, attributes.
    pub fn meta(&self) -> &TypeMeta {
        match self {
            Self::Struct(info) => &info.meta,
            Self::TupleStruct(info) => &info.meta,
            Self::Enum(info) => &info.meta,
            Self::List(info) => &info.meta,
            Self::Map(info) => &info.meta,
            Self::Option(info) => &info.meta,
            Self::Value(info) => &info.meta,
        }
    }

    pub fn type_id(&self) -> TypeId {
        self.meta().type_id
    }

    /// The stable type name, the registry key (`u32`, `glutton::Wallet`).
    pub fn name(&self) -> &'static str {
        self.meta().name
    }

    /// The single field of a `transparent` struct or tuple struct, or `None`
    /// for every other type.
    pub fn transparent_field(&self) -> Option<&FieldInfo> {
        match self {
            Self::Struct(info) if info.transparent => info.fields.first(),
            Self::TupleStruct(info) if info.transparent => info.fields.first(),
            _ => None,
        }
    }
}

/// The part of [`TypeInfo`] shared by every kind.
#[derive(Debug)]
pub struct TypeMeta {
    pub type_id: TypeId,
    /// Stable type name, the registry key. Never `std::any::type_name`.
    pub name: &'static str,
    /// The joined `///` lines.
    pub docs: &'static str,
    /// `#[reflect(version = N)]`. Stored for migrations, never hashed.
    pub version: Option<NonZeroU32>,
    pub attrs: Attributes,
    /// True only for the `Dynamic*` types.
    pub is_dynamic: bool,
}

impl TypeMeta {
    /// Metadata for `T` under `name`, with no docs, version or attributes.
    pub fn new<T: Any>(name: &'static str) -> Self {
        Self {
            type_id: TypeId::of::<T>(),
            name,
            docs: "",
            version: None,
            attrs: Attributes::default(),
            is_dynamic: false,
        }
    }
}

/// A struct with named fields.
#[derive(Debug)]
pub struct StructInfo {
    pub meta: TypeMeta,
    /// In declaration order; `FieldInfo::index` is the position here.
    pub fields: Box<[FieldInfo]>,
    /// Layout-identical to its single, freely reachable field.
    pub transparent: bool,
}

/// A tuple struct. Its fields are named `"0"`, `"1"`, ...
#[derive(Debug)]
pub struct TupleStructInfo {
    pub meta: TypeMeta,
    pub fields: Box<[FieldInfo]>,
    pub transparent: bool,
    /// True only for a built-in tuple `(A, B)`, which is hashed structurally.
    pub is_tuple: bool,
}

#[derive(Debug)]
pub struct EnumInfo {
    pub meta: TypeMeta,
    /// In declaration order; `VariantInfo::index` is the position here.
    pub variants: Box<[VariantInfo]>,
}

/// `Vec<T>` (`fixed_len: None`) or `[T; N]` (`fixed_len: Some(N)`).
#[derive(Debug)]
pub struct ListInfo {
    pub meta: TypeMeta,
    pub item: TypeRef,
    pub fixed_len: Option<usize>,
}

/// `HashMap<K, V>` or `BTreeMap<K, V>`.
#[derive(Debug)]
pub struct MapInfo {
    pub meta: TypeMeta,
    pub key: TypeRef,
    pub value: TypeRef,
}

#[derive(Debug)]
pub struct OptionInfo {
    pub meta: TypeMeta,
    pub inner: TypeRef,
}

/// A leaf: a primitive, `String`, or a validated newtype such as `Num`.
#[derive(Debug)]
pub struct ValueInfo {
    pub meta: TypeMeta,
    /// The representation the value has on the wire.
    pub repr: ValueRepr,
}

/// One field of a struct, tuple struct or enum variant.
#[derive(Debug)]
pub struct FieldInfo {
    pub name: &'static str,
    /// Declaration order, which the binary layout follows.
    pub index: usize,
    pub ty: TypeRef,
    pub docs: &'static str,
    pub attrs: Attributes,
}

#[derive(Debug)]
pub struct VariantInfo {
    pub name: &'static str,
    /// Declaration order.
    pub index: u32,
    pub kind: VariantKind,
    /// Empty for a unit variant; named `"0"`, `"1"`, ... for a tuple variant.
    pub fields: Box<[FieldInfo]>,
    pub docs: &'static str,
    pub attrs: Attributes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VariantKind {
    Unit,
    Tuple,
    Struct,
}

/// A lazy reference to another type's [`TypeInfo`].
///
/// It stores a function pointer and calls it only in [`TypeRef::info`], so
/// building one type's info never builds another's. That is what lets a
/// recursive type refer to itself.
#[derive(Debug, Clone, Copy)]
pub struct TypeRef {
    pub type_id: TypeId,
    get: fn() -> &'static TypeInfo,
}

impl TypeRef {
    pub fn of<T: Typed>() -> Self {
        Self {
            type_id: TypeId::of::<T>(),
            get: T::type_info,
        }
    }

    /// For tests that hand-build a `TypeInfo` with no `Typed` type behind it.
    /// `get` must return the info of the type `type_id` names.
    #[cfg(test)]
    pub(crate) fn from_parts(type_id: TypeId, get: fn() -> &'static TypeInfo) -> Self {
        Self { type_id, get }
    }

    pub fn info(&self) -> &'static TypeInfo {
        (self.get)()
    }
}

/// The 16 leaf representations every reflected value bottoms out in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueRepr {
    Unit,
    Bool,
    Char,
    I8,
    I16,
    I32,
    I64,
    I128,
    U8,
    U16,
    U32,
    U64,
    U128,
    F32,
    F64,
    String,
}

impl ValueRepr {
    /// True for the integer and float reprs, the ones `range` may sit on.
    pub fn is_numeric(self) -> bool {
        !matches!(self, Self::Unit | Self::Bool | Self::Char | Self::String)
    }
}
