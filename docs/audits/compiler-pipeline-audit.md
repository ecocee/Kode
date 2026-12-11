# Kode compiler pipeline audit (snapshot)

**Audit date:** 9 December 2026

## Executive Verdict

| Question | Verdict |
|---|---|
| Is Kode a Clang wrapper? | **No.** Clang is an external code-generation/linking tool used in some installation layouts. It never receives Kode source and is not Kode's lexer, parser, type checker, or MIR implementation. |
| Is Kode an independent compiler using LLVM? | **Yes.** Kode has an independent front end, semantic checker, MIR, memory-management lowering, runtime ABI, and textual LLVM IR emitter. LLVM or LLVM-compatible tools lower that IR to native objects. |
| Are `.kode` files translated to C/C++? | **No evidence of C/C++ translation.** Kode emits LLVM IR directly. |
| Does Kode use LLVM libraries/APIs? | **Yes, in the managed SDK path, through the LLVM C API.** The Rust compiler does not link LLVM libraries directly. |
| Are LLVM libraries Rust dependencies? | **No.** There is no `llvm-sys`, `inkwell`, or equivalent Cargo dependency. |
| Does Kode require Clang? | **It depends on installation/layout:** source checkouts and published single-binary releases commonly require external Clang 15+; managed SDKs use `kode-codegen` plus LLVM C API and LLD instead. |
| Does Kode require a C linker? | **Yes or indirectly, depending on layout.** System builds use `cc`, `gcc`, or clang as a linker driver; managed SDK builds use bundled LLD. |

## Complete Compilation Pipeline

### 1. CLI dispatch

The `kode` executable starts in `crates/kode-cli/src/main.rs`.

Relevant flow:

- Argument dispatch: `run_command`
- Front end: `front_end`
- MIR lowering: `kode_mir::lower`
- MIR verification: `kode_mir::verify::verify`
- LLVM IR/object generation: `object_for`
- Linking: `link_runtime`

`crates/kode-cli/src/compile.rs:29` implements `front_end`:

```rust
let loaded = crate::driver::load(Path::new(file));
let checked = kode_sema::check(...);
```

### 2. Module loading and source reading

`crates/kode-cli/src/driver.rs:load_with`:

- Finds packages and dependencies.
- Reads source files.
- Loads imported modules recursively.
- Builds a combined AST and source map.
- Prevents import cycles.

This is independent Kode implementation.

### 3. Independent lexer

`crates/kode-syntax/src/lib.rs:parse_source` is the front-end entry:

```rust
let tokens = lexer::lex(src)?;
parser::parse(tokens)
```

The lexer is independently implemented in `crates/kode-syntax/src/lexer.rs`.

Examples of independent lexical handling:

- Kode keywords.
- Kode operators.
- Strings and interpolated string holes.
- Integer and float literals.
- Stable lexing diagnostics.
- BOM handling.

No Clang or LLVM lexer is involved.

### 4. Independent parser

The recursive-descent/Pratt parser is in:

- `crates/kode-syntax/src/parser/mod.rs`
- `crates/kode-syntax/src/parser/expr.rs`
- `crates/kode-syntax/src/parser/stmt.rs`
- `crates/kode-syntax/src/parser/item.rs`

It constructs Kode-specific AST types under `crates/kode-syntax/src/ast/`.

It also has independent recursion-depth limits and parser diagnostics.

### 5. Independent semantic/type analysis

The semantic entry point is:

- `crates/kode-sema/src/check/mod.rs`
- Function: `check(program, modules)`

The process independently performs:

- Symbol collection.
- Function and method signatures.
- Expression typing.
- Class, enum, interface, and module handling.
- Generic instantiation.
- Throw analysis.
- Warnings and diagnostics.
- Monomorphized function bodies.

The type model is in `crates/kode-sema/src/types.rs`, with types such as:

- `Int`
- `Float`
- `Bool`
- `Str`
- `Bytes`
- `Builder`
- `List`
- `Map`
- `Class`
- `Interface`
- `Enum`
- `Task`
- `Channel`
- `Fn`

This is not Clang’s type system.

### 6. Independent diagnostics

