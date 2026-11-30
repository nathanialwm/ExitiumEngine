//! The kind traits: dynamic access to a value's contents, one trait per
//! [`TypeInfo`](crate::TypeInfo) kind. [`Reflect::reflect_ref`] hands out the
//! right one; the `Value` kind needs none, its leaf is [`Reflect::value_ref`].
//!
//! Field lookup by name is a linear scan: components have few fields, and
//! comparing a handful of short names beats hashing them.

use crate::info::VariantKind;
use crate::reflect::{ApplyError, Reflect};

/// A struct with named fields, in declaration order.
pub trait Struct: Reflect {
    fn field_len(&self) -> usize;
    fn name_at(&self, index: usize) -> Option<&str>;
    fn field(&self, name: &str) -> Option<&dyn Reflect>;
    fn field_mut(&mut self, name: &str) -> Option<&mut dyn Reflect>;
    fn field_at(&self, index: usize) -> Option<&dyn Reflect>;
    fn field_at_mut(&mut self, index: usize) -> Option<&mut dyn Reflect>;
    /// Implement as `FieldIter::new_struct(self)`.
    fn iter_fields(&self) -> FieldIter<'_>;
}

/// A tuple struct (or built-in tuple), fields by position.
pub trait TupleStruct: Reflect {
    fn field_len(&self) -> usize;
    fn field(&self, index: usize) -> Option<&dyn Reflect>;
    fn field_mut(&mut self, index: usize) -> Option<&mut dyn Reflect>;
    /// Implement as `FieldIter::new_tuple_struct(self)`.
    fn iter_fields(&self) -> FieldIter<'_>;
}

/// An enum. The field methods act on the *active* variant.
pub trait Enum: Reflect {
    fn variant_name(&self) -> &str;
    fn variant_index(&self) -> u32;
    fn variant_kind(&self) -> VariantKind;
    fn field_len(&self) -> usize;
    /// Field names of a tuple variant are `"0"`, `"1"`, ...
    fn name_at(&self, index: usize) -> Option<&str>;
    fn field(&self, name: &str) -> Option<&dyn Reflect>;
    fn field_mut(&mut self, name: &str) -> Option<&mut dyn Reflect>;
    fn field_at(&self, index: usize) -> Option<&dyn Reflect>;
    fn field_at_mut(&mut self, index: usize) -> Option<&mut dyn Reflect>;
    /// Implement as `FieldIter::new_enum(self)`.
    fn iter_fields(&self) -> FieldIter<'_>;
}

/// `Vec<T>` or `[T; N]`. A fixed array refuses `push`, `insert` and `remove`.
pub trait List: Reflect {
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn get(&self, index: usize) -> Option<&dyn Reflect>;
    fn get_mut(&mut self, index: usize) -> Option<&mut dyn Reflect>;
    /// Hands the value back for a fixed array or an item of the wrong type.
    fn push(&mut self, value: Box<dyn Reflect>) -> Result<(), Box<dyn Reflect>>;
    fn insert(&mut self, index: usize, value: Box<dyn Reflect>) -> Result<(), Box<dyn Reflect>>;
    /// `None` for a fixed array or an index out of bounds.
    fn remove(&mut self, index: usize) -> Option<Box<dyn Reflect>>;
    /// Implement as `ListIter::new(self)`.
    fn iter(&self) -> ListIter<'_>;
}

/// `HashMap<K, V>` or `BTreeMap<K, V>`. Lookups downcast the key to `K`, so no
/// reflected hashing is needed.
pub trait Map: Reflect {
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn get(&self, key: &dyn Reflect) -> Option<&dyn Reflect>;
    fn get_mut(&mut self, key: &dyn Reflect) -> Option<&mut dyn Reflect>;
    /// Returns the previous value for `key`, if any.
    fn insert(
        &mut self,
        key: Box<dyn Reflect>,
        value: Box<dyn Reflect>,
    ) -> Result<Option<Box<dyn Reflect>>, ApplyError>;
    fn remove(&mut self, key: &dyn Reflect) -> Option<Box<dyn Reflect>>;
    /// `BTreeMap`: key order. `HashMap`: arbitrary; ordering output is the
    /// serializer's job.
    fn iter(&self) -> MapIter<'_>;
}

/// `Option<T>`. Named `OptionReflect` so it does not shadow `std::option::Option`.
pub trait OptionReflect: Reflect {
    fn inner(&self) -> Option<&dyn Reflect>;
    fn inner_mut(&mut self) -> Option<&mut dyn Reflect>;
    /// Hands the value back if it is not a `T`.
    fn set_some(&mut self, value: Box<dyn Reflect>) -> Result<(), Box<dyn Reflect>>;
    fn set_none(&mut self);
}

/// Iterator over the field values of a struct, tuple struct or the active
/// enum variant, in declaration order.
pub struct FieldIter<'a> {
    owner: FieldOwner<'a>,
    index: usize,
}

#[derive(Clone, Copy)]
enum FieldOwner<'a> {
    Struct(&'a dyn Struct),
    TupleStruct(&'a dyn TupleStruct),
    Enum(&'a dyn Enum),
}

impl<'a> FieldIter<'a> {
    pub fn new_struct(value: &'a dyn Struct) -> Self {
        Self::starting(FieldOwner::Struct(value))
    }

    pub fn new_tuple_struct(value: &'a dyn TupleStruct) -> Self {
        Self::starting(FieldOwner::TupleStruct(value))
    }

    pub fn new_enum(value: &'a dyn Enum) -> Self {
        Self::starting(FieldOwner::Enum(value))
    }

    fn starting(owner: FieldOwner<'a>) -> Self {
        Self { owner, index: 0 }
    }
}

impl<'a> Iterator for FieldIter<'a> {
    type Item = &'a dyn Reflect;

    fn next(&mut self) -> Option<Self::Item> {
        let field = match self.owner {
            FieldOwner::Struct(value) => value.field_at(self.index),
            FieldOwner::TupleStruct(value) => value.field(self.index),
            FieldOwner::Enum(value) => value.field_at(self.index),
        }?;
        self.index += 1;
        Some(field)
    }
}

/// Iterator over the items of a [`List`], in order.
pub struct ListIter<'a> {
    list: &'a dyn List,
    index: usize,
}

impl<'a> ListIter<'a> {
    pub fn new(list: &'a dyn List) -> Self {
        Self { list, index: 0 }
    }
}

impl<'a> Iterator for ListIter<'a> {
    type Item = &'a dyn Reflect;

    fn next(&mut self) -> Option<Self::Item> {
        let item = self.list.get(self.index)?;
        self.index += 1;
        Some(item)
    }
}

/// Iterator over the `(key, value)` entries of a [`Map`].
///
/// It boxes the concrete map's iterator (one allocation per walk), because a
/// `HashMap` has no index to step through.
pub struct MapIter<'a> {
    entries: Box<dyn Iterator<Item = (&'a dyn Reflect, &'a dyn Reflect)> + 'a>,
}

impl<'a> MapIter<'a> {
    pub fn new(entries: impl Iterator<Item = (&'a dyn Reflect, &'a dyn Reflect)> + 'a) -> Self {
        Self {
            entries: Box::new(entries),
        }
    }
}

impl<'a> Iterator for MapIter<'a> {
    type Item = (&'a dyn Reflect, &'a dyn Reflect);

    fn next(&mut self) -> Option<Self::Item> {
        self.entries.next()
    }
}
