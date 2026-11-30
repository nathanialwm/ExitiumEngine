//! `type_info` and registry lookup benchmarks.
//!
//! Every inspector frame, MCP request and serializer call starts by finding a
//! type: by `TypeId` when it holds a value, by stable name when it reads text
//! or JSON. Each case does 1k lookups per iteration, cycling over the
//! registered primitives. It runs at 1k only: the registry holds a handful of
//! types that stay in cache, so 100k or 1M lookups would measure the same
//! per-lookup cost.
//!
//! Conventions are in `docs/benchmarks.md`.

use std::any::TypeId;
use std::hint::black_box;

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use exitium_reflect::{RegistryError, TypeRegistration, TypeRegistry, Typed};

const LOOKUPS: usize = 1_000;

fn primitives() -> Result<TypeRegistry, RegistryError> {
    let mut registry = TypeRegistry::new();
    registry.register::<bool>()?;
    registry.register::<u8>()?;
    registry.register::<u32>()?;
    registry.register::<i64>()?;
    registry.register::<u128>()?;
    registry.register::<f32>()?;
    registry.register::<f64>()?;
    registry.register::<String>()?;
    Ok(registry)
}

fn bench_registry(c: &mut Criterion) {
    let registry = primitives().expect("primitive names are unique");
    let ids: Vec<TypeId> = registry.iter().map(TypeRegistration::type_id).collect();
    let names: Vec<&str> = registry.iter().map(TypeRegistration::name).collect();
    let ids: Vec<TypeId> = (0..LOOKUPS).map(|i| ids[i % ids.len()]).collect();
    let names: Vec<&str> = (0..LOOKUPS).map(|i| names[i % names.len()]).collect();

    let mut group = c.benchmark_group("exitium_reflect/registry");
    group.throughput(Throughput::Elements(LOOKUPS as u64));
    group.bench_function(BenchmarkId::new("type_info", LOOKUPS), |b| {
        b.iter(|| {
            for _ in 0..LOOKUPS {
                black_box(u32::type_info());
            }
        });
    });
    group.bench_function(BenchmarkId::new("get", LOOKUPS), |b| {
        b.iter(|| {
            for &id in black_box(&ids) {
                black_box(registry.get(id));
            }
        });
    });
    group.bench_function(BenchmarkId::new("get_by_name", LOOKUPS), |b| {
        b.iter(|| {
            for &name in black_box(&names) {
                black_box(registry.get_by_name(name));
            }
        });
    });
    group.finish();
}

criterion_group!(benches, bench_registry);
criterion_main!(benches);
