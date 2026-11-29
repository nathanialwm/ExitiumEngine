# ADR-0011: One seeded RNG for sim and net: a hand-written PCG32 in `exitium_core`

- Status: accepted
- Date: 2026-11-29
- Issue: #144

## Context

Two planned crates need a seeded, reproducible random number generator:

- `exitium_sim` (SP13, #151): producers and offline catch-up with chance events, prestige rolls, and server-side validation of offline gains that must replay a seed ([roadmap](../specs/mvp-roadmap.md), the backend row and the "seeded RNG" dependency candidate).
- `exitium_net` ([net-server.md](../specs/net-server.md)): the link conditioner (loss, jitter, duplication, reordering) and the tests that use it must be repeatable, and a predicted game's RNG state must be small enough to snapshot per tick.

Constraints:

- **C1.** Leaf crates have no edge to each other, so `exitium_net` and `exitium_sim` cannot share code except through a foundation crate. If each wrote its own generator, the two would drift, and the backend's replay of a sim seed would need the sim's generator in a second place.
- **`exitium_core` reads no random source** ([its CLAUDE.md](../../crates/exitium_core/CLAUDE.md)): it is plain data. A seeded generator takes its seed from the caller, so it fits. Operating-system entropy (`getrandom`) stays out of it.
- INTERVIEW decision 10 (determinism is not required) means the generator is for **repeatable tests and validation within tolerance**, not for lockstep.
- A basic-level Rust reviewer must be able to read it. Roadmap "Dependency candidates": "a 20-line PCG avoids the dependency".
- `rand_pcg` 0.10.3 (MIT OR Apache-2.0) exists, but it pulls `rand_core`, and its `Lcg64Xsh32` is the same algorithm.

## Decision

1. **The generator is PCG-XSH-RR 64/32 (O'Neill), written by hand in `exitium_core::rng`.** No `rand`, `rand_core` or `rand_pcg` dependency. About 60 lines with docs.
2. **Public surface** (the issue that lands it owns the exact signatures):
   - `Pcg32 { state: u64, inc: u64 }` with `Pcg32::new(seed: u64, stream: u64)`, `next_u32`, `next_u64` (two outputs), `next_f32` and `next_f64` in `[0, 1)` (top bits, not a division of the full range), `gen_range_u32(bound)` (rejection sampling, no modulo bias), `chance(p: f64)`, `state()` and `from_parts(state, inc)` for snapshots, and `Clone + Copy + PartialEq + Eq + Debug`.
   - `SplitMix64` (`next_u64`) for expanding one `u64` seed into several independent seeds (one per client, one per system).
3. **The algorithm is pinned by golden vectors.** `Pcg32::new(42, 54)` must give `a15c02b7 7b47f409 ba1d3330 83d2f293 bfa4784b cbed606e` as its first six `next_u32` values. These are the reference implementation's demo values, and a scratch implementation matching them was checked on 2026-11-29. A change to the output stream is a format break for every recorded seed, so it needs a new ADR.
4. **Crates wrap it, never re-implement it.** A crate that needs the state in a reflected resource or component defines its own small newtype with the two `u64` fields (`exitium_net::NetRng`) and converts with `state()` and `from_parts`. `exitium_core` cannot derive `Reflect` (no edge to `exitium_reflect`).
5. **Not for security.** PCG is not cryptographic. Connect-token nonces and any secret come from the operating system through the crates that need them (`renetcode`, `exitium_save`), never from this generator. The module docs say so.
6. **Who lands it.** One narrow issue (`feat(core): Pcg32 and SplitMix64`) in `exitium_core`. `exitium_core` is depended on by every crate, so it runs alone at a lane boundary (roadmap R3), after intake 3 and before the first sim or net issue. SP13 (#151) cites this ADR and blocks its first sim issue on that one.

## Alternatives considered

- **`rand_pcg` (and `rand_core`).** Same algorithm, a maintained crate, but two more dependencies to justify for 60 lines, and a trait surface (`RngCore`, `SeedableRng`) that a basic-level reviewer does not need. The golden vectors give the same safety as the crate's own tests.
- **Each crate writes its own.** No `exitium_core` change, but the generators drift and the backend cannot replay a sim seed without the sim crate's code. It breaks the "shared with `exitium_sim`" requirement of #144.
- **A generator in `exitium_sim`, and `exitium_net` uses a different one.** Net's use is test-only, so it could use a throwaway `xorshift`. But the predicted-RNG case (a game keeps a `Pcg32` in a predicted component) needs the same type on both sides of a net link, and `exitium_net` cannot depend on `exitium_sim` (C1).
- **xoshiro256++ or SplitMix64 alone.** Faster or smaller, but PCG32's 8-byte state plus 8-byte stream is the smallest state with good statistical quality for per-tick snapshots, and its reference vectors are well known.
- **`getrandom` in `exitium_core`.** Rejected: it makes core read the OS, breaks reproducibility and needs a wasm feature flag.

## Consequences

- One reviewed 60-line module serves sim, net, tests and benches. A recorded seed replays on Windows, Linux and the web (pure integer arithmetic, no `std` randomness, no floats in the core step).
- `exitium_core` gains a file after being declared frozen. That is allowed by the roadmap (a narrow issue that runs alone), and it adds no dependency.
- A game that wants a different generator can bring its own. The engine only requires that state which must be replicated or predicted is plain data.
