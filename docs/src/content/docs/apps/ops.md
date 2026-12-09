---
title: Ops
description: "The inside of <px>-ops, one folder per op family, kernels in kernels/, variants beside the original."
---

`<px>-ops` holds the app's operations, written once in CubeCL so they run on any GPU (CUDA, ROCm,
Metal, Vulkan, WebGPU) or the CPU. It is a `lib` crate: no files, no contract, no engine.
`<px>-pipeline` describes these ops to the contract, and readers live in `<px>-formats`.

## One folder per family

```text
<px>-ops/src/
├── lib.rs                  re-exports the families; the crate's docs
├── error.rs
├── autotune.rs             tuned launch choices, pinned in tests
├── test_support.rs         shared test data and tolerances
└── <family>/               filter/, peaks/, resampler/, …
    ├── mod.rs              the public API and the variant selector
    ├── host.rs             the CPU reference: the truth every test compares against
    ├── device.rs           the launches: buffers, launch geometry, calls into kernels/
    ├── <variant>.rs        an optimized version, beside the original
    ├── kernels/
    │   ├── mod.rs          lists the kernels
    │   └── <kernel>.rs     one #[cube] function, or one tight family, per file
    └── <sub-family>/       the same shape again when a family grows (filter/fir/, filter/iir/)
```

For example, dsp-kitchen's `peaks/` has `mod.rs`, `host.rs`, `device.rs`, `exclusive.rs` (a
variant) and `kernels/candidates.rs`.

### `mod.rs`: the public API

The shape, simplified (dsp-kitchen's `peaks/mod.rs` is the real thing):

```rust
//! Peak finding, as `scipy.signal.find_peaks`.

mod device;      // find_peak_candidates: launches kernels/candidates.rs
pub mod exclusive; // a variant: locally exclusive distance (chunk-exact)
mod host;        // find_peaks: the CPU reference
pub mod kernels;

pub use device::{find_peak_candidates, find_peak_candidates_on_device};
pub use exclusive::locally_exclusive;
pub use host::{DistanceRule, PeakOptions, Peaks, find_peaks, select_by_distance};

// host.rs: which rule `distance` follows. The original is the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DistanceRule {
    #[default]
    Scipy,            // scipy's _select_by_peak_distance
    LocallyExclusive, // SpikeInterface's locally_exclusive: chunked equals whole
}
```

### `kernels/<kernel>.rs`: the device code

```rust
use cubecl::prelude::*;

/// Whether sample `t` of the row starting at `row` is a local maximum at or above `height`.
#[cube]
fn is_candidate<F: Float>(trace: &[F], row: u32, t: u32, height: F) -> bool {
    let v = trace[(row + t) as usize];
    let prev = trace[(row + t - 1u32) as usize];
    let next = trace[(row + t + 1u32) as usize];
    v >= height && prev < v && v >= next
}

/// Counts the candidates of each (block, channel) unit.
#[cube(launch)]
pub fn count_peak_candidates_kernel<F: Float>(trace: &[F], heights: &[F], block_counts: &mut [u32] /* … */) {
    // one unit per (block, channel), calling is_candidate over its samples
}
```

## Rules

- **Kernels go in `kernels/`**, one file per kernel function. Never a flat `kernels.rs`, and never
  kernels mixed into `device.rs`.
- **An optimized version is a new file** beside the original. It gets a `Variant` name (parsed from
  text for the CLI, Python and JSON) and an accuracy test against `host.rs`. Never add an `if`
  branch inside the original.
- **`Auto` picks the new version only where it was measured** faster and at least as accurate.
  For clustering and statistics, accuracy means the labels, the likelihood or inertia, and a real
  validation dataset.
- **Any dtype in, any unit.** An op does not assume `int16` or microvolts. It converts at the step
  that needs it.
- **Ops never write to their input.** A derived result is a new array.
- **The CPU reference stays.** `host.rs` is how a GPU result is checked, and it is the fallback
  where no device is available.

In an app made from kitchen-template, `cargo xtask new-op <family> [name]` writes this shape:
`mod.rs`, `host.rs`, `device.rs` and `kernels/`.
