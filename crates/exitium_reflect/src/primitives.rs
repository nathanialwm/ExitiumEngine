//! Built-in `Value` impls: `bool`, `char`, the fixed-width integers (including
//! `i128`/`u128`), `f32`, `f64`, `String` and `()`.
//!
//! `usize` and `isize` have no impl on purpose: their width differs between
//! wasm32 and 64-bit targets, which would break binary and hash stability.
//!
//! Each type gets a small private [`Leaf`] impl that converts it to and from
//! its [`ValueRef`]; the `reflect_value!` macro then writes the same
//! `Reflect`, `Typed`, `FromReflect` and `GetTypeRegistration` impls for all
//! of them on top of it.

use std::any::Any;
use std::sync::OnceLock;

use crate::info::{TypeInfo, TypeMeta, ValueInfo, ValueRepr};
use crate::reflect::{
    ApplyError, FromReflect, Reflect, ReflectMut, ReflectRef, Typed, ValueError, ValueRef,
    apply_value,
};
use crate::registry::{
    FromType, GetTypeRegistration, ReflectDefault, ReflectFromReflect, TypeRegistration,
};

/// A type stored as exactly one [`ValueRepr`], with no invariant beyond it.
trait Leaf: Sized + Clone + Default + Send + Sync + 'static {
    /// The stable type name.
    const NAME: &'static str;
    const REPR: ValueRepr;
    fn to_leaf(&self) -> ValueRef<'_>;
    /// `None` when `value` has another repr.
    fn from_leaf(value: ValueRef<'_>) -> Option<Self>;
}

macro_rules! scalar_leaf {
    ($($ty:ty => $repr:ident),* $(,)?) => {$(
        impl Leaf for $ty {
            const NAME: &'static str = stringify!($ty);
            const REPR: ValueRepr = ValueRepr::$repr;
            fn to_leaf(&self) -> ValueRef<'_> {
                ValueRef::$repr(*self)
            }
            fn from_leaf(value: ValueRef<'_>) -> Option<Self> {
                match value {
                    ValueRef::$repr(leaf) => Some(leaf),
                    _ => None,
                }
            }
        }
    )*};
}

scalar_leaf!(
    bool => Bool, char => Char,
    i8 => I8, i16 => I16, i32 => I32, i64 => I64, i128 => I128,
    u8 => U8, u16 => U16, u32 => U32, u64 => U64, u128 => U128,
    f32 => F32, f64 => F64,
);

impl Leaf for String {
    const NAME: &'static str = "String";
    const REPR: ValueRepr = ValueRepr::String;
    fn to_leaf(&self) -> ValueRef<'_> {
        ValueRef::String(self)
    }
    fn from_leaf(value: ValueRef<'_>) -> Option<Self> {
        match value {
            ValueRef::String(text) => Some(text.to_owned()),
            _ => None,
        }
    }
}

impl Leaf for () {
    const NAME: &'static str = "()";
    const REPR: ValueRepr = ValueRepr::Unit;
    fn to_leaf(&self) -> ValueRef<'_> {
        ValueRef::Unit
    }
    fn from_leaf(value: ValueRef<'_>) -> Option<Self> {
        matches!(value, ValueRef::Unit).then_some(())
    }
}

/// `Reflect::set_value` for a [`Leaf`]: stores nothing unless the repr matches.
fn set_leaf_value<T: Leaf>(target: &mut T, value: ValueRef<'_>) -> Result<(), ValueError> {
    *target = T::from_leaf(value).ok_or(ValueError::WrongRepr {
        expected: T::REPR,
        found: value.repr(),
    })?;
    Ok(())
}

/// `Reflect::set` for a [`Leaf`]: any value with the same repr is accepted,
/// as in `apply`; anything else is handed back.
fn set_leaf<T: Leaf>(target: &mut T, value: Box<dyn Reflect>) -> Result<(), Box<dyn Reflect>> {
    match value.value_ref().and_then(T::from_leaf) {
        Some(leaf) => {
            *target = leaf;
            Ok(())
        }
        None => Err(value),
    }
}

