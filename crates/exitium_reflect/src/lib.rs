//! Runtime reflection: one source of truth for inspector, serialization, scripting and MCP.
//!
//! A reflected type describes itself at runtime, so generic code (the inspector,
//! the serializers, Luau bindings, MCP schemas) can read and change values it
//! was never compiled against. The full contract is `docs/specs/reflect-model.md`.
//!
//! # The model
//!
//! There are two layers, both reached through `&dyn Reflect`:
//!
//! 1. **Static metadata**, [`TypeInfo`]: what a type *is* (its kind, stable name,
//!    fields, variants, docs and [`Attributes`]). It is built once per type,
//!    lives for the whole program (`'static`) and is only read afterwards.
//!    [`Typed::type_info`] returns it without an instance,
//!    [`Reflect::reflect_type_info`] from one.
//! 2. **Dynamic access**, [`Reflect`] and the kind traits ([`Struct`],
//!    [`TupleStruct`], [`Enum`], [`List`], [`Map`], [`OptionReflect`]): what is
//!    in a *value*, and how to change it. Code never downcasts to learn a
//!    shape: it matches on [`Reflect::reflect_ref`], an exhaustive enum of the
//!    kinds. Every value bottoms out in a `Value` leaf, read with
//!    [`Reflect::value_ref`] and written with [`Reflect::set_value`].
//!
//! The [`TypeRegistry`] maps each registered type's `TypeId` and stable name to
//! its metadata and its [`TypeData`] (behavior other crates attach, such as
//! [`ReflectDefault`]). Registration is explicit: there is no link-time magic.
//!
//! ```
//! use exitium_reflect::{Reflect, ReflectRef, TypeRegistry, Typed, ValueRef};
//!
//! let mut registry = TypeRegistry::new();
//! registry.register::<u32>().unwrap();
//! assert_eq!(registry.get_by_name("u32").unwrap().info().name(), "u32");
//!
//! let mut hp = 10_u32;
//! hp.set_value(ValueRef::U32(25)).unwrap();
//! assert!(matches!(hp.reflect_ref(), ReflectRef::Value(_)));
//! assert_eq!(hp.value_ref(), Some(ValueRef::U32(25)));
//! assert_eq!(u32::type_info().name(), "u32");
//! ```
//!
//! Everything here is safe Rust: downcasting uses [`std::any::Any`].

// Lets this crate's own tests and derive output name `::exitium_reflect`.
extern crate self as exitium_reflect;

mod attributes;
mod info;
mod kinds;
mod primitives;
mod reflect;
mod registry;
mod schema;

pub use attributes::{AttrValue, Attributes, Range};
pub use info::{
    EnumInfo, FieldInfo, ListInfo, MapInfo, OptionInfo, StructInfo, TupleStructInfo, TypeInfo,
    TypeMeta, TypeRef, ValueInfo, ValueRepr, VariantInfo, VariantKind,
};
pub use kinds::{
    Enum, FieldIter, List, ListIter, Map, MapIter, OptionReflect, Struct, TupleStruct,
};
pub use reflect::{
    ApplyError, FromReflect, Reflect, ReflectMut, ReflectRef, Typed, ValueError, ValueRef,
};
pub use registry::{
    AppTypeRegistry, FromType, GetTypeRegistration, ReflectDefault, ReflectFromReflect,
    RegistryError, TypeData, TypeRegistration, TypeRegistry,
};
pub use schema::{SchemaError, resolve_transparent};
