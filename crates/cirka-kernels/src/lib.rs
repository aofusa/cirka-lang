//! cirka-kernels: element kinds, f16/bf16 conversion, GGML-compatible
//! quantization and the scalar reference kernels of the dense numeric arrays
//! (FEAT-0328, 19-dense-simd.md).
//!
//! The crate is `no_std`, allocates nothing, has no `unsafe` code and no
//! dependencies. The runtime (for its scalar path and for the ragged ends of
//! its SIMD kernels) and the MIR interpreter both call it, so the scalar
//! results are identical on every path (19-dense-simd.md §8.7).
//!
//! Conventions shared by every function:
//!
//! - Arrays are byte slices holding the elements in their stored form: `f32`,
//!   `f16` and `bf16` little-endian, `i8`/`u8`/`i32` two's complement
//!   little-endian, and the `Q4_0`/`Q8_0` blocks of GGML. Working on bytes
//!   needs no alignment and no `unsafe`.
//! - Lengths are element counts. A slice may be longer than the extent a call
//!   needs; only the leading part is used. A shorter slice is
//!   `KernelError::OutOfBounds`, and no function panics on any input.
//! - The argument checks of the runtime's entry points that need no address
//!   are in [`check`], which the MIR interpreter calls too.
//! - The scalar kernels are the reference: they follow the summation order of
//!   19-dense-simd.md §7.2 exactly, and they never use fused multiply-add.

#![no_std]
#![forbid(unsafe_code)]

#[cfg(test)]
#[macro_use]
extern crate std;

mod bytes;
pub mod check;
pub mod elem;
pub mod error;
pub mod half;
pub mod kernels;
pub mod kind;
pub mod math;
pub mod quant;

pub use error::KernelError;
pub use kind::ElemKind;

#[cfg(test)]
mod tests;