macro_rules! reflect_value {
    ($($ty:ty),* $(,)?) => {$(
        impl Reflect for $ty {
            fn reflect_type_info(&self) -> &'static TypeInfo {
                <Self as Typed>::type_info()
            }
            fn represented_type_info(&self) -> Option<&'static TypeInfo> {
                Some(<Self as Typed>::type_info())
            }
            fn as_any(&self) -> &dyn Any {
                self
            }
            fn as_any_mut(&mut self) -> &mut dyn Any {
                self
            }
            fn into_any(self: Box<Self>) -> Box<dyn Any> {
                self
            }
            fn as_reflect(&self) -> &dyn Reflect {
                self
            }
            fn as_reflect_mut(&mut self) -> &mut dyn Reflect {
                self
            }
            fn reflect_ref(&self) -> ReflectRef<'_> {
                ReflectRef::Value(self)
            }
            fn reflect_mut(&mut self) -> ReflectMut<'_> {
                ReflectMut::Value(self)
            }
            fn apply(&mut self, other: &dyn Reflect) -> Result<(), ApplyError> {
                apply_value(self, other)
            }
            fn set(&mut self, value: Box<dyn Reflect>) -> Result<(), Box<dyn Reflect>> {
                set_leaf(self, value)
            }
            fn clone_boxed(&self) -> Box<dyn Reflect> {
                Box::new(self.clone())
            }
            fn reflect_eq(&self, other: &dyn Reflect) -> Option<bool> {
                Some(self.to_leaf() == other.value_ref()?)
            }
            fn value_ref(&self) -> Option<ValueRef<'_>> {
                Some(self.to_leaf())
            }
            fn set_value(&mut self, value: ValueRef<'_>) -> Result<(), ValueError> {
                set_leaf_value(self, value)
            }
        }

        impl Typed for $ty {
            fn type_info() -> &'static TypeInfo {
                static INFO: OnceLock<TypeInfo> = OnceLock::new();
                INFO.get_or_init(|| {
                    TypeInfo::Value(ValueInfo {
                        meta: TypeMeta::new::<$ty>(<$ty as Leaf>::NAME),
                        repr: <$ty as Leaf>::REPR,
                    })
                })
            }
        }

        impl FromReflect for $ty {
            fn from_reflect(value: &dyn Reflect) -> Option<Self> {
                Self::from_leaf(value.value_ref()?)
            }
        }

        impl GetTypeRegistration for $ty {
            fn get_type_registration() -> TypeRegistration {
                let mut registration = TypeRegistration::of::<Self>();
                registration.insert_data(<ReflectFromReflect as FromType<Self>>::from_type());
                registration.insert_data(<ReflectDefault as FromType<Self>>::from_type());
                registration
            }
        }
    )*};
}

reflect_value!(
    bool,
    char,
    i8,
    i16,
    i32,
    i64,
    i128,
    u8,
    u16,
    u32,
    u64,
    u128,
    f32,
    f64,
    String,
    (),
);

#[cfg(test)]
mod tests {
    use std::any::TypeId;

    use super::*;
    use crate::registry::TypeRegistry;

    fn check<T: GetTypeRegistration + Default>(name: &str, repr: ValueRepr) {
        let info = T::type_info();
        assert_eq!(info.name(), name);
        assert_eq!(info.type_id(), TypeId::of::<T>());
        assert!(matches!(info, TypeInfo::Value(value) if value.repr == repr));
        assert!(std::ptr::eq(info, T::default().reflect_type_info()));
        assert_eq!(T::default().value_ref().map(|leaf| leaf.repr()), Some(repr));
    }

