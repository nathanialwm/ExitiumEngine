//! [`TypeRegistry`]: the runtime table of reflected types, keyed by `TypeId`
//! and by stable name, plus the [`TypeData`] other crates attach to them.
//!
//! Registration is explicit (`registry.register::<Wallet>()`): link-time
//! auto-registration fails on wasm and is hidden magic. All game types are
//! registered while the app is built; after that the registry is only read,
//! through the shared [`AppTypeRegistry`].

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use crate::info::{FieldInfo, TypeInfo, VariantInfo};
use crate::reflect::{FromReflect, Reflect, Typed};
use crate::schema::{SchemaError, resolve_transparent};

/// Behavior attached to a registered type without `exitium_reflect` knowing
/// it (`ReflectDefault` here, `ReflectComponent` in `exitium_ecs`).
pub trait TypeData: Any + Send + Sync {}

/// Builds a [`TypeData`] for the type `T`.
pub trait FromType<T> {
    fn from_type() -> Self;
}

/// How a type registers itself. The derive implements it; so do the built-in
/// impls in this crate.
pub trait GetTypeRegistration: Typed {
    /// The type's info plus the type data it always carries.
    fn get_type_registration() -> TypeRegistration;
    /// Registers every type reachable from this one's fields, items, keys and
    /// values, so registering `Vec<Wallet>` also registers `Wallet`.
    fn register_type_dependencies(registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        let _ = registry;
        Ok(())
    }
}

/// One registered type: its info and its type data.
pub struct TypeRegistration {
    info: &'static TypeInfo,
    /// A handful of entries at most, so a linear scan beats a map.
    data: Vec<(TypeId, Box<dyn TypeData>)>,
}

impl TypeRegistration {
    /// A registration of `T` with no type data yet.
    pub fn of<T: Typed>() -> Self {
        Self {
            info: T::type_info(),
            data: Vec::new(),
        }
    }

    pub fn info(&self) -> &'static TypeInfo {
        self.info
    }

    pub fn type_id(&self) -> TypeId {
        self.info.type_id()
    }

    pub fn name(&self) -> &'static str {
        self.info.name()
    }

    /// Adds `data`, replacing any earlier data of the same type.
    pub fn insert_data<D: TypeData>(&mut self, data: D) {
        let id = TypeId::of::<D>();
        self.data.retain(|(existing, _)| *existing != id);
        self.data.push((id, Box::new(data)));
    }

    pub fn data<D: TypeData>(&self) -> Option<&D> {
        let (_, data) = self.data.iter().find(|(id, _)| *id == TypeId::of::<D>())?;
        let data: &dyn Any = data.as_ref();
        data.downcast_ref()
    }
}

/// The table of registered types. An ordinary struct, so `Send + Sync`;
/// share it through [`AppTypeRegistry`].
#[derive(Default)]
pub struct TypeRegistry {
    by_id: HashMap<TypeId, TypeRegistration>,
    by_name: HashMap<&'static str, TypeId>,
}

