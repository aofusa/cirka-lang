//! cirka-mir: the MIR (06-ir.md §2), its text format, ownership verifier,
//! reference interpreter, bytecode VM, Perceus passes and the Core → MIR
//! lowering.

pub mod big;
pub mod borrow;
pub mod bounds;
pub mod bytecode;
#[allow(unsafe_code)] // The interpreter's FFI boundary (see the module comment).
pub mod ffi;
pub mod interp;
pub mod ir;
pub mod lower;
pub mod parse;
pub mod perceus;
pub mod print;
pub mod reuse;
pub mod uniq;
pub mod unwind;
pub mod verify;

pub use cirka_core::{
    CAgg, CLongUse, CModelInt, CSig, CTy, CType, CTypes, Export, ExternKind, Pass, Piece,
};
pub use interp::{
    Io, RunError, RunMode, Streams, execute, execute_linked, execute_with, execute_with_stack, vm,
};
pub use ir::*;
pub use parse::parse;
pub use print::print_module;

#[cfg(test)]
mod guard_tests;
#[cfg(test)]
mod tests;