    #[test]
    fn primitives_have_their_stable_names_and_reprs() {
        check::<bool>("bool", ValueRepr::Bool);
        check::<char>("char", ValueRepr::Char);
        check::<i8>("i8", ValueRepr::I8);
        check::<i16>("i16", ValueRepr::I16);
        check::<i32>("i32", ValueRepr::I32);
        check::<i64>("i64", ValueRepr::I64);
        check::<i128>("i128", ValueRepr::I128);
        check::<u8>("u8", ValueRepr::U8);
        check::<u16>("u16", ValueRepr::U16);
        check::<u32>("u32", ValueRepr::U32);
        check::<u64>("u64", ValueRepr::U64);
        check::<u128>("u128", ValueRepr::U128);
        check::<f32>("f32", ValueRepr::F32);
        check::<f64>("f64", ValueRepr::F64);
        check::<String>("String", ValueRepr::String);
        check::<()>("()", ValueRepr::Unit);
    }

    #[test]
    fn all_primitives_register_without_name_clashes() {
        let mut registry = TypeRegistry::new();
        registry.register::<bool>().unwrap();
        registry.register::<char>().unwrap();
        registry.register::<i8>().unwrap();
        registry.register::<i128>().unwrap();
        registry.register::<u64>().unwrap();
        registry.register::<f32>().unwrap();
        registry.register::<f64>().unwrap();
        registry.register::<String>().unwrap();
        registry.register::<()>().unwrap();
        assert_eq!(registry.iter().count(), 9);
    }

    #[test]
    fn set_value_checks_the_repr_and_stores_nothing_on_error() {
        let mut hp = 3_u32;
        assert_eq!(hp.set_value(ValueRef::U32(9)), Ok(()));
        let wrong = ValueError::WrongRepr {
            expected: ValueRepr::U32,
            found: ValueRepr::I32,
        };
        assert_eq!(hp.set_value(ValueRef::I32(1)), Err(wrong));
        assert_eq!(hp, 9);

        let mut name = String::from("old");
        name.set_value(ValueRef::String("Glutton")).unwrap();
        assert_eq!(name.value_ref(), Some(ValueRef::String("Glutton")));
    }

    #[test]
    fn apply_set_and_from_reflect_go_through_the_leaf() {
        let mut speed = 1.0_f64;
        speed.apply(&2.5_f64).unwrap();
        assert_eq!(speed, 2.5);
        let mismatch = ApplyError::TypeMismatch {
            expected: "f64",
            found: "u8",
        };
        assert_eq!(speed.apply(&1_u8), Err(mismatch));

        assert!(speed.set(Box::new(4.0_f64)).is_ok());
        let rejected = speed.set(Box::new(String::from("fast"))).unwrap_err();
        assert_eq!(rejected.value_ref(), Some(ValueRef::String("fast")));
        assert_eq!(speed, 4.0);

        assert_eq!(f64::from_reflect(&speed), Some(4.0));
        assert_eq!(u8::from_reflect(&speed), None);
    }

    #[test]
    fn clone_eq_and_kind_views() {
        let gold = 12_i64;
        let copy = gold.clone_boxed();
        assert_eq!(gold.reflect_eq(copy.as_reflect()), Some(true));
        assert_eq!(gold.reflect_eq(&13_i64), Some(false));
        assert_eq!(f32::NAN.reflect_eq(&f32::NAN), Some(false));
        assert!(matches!(gold.reflect_ref(), ReflectRef::Value(_)));
        assert_eq!(copy.into_any().downcast::<i64>().ok().map(|b| *b), Some(12));
    }

    #[test]
    fn typed_and_reflect_method_names_do_not_clash() {
        // Both traits are in scope; `u32::type_info()` must stay unambiguous (E0034).
        assert!(std::ptr::eq(u32::type_info(), 7_u32.reflect_type_info()));
        assert_eq!(
            7_u32.represented_type_info().map(TypeInfo::name),
            Some("u32")
        );
    }
}