impl TypeRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `T` and the types it reaches. Registering the same type
    /// again is a no-op. Stops at the first error; earlier registrations stay.
    ///
    /// # Errors
    ///
    /// [`RegistryError::DuplicateName`] when another type already uses `T`'s
    /// stable name, [`RegistryError::InvalidAttribute`] for a `range` on a
    /// non-numeric field, and [`RegistryError::Schema`] for a transparent cycle.
    pub fn register<T: GetTypeRegistration>(&mut self) -> Result<(), RegistryError> {
        if self.by_id.contains_key(&TypeId::of::<T>()) {
            return Ok(());
        }
        self.add(T::get_type_registration())?;
        T::register_type_dependencies(self)
    }

    fn add(&mut self, registration: TypeRegistration) -> Result<(), RegistryError> {
        let info = registration.info;
        if self.by_id.contains_key(&info.type_id()) {
            return Ok(());
        }
        if self.by_name.contains_key(info.name()) {
            return Err(RegistryError::DuplicateName { name: info.name() });
        }
        resolve_transparent(info)?;
        check_ranges(info)?;
        self.by_name.insert(info.name(), info.type_id());
        self.by_id.insert(info.type_id(), registration);
        Ok(())
    }

    /// Attaches `D` to the already registered `T`, replacing any earlier `D`.
    ///
    /// # Errors
    ///
    /// [`RegistryError::NotRegistered`] if `T` is not registered.
    pub fn register_type_data<T: Reflect, D: TypeData + FromType<T>>(
        &mut self,
    ) -> Result<(), RegistryError> {
        let type_id = TypeId::of::<T>();
        let registration = self
            .by_id
            .get_mut(&type_id)
            .ok_or(RegistryError::NotRegistered { type_id })?;
        registration.insert_data(D::from_type());
        Ok(())
    }

    pub fn get(&self, type_id: TypeId) -> Option<&TypeRegistration> {
        self.by_id.get(&type_id)
    }

    pub fn get_by_name(&self, stable_name: &str) -> Option<&TypeRegistration> {
        self.get(*self.by_name.get(stable_name)?)
    }

    pub fn type_data<D: TypeData>(&self, type_id: TypeId) -> Option<&D> {
        self.get(type_id)?.data()
    }

    /// Every registration, in no particular order.
    pub fn iter(&self) -> impl Iterator<Item = &TypeRegistration> {
        self.by_id.values()
    }
}

/// Rejects `range` on a field whose type, after resolving `transparent`
/// wrappers, is not an integer or float `Value`.
fn check_ranges(info: &'static TypeInfo) -> Result<(), RegistryError> {
    let (fields, variants): (&[FieldInfo], &[VariantInfo]) = match info {
        TypeInfo::Struct(info) => (&info.fields, &[]),
        TypeInfo::TupleStruct(info) => (&info.fields, &[]),
        TypeInfo::Enum(info) => (&[], &info.variants),
        _ => (&[], &[]),
    };
    let variant_fields = variants.iter().flat_map(|variant| variant.fields.iter());
    for field in fields.iter().chain(variant_fields) {
        if field.attrs.range.is_none() {
            continue;
        }
        let target = resolve_transparent(field.ty.info())?;
        if !matches!(target, TypeInfo::Value(value) if value.repr.is_numeric()) {
            return Err(RegistryError::InvalidAttribute {
                type_name: info.name(),
                field: field.name,
                attribute: "range",
            });
        }
    }
    Ok(())
}

/// Why a registration failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryError {
    /// A different type already registered this stable name.
    DuplicateName {
        name: &'static str,
    },
    /// An attribute that is not legal on this field's type.
    InvalidAttribute {
        type_name: &'static str,
        field: &'static str,
        attribute: &'static str,
    },
    /// Type data was added for a type that was never registered.
    NotRegistered {
        type_id: TypeId,
    },
    Schema(SchemaError),
}

