//! Dense numeric arrays (19-dense-simd.md): the `DENSE` object and the
//! `cirka_dense_*` entry points.
//!
//! - `object`: the layout (data on a 64-byte boundary inside the object, or
//!   external storage held by an owner), allocation, copies and the test of
//!   writability (§5).
//! - `abi`: the C entry points (§8.2). Each checks every argument before it
//!   touches data (§8.3) and then calls the scalar kernels of
//!   `cirka-kernels` on checked byte slices.
//!
//! - `cpu`: the choice of the kernels, made once at the first kernel call
//!   (§8.4).
//!
//! Only the entry points refer to the kernels and the detection (§8.8): nothing at start-up,
//! in the release of objects or elsewhere in the runtime does, so a program
//! that uses no dense array links none of them.

pub mod abi;
pub mod cpu;
pub mod object;

#[cfg(test)]
mod tests;
