# Current Memory Architecture

Kode uses explicit reference counting. Heap values share a two-word header containing an `i64` reference count and kind. Strings, lists, maps, class instances, tasks, channels and buffers use runtime destruction dispatch.

MIR lowering is the owner of reference operations. Checked MIR is lowered in `crates/kode-mir/src/lower/mod.rs`, with collection and object rules in `data.rs` and `stmt.rs`. MIR emits `Retain` and `Release` instructions. LLVM lowering translates them to runtime calls and does not infer ownership.

The runtime implementation is in `crates/kode-rt/src/object.rs`. Objects start with a count of one. Retain increments and release decrements. Reaching zero dispatches to a type-specific drop function.

Class instances use a 63-bit `i64` reference mask. The mask identifies heap-containing fields. A 64-field limit is now diagnosed before MIR lowering.

Strong cycles are not collected. Weak references are designed but not implemented. `KODE_LEAK_CHECK=1` enables process-end live-object counting.