impl From<SchemaError> for RegistryError {
    fn from(err: SchemaError) -> Self {
        Self::Schema(err)
    }
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateName { name } => {
                write!(f, "another type is already registered as {name}")
            }
            Self::InvalidAttribute {
                type_name,
                field,
                attribute,
            } => write!(f, "`{attribute}` is not valid on {type_name}.{field}"),
            Self::NotRegistered { type_id } => {
                write!(f, "{type_id:?} must be registered before its type data")
            }
            Self::Schema(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for RegistryError {}

/// The registry shared by every subsystem: clone the `Arc`, then take one
/// guard per operation. Never take a second read guard while holding one:
/// `RwLock` may block it behind a queued writer, which would deadlock.
#[derive(Clone, Default)]
pub struct AppTypeRegistry(pub Arc<RwLock<TypeRegistry>>);

impl AppTypeRegistry {
    /// A poisoned lock is still read: every registry write leaves the
    /// registry consistent, so a panic elsewhere cannot corrupt it.
    pub fn read(&self) -> RwLockReadGuard<'_, TypeRegistry> {
        self.0.read().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn write(&self) -> RwLockWriteGuard<'_, TypeRegistry> {
        self.0.write().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Builds a default value of the type, boxed. Registered by `#[reflect(Default)]`.
#[derive(Clone, Copy)]
pub struct ReflectDefault {
    default: fn() -> Box<dyn Reflect>,
}

impl ReflectDefault {
    pub fn default(&self) -> Box<dyn Reflect> {
        (self.default)()
    }
}

impl<T: Reflect + Default> FromType<T> for ReflectDefault {
    fn from_type() -> Self {
        Self {
            default: || Box::new(T::default()),
        }
    }
}

impl TypeData for ReflectDefault {}

/// Builds the concrete type from any reflected value (the last step of
/// deserialization). Every reflected type registers it.
#[derive(Clone, Copy)]
pub struct ReflectFromReflect {
    from_reflect: fn(&dyn Reflect) -> Option<Box<dyn Reflect>>,
}

impl ReflectFromReflect {
    pub fn from_reflect(&self, value: &dyn Reflect) -> Option<Box<dyn Reflect>> {
        (self.from_reflect)(value)
    }
}

impl<T: FromReflect> FromType<T> for ReflectFromReflect {
    fn from_type() -> Self {
        Self {
            from_reflect: |value| Some(Box::new(T::from_reflect(value)?)),
        }
    }
}

impl TypeData for ReflectFromReflect {}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;

    use super::*;
    use crate::attributes::{Attributes, Range};
    use crate::info::{StructInfo, TupleStructInfo, TypeMeta, TypeRef, ValueInfo, ValueRepr};
    use crate::reflect::ValueRef;

    /// Registers a hand-built `info`, as a derive would, with no Rust type behind it.
    fn add_info(registry: &mut TypeRegistry, info: TypeInfo) -> Result<(), RegistryError> {
        let info = Box::leak(Box::new(info));
        registry.add(TypeRegistration {
            info,
            data: Vec::new(),
        })
    }

    fn field(name: &'static str, ty: TypeRef, range: Option<Range>) -> FieldInfo {
        let attrs = Attributes {
            range,
            ..Attributes::default()
        };
        FieldInfo {
            name,
            index: 0,
            ty,
            docs: "",
            attrs,
        }
    }

    #[test]
    fn register_and_look_up_by_id_and_name() {
        let mut registry = TypeRegistry::new();
        registry.register::<u32>().unwrap();
        registry.register::<String>().unwrap();
        registry.register::<u32>().unwrap();

        let by_id = registry.get(TypeId::of::<u32>()).unwrap();
        assert_eq!(by_id.name(), "u32");
        assert!(std::ptr::eq(by_id.info(), u32::type_info()));
        let by_name = registry.get_by_name("String").unwrap();
        assert_eq!(by_name.type_id(), TypeId::of::<String>());
        assert!(registry.get_by_name("f32").is_none());

        let mut names: Vec<_> = registry.iter().map(TypeRegistration::name).collect();
        names.sort_unstable();
        assert_eq!(names, ["String", "u32"]);
    }

    #[test]
    fn duplicate_name_is_an_error_whichever_registers_second() {
        struct Impostor;
        let impostor = || {
            TypeInfo::Value(ValueInfo {
                meta: TypeMeta::new::<Impostor>("u32"),
                repr: ValueRepr::U32,
            })
        };
        let duplicate = Err(RegistryError::DuplicateName { name: "u32" });

        let mut registry = TypeRegistry::new();
        registry.register::<u32>().unwrap();
        assert_eq!(add_info(&mut registry, impostor()), duplicate);

        let mut registry = TypeRegistry::new();
        add_info(&mut registry, impostor()).unwrap();
        assert_eq!(registry.register::<u32>(), duplicate);
        let kept = registry.get_by_name("u32").unwrap();
        assert_eq!(kept.type_id(), TypeId::of::<Impostor>());
        assert!(registry.get(TypeId::of::<u32>()).is_none());
    }

    #[test]
    fn transparent_cycle_is_a_schema_error() {
        struct Loop;
        fn loop_info() -> &'static TypeInfo {
            static INFO: OnceLock<TypeInfo> = OnceLock::new();
            INFO.get_or_init(|| {
                let inner = TypeRef::from_parts(TypeId::of::<Loop>(), loop_info);
                TypeInfo::TupleStruct(TupleStructInfo {
                    meta: TypeMeta::new::<Loop>("test::Loop"),
                    fields: Box::new([field("0", inner, None)]),
                    transparent: true,
                    is_tuple: false,
                })
            })
        }
        let mut registry = TypeRegistry::new();
        let result = registry.add(TypeRegistration {
            info: loop_info(),
            data: Vec::new(),
        });
        let cycle = SchemaError::TransparentCycle { name: "test::Loop" };
        assert_eq!(result, Err(RegistryError::Schema(cycle)));
        assert!(registry.get_by_name("test::Loop").is_none());
    }

    #[test]
    fn range_needs_a_numeric_value_after_transparent_wrappers() {
        struct Gold;
        struct Wallet;
        struct Label;
        fn gold_info() -> &'static TypeInfo {
            static INFO: OnceLock<TypeInfo> = OnceLock::new();
            INFO.get_or_init(|| {
                TypeInfo::TupleStruct(TupleStructInfo {
                    meta: TypeMeta::new::<Gold>("test::Gold"),
                    fields: Box::new([field("0", TypeRef::of::<f64>(), None)]),
                    transparent: true,
                    is_tuple: false,
                })
            })
        }
        let resolved = resolve_transparent(gold_info()).unwrap();
        assert!(std::ptr::eq(resolved, f64::type_info()));

        let range = Some(Range {
            min: 0.0,
            max: 100.0,
            step: None,
        });
        let gold = TypeRef::from_parts(TypeId::of::<Gold>(), gold_info);
        let wallet = TypeInfo::Struct(StructInfo {
            meta: TypeMeta::new::<Wallet>("test::Wallet"),
            fields: Box::new([field("gold", gold, range)]),
            transparent: false,
        });
        let label = TypeInfo::Struct(StructInfo {
            meta: TypeMeta::new::<Label>("test::Label"),
            fields: Box::new([field("text", TypeRef::of::<String>(), range)]),
            transparent: false,
        });

        let mut registry = TypeRegistry::new();
        add_info(&mut registry, wallet).unwrap();
        let invalid = RegistryError::InvalidAttribute {
            type_name: "test::Label",
            field: "text",
            attribute: "range",
        };
        assert_eq!(add_info(&mut registry, label), Err(invalid));
    }