`crates/kode-diagnostics/src/diagnostic.rs` defines Kode’s:

- Stable diagnostic codes such as `E0201`.
- Severity.
- Source spans.
- Hints.
- Human-readable rendering.
- JSON rendering.

Diagnostics are independent of LLVM and Clang, although LLVM or LLVM-compatible tools may additionally report backend IR or target errors at the final stage.

### 7. Independent MIR lowering

The AST-to-MIR lowering begins in `crates/kode-mir/src/lower/mod.rs:lower`.

It independently implements:

- Kode function lowering.
- Top-level statements.
- Closures and function values.
- Dispatch tables.
- Generic instantiations.
- Exception/error paths.
- Reference-count retain/release rules.
- List, map, buffer, object, task, and channel lowering.

The MIR instruction model is defined in `crates/kode-mir/src/ir.rs`.

Independent MIR optimizations are in `crates/kode-mir/src/opt.rs`, including:

- Call inlining.
- Reference-count elimination.
- If-conversion.

MIR is verified before backend emission by `kode_mir::verify::verify`.

### 8. Independent LLVM IR generation

`crates/kode-llvm/src/lower.rs:emit_for` lowers MIR to textual LLVM IR.

Verified features of this stage include:

- Target triple and data-layout emission.
- Static string constants.
- Runtime function declarations.
- Kode function definitions.
- Entry-point `main`.
- Runtime initialization and finalization calls.
- Arithmetic, comparisons, branches, calls, loads/stores, and reference-count operations.

The crate contract is explicit in `crates/kode-llvm/src/lib.rs`:

- It reads only `MirProgram`.
- It does not read AST or semantic AST objects.
- It emits `.ll` textual LLVM IR.
- It writes no C or C++ source.

This is genuine LLVM IR generation, implemented as Rust string emission rather than through LLVM API objects.

### 9. LLVM object-generation stage

Two code-generation paths exist.

#### A. System/Clang path

`crates/kode-llvm/src/clang.rs:compile_ir_for`:

1. Writes the generated IR to a temporary `.ll` file.
2. Resolves a code-generation tool.
3. Runs it as an external process.
4. Reads the resulting object file.

For a system Clang, `crates/kode-toolchain/src/codegen.rs` invokes it with arguments equivalent to:

```text
-O2 -c -fPIC [-target <triple>] input.ll -o output.o
```

Clang receives **LLVM IR**, not `.kode` source.

Therefore, in this path:

- Clang is used as an LLVM IR assembler/optimizer/target-code generator.
- It is not used as Kode’s frontend.
- Kode does not translate `.kode` to C/C++ for Clang.
- Clang is not a required Rust library dependency.

#### B. Managed LLVM C-API path

The repository contains `tools/kode-codegen/kode-codegen.c`.

This standalone C tool directly uses the LLVM C API:

- `LLVMParseIRInContext`
- `LLVMVerifyModule`
- `LLVMCreateTargetMachine`
- `LLVMRunPasses`
- `LLVMTargetMachineEmitToFile`

This path does not invoke Clang.

The tool is deliberately built against LLVM 21, X86, and AArch64:

- `tools/llvm/build.sh`
- `tools/kode-codegen/build.sh`
- `tools/kode-codegen/kode-codegen.c`

The LLVM build explicitly disables Clang:

- `tools/llvm/build.sh:15`: “no Clang”

The SDK packaging copies `kode-codegen` and LLD but not Clang:

- `tools/sdk/package.sh:100-124`

### 10. Linking

`crates/kode-link/src/link.rs:link_for`:

- Writes the object file.
- Resolves a linker.
- Links against the Kode runtime archive.
- Writes the executable.
- Optionally strips symbols.

System linking is handled by:

- `cc` on macOS/Linux.
- `gcc` on Windows/MinGW.
- An explicit `KODE_CC` or `CC` override.
- Bundled LLD in a managed SDK.

`crates/kode-toolchain/src/linker.rs:resolve_for` performs linker resolution.

This stage can indirectly involve Clang when `cc` is a Clang symlink or alias, but Clang is acting as a linker driver rather than compiling Kode source or frontend syntax.

### 11. Runtime integration and executable generation

