# Memory model

Every heap value (string, list, map, class instance) is **reference counted**. The compiler
inserts `retain` and `release` in MIR; users never write them.

All heap values share one header: `[refcount: i64][kind: i64]`. A refcount of -1 marks a static
value (string literals) that is never freed. The `kind` says what it is, so one `release`
function can free anything, including the items inside a list or the fields of an object.

| Kind | Layout after the header |
|---|---|
| string | `[length][bytes...]` |
| list | `[length][capacity][pointer to 8-byte items]`; a flag says whether the items are heap values |
| map | `[pointer to the runtime map]` (string keys, insertion order); same flag for values; a `WIDE` flag means each value is a value+flag pair for an optional scalar (ADR 0074) |
| class instance (also closures and `spawn` blocks) | `[refmask][weakmask][weak count][extra mask words past 64 slots][fields...]`, 8 bytes per field; the masks say which fields are heap and weak values |

## Rules (`crates/kode-mir/src/lower/mod.rs`)

1. A value is **owned** (we hold a reference) or **borrowed** (a variable, a literal, a field).
2. Storing in a variable, a field, a list or a map, or returning, takes ownership
   (`retain` if it was only borrowed).
3. Assigning to a variable first releases the old value. Variables start as `null`; releasing
   null is a no-op.
4. Every function has **one exit block** that releases all its heap variables. `return`
   jumps there, so no path can forget to release.
5. Parameters are borrowed. Callers keep ownership of what they pass.
6. Temporaries are released right after use.
7. **Errors:** if an error is raised while a temporary is alive, the error path releases it too
   (the lowering tracks the live temporaries as `pending`).
8. A collection or object that is being looped over is held in a hidden variable so it cannot
   be freed during the loop.
9. A wide map entry stores its optional scalar value and flag as two scalars; neither owns a
   reference, so writing or removing the entry never retains or releases the value. Map keys
   are always retained and released by the map.
10. At an `extern fn` boundary (ADR 0076), `ptr` and callback addresses are not reference
    counted. A `string` parameter is copied to a temporary NUL-terminated C buffer and freed
    after the call; Kode never takes ownership of a C pointer or returned C string.

## Checking it

The runtime counts live objects. `KODE_LEAK_CHECK=1` makes a program exit with code 3 if any
object is left at the end. `cargo test` sets it for every run-pass program.

## Known limits

- A variable lives until its function exits or it is re-assigned, not until its block ends.
- Reference counts are atomic in every program (`crates/kode-rt/src/object.rs`). The runtime
  cannot know which objects a program will hand to a task or a channel, so the mode cannot be
  chosen per object; a global "threads exist" switch let one thread read the count
  non-atomically while another updated it atomically, which is undefined behaviour.
- Two objects that point at each other with strong fields leak, because reference counting
  cannot see a cycle. Measured with `KODE_LEAK_CHECK=1`: a two-object cycle leaks 2 objects, a
  ring of 10,000 leaks 10,000 (`benchmarks/leaks/report.md`). `weak` fields (ADR 0038) let a
  back-link avoid the cycle; they do not collect a cycle already built from strong fields.
  An opt-in trial-deletion pass (`KODE_CYCLE_COLLECT=1`, ADR 0066) runs at exit and frees
  cycles among class instances in single-threaded programs; it is off by default and does
  not collect cycles through lists or maps.
  During destruction the last strong release holds `DROPPING` and a weak-credit guard, so a
  weak field that points to itself or a nested drop of a weak back-reference frees the shell
  exactly once.
- `Channel<T>` payloads are restricted at compile time to sendable values (`int`, `float`,
  `bool`, `string`, nested channels), so two tasks never share a mutable list, map or class
  (E0243, ADR 0057).
