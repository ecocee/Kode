//! Linking a Kode object file with the runtime archive.
//!
//! Code generation lives in `kode-llvm`: it turns MIR into textual LLVM IR and
//! asks clang for an object. This crate only knows how to hand that object and
//! the runtime to the platform C compiler, which is the linker driver Kode uses
//! on every supported platform.

mod link;

pub use link::{cc_program, link, link_for, link_for_with, link_objects_for_with};
mod wasm;
pub use wasm::link_wasm;

/// Force `std::process` to start children through fork/exec instead of its
/// `posix_spawn` fast path. One implementation, in `kode-toolchain`, because
/// every tool this project starts needs it.
pub use kode_toolchain::force_fork_exec;
