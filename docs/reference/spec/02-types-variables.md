# 2. Types, variables, constants

| Type | Meaning |
|---|---|
| `int` | 64-bit signed integer. `+ - *` and unary `-` trap on overflow; use `wrapping_*` or `saturating_*` for defined wrap or clamp behavior. |
| `float` | 64-bit IEEE decimal. Prints like `3.0`, `0.5`. |
| `bool` | `true` or `false` |
| `string` | immutable UTF-8 text, reference counted |
| `bytes` | a buffer of `n` bytes from `bytes(n)`; `size()`, `get(i)`, `set(i, v)` (ADR 0043) |
| `StringBuilder` | a growable text buffer from `StringBuilder()`; `push(s)`, `build()` (ADR 0044) |

Numbers never convert automatically. Use `int(x)` and `float(x)`; mixing them is E0210.

A `bytes` value is reference counted, is not printable, and is not a `[int]`: `get(i)`
returns an `int` in `0..=255` and `set(i, v)` rejects anything else. `bytes` is not a
class, so only the builtin creates one.

A `StringBuilder` is reference counted and not printable either: `push(s)` appends a
string and `build()` returns everything pushed so far as a new string, leaving the
builder usable for more pushes. It exists because `text = text + line` copies the whole
text on every line.

## Variables

```kode
name = "Asha"          // the first assignment declares it; the type is fixed
age: int = 30          // with an explicit type
age = age + 1          // assigning again changes it
age += 1               // also -=  *=  /=  %=
```

- **Block scope.** A variable lives until the end of the block (`{ }`) where it was first assigned.
  Assigning to a name from an outer block changes that variable; it does not create a new one.
- A variable keeps the type of its first value (E0202).
- Unused variables give warning W0001. Names starting with `_` are exempt.
- A `for` loop variable belongs to the loop.

## Compile-time functions

```kode
const fn double(x: int) -> int => x * 2
const fn fact(n: int) -> int {
    if n <= 1 {
        return 1
    }
    return n * fact(n - 1)
}

const ANSWER = double(21)
const SIX = fact(3)
```

- A `const fn` takes and returns `int`, `float`, `bool` or `string`, and must return a value.
- It may use scalars, `if`, `while`, `return`, `break`, `continue`, local assignment and calls to other `const fn`s.
- I/O, allocation, classes, lists, maps, built-ins and ordinary function calls are E0424.
- Integer evaluation is checked (E0315), a zero divisor is E0425, and evaluation has a step limit of 100,000 and a call-depth limit of 64 (E0425).
- A `const fn` with type parameters is E0426. A `const fn` is also callable at run time.

## Constants

```kode
const LIMIT = 100
const PI = 3.14159
```

A constant is evaluated at compile time. It accepts a literal, scalar arithmetic, and calls to `const fn` functions (ADR 0061); it can be used anywhere and cannot be changed (E0312). A non-constant initialiser is E0307.
