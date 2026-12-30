//! Name resolution and type checking for Kode.
//!
//! Input: the AST. Output: `Checked`, which records the type of every
//! expression and the signature of every function, or a list of errors.

pub mod builtins;
mod check;
pub mod modules;
pub mod scope;
pub mod std_fns;
pub mod suggest;
pub mod types;

pub use check::{
    check, check_outcome, check_selective, CheckOutcome, Checked, ClassInfo, ConstVal, EnumInfo,
    ExternFnInfo, FieldInfo, FnSig, IfaceMethod, InterfaceInfo, ModuleInfo,
};
pub use types::{assignable, Type};