    #[test]
    fn type_data_is_found_by_its_type() {
        struct Marker(u8);
        impl TypeData for Marker {}
        impl FromType<u32> for Marker {
            fn from_type() -> Self {
                Marker(7)
            }
        }
        let u32_id = TypeId::of::<u32>();
        let mut registry = TypeRegistry::new();
        let missing = Err(RegistryError::NotRegistered { type_id: u32_id });
        assert_eq!(registry.register_type_data::<u32, Marker>(), missing);

        registry.register::<u32>().unwrap();
        registry.register_type_data::<u32, Marker>().unwrap();
        assert_eq!(registry.type_data::<Marker>(u32_id).map(|m| m.0), Some(7));

        let default = registry.type_data::<ReflectDefault>(u32_id).unwrap();
        assert_eq!(default.default().value_ref(), Some(ValueRef::U32(0)));
        let from_reflect = registry.type_data::<ReflectFromReflect>(u32_id).unwrap();
        let built = from_reflect.from_reflect(&5_u32).unwrap();
        assert_eq!(built.value_ref(), Some(ValueRef::U32(5)));
        assert!(from_reflect.from_reflect(&5_i32).is_none());
        assert!(
            registry
                .type_data::<ReflectDefault>(TypeId::of::<f32>())
                .is_none()
        );
    }

    #[test]
    fn shared_types_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<TypeInfo>();
        assert_send_sync::<TypeRegistry>();
        assert_send_sync::<AppTypeRegistry>();
        assert_send_sync::<ReflectDefault>();
        assert_send_sync::<ReflectFromReflect>();
    }

    #[test]
    fn app_registry_is_shared_across_threads() {
        let app = AppTypeRegistry::default();
        app.write().register::<f32>().unwrap();
        let reader = app.clone();
        let name = std::thread::spawn(move || {
            let registry = reader.read();
            registry
                .get(TypeId::of::<f32>())
                .map(TypeRegistration::name)
        });
        assert_eq!(name.join().unwrap(), Some("f32"));
    }
}