The runtime is independently implemented in Rust in `crates/kode-rt/src/`.

It exposes ABI functions through `extern "C"` and `#[no_mangle]`, for example:

- `kode_retain`
- `kode_release`
- `kode_str_concat`
- `kode_list_*`
- `kode_map_*`
- `kode_obj_*`
- `kode_http_*`
- `kode_pg_*`

The runtime archive is embedded into the compiler during the Rust build:

- `crates/kode-cli/build.rs`
- `include_bytes!` in `crates/kode-cli/src/main.rs`

The linker receives:

- The generated object.
- `libkode_rt_core.a`.
- Optionally `libkode_rt_net.a`.

This is a native executable pipeline. It does not create a script, VM payload, or interpreter bundle.

## Independent Language Implementation

The repository independently implements:

| Component | Independent implementation |
|---|---|
| Syntax | `kode-syntax` lexer, parser, AST |
| Type system | `kode-sema`, `types.rs`, `check/` |
| Diagnostics | `kode-diagnostics` |
| Standard-library signatures | `kode-sema/src/std_fns.rs` |
| MIR | `kode-mir` |
| Memory model | MIR retain/release lowering and runtime RC implementation |
| Runtime | `kode-rt` in Rust |
| Collections/classes/errors/tasks | MIR lowering plus runtime ABI |
| Optimization | `kode-mir/src/opt.rs` |
| Target selection | `kode-target` |
| LLVM IR emission | `kode-llvm/src/lower.rs` |
| Managed LLVM backend | `kode-codegen.c` using LLVM C API |
| Linking | `kode-link` and `kode-toolchain` |

## Clang and Indirect Dependency Assessment

### Direct Clang dependencies

A direct external-Clang dependency exists in:

- `crates/kode-llvm/src/clang.rs`
- `crates/kode-toolchain/src/codegen.rs`

`KODE_CLANG`, `CLANG`, PATH, and bundled Clang are all handled there.

### Indirect or alternative dependencies

- Published/source-checkout builds commonly require Clang or an LLVM-capable `KODE_CLANG` override.
- Linking may require `cc`, GCC, Clang, or LLD.
- macOS native linking depends on Apple SDK/TAPI content.
- Windows builds depend on MinGW or the configured linker toolchain.
- Managed SDK builds replace Clang and `cc` with `kode-codegen` and LLD.

### Hidden Clang usage

No hidden use was found that parses Kode source or translates Kode to C/C++.

Remaining build-script Clang-adjacent usage consists of:

- Using `CC`/`cc` to compile `kode-codegen.c`.
- Using a C compiler for runtime/archive probes.
- Using system `cc` as the executable linker.
- CI/setup scripts explicitly installing Clang and a C linker.

These are toolchain dependencies, not evidence of Clang compiling Kode language code.

## Public Claims Ecocee Can Confidently Make

Ecocee can accurately state:

1. “Kode is a statically typed language implemented as a Rust compiler.”
2. “Kode has an independent lexer, parser, type checker, MIR, runtime, and diagnostics system.”
3. “Kode lowers checked MIR to textual LLVM IR.”
4. “Kode is compiled to native machine code.”
5. “In source/single-binary installations, LLVM object generation may be delegated to Clang.”
6. “Clang receives LLVM IR, not Kode source.”
7. “No C or C++ frontend or source-to-C translation stage exists in the audited pipeline.”
8. “Managed SDK installations can use `kode-codegen`, LLVM C API, and LLD without Clang.”
9. “The Rust compiler process itself does not link `llvm-sys`, `inkwell`, or LLVM Rust bindings.”
10. “Native linking may still require a platform C linker or bundled LLD.”

Claims that should be phrased carefully:

- “No LLVM dependency” — false; LLVM or LLVM-compatible tooling is required for native code generation.
- “No external toolchain dependency” — false for published/source checkouts; LLVM, Clang, GCC, or LLD and platform libraries may be involved.
- “Zero Clang usage” — false for the common system-toolchain path, although false for the managed SDK path.
- “Clang is the Kode frontend” — false.
- “Kode generates C” — false.
- “Kode embeds LLVM into the Rust compiler” — false; LLVM is external or delivered as a separate managed component.
