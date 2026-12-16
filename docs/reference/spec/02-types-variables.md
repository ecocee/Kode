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

```
name = "Asha"          # the first assignment declares it; the type is fixed
age: int = 30          # with an explicit type
age = age + 1          # assigning again changes it
age += 1               # also -=  *=  /=  %=
```

- **Block scope.** A variable lives until the end of the block (`{ }`) where it was first assigned.
  Assigning to a name from an outer block changes that variable; it does not create a new one.
- A variable keeps the type of its first value (E0202).
- Unused variables give warning W0001. Names starting with `_` are exempt.
- A `for` loop variable belongs to the loop.

## Constants

```
const LIMIT = 100
const PI = 3.14159
```

A constant is a plain literal value, can be used anywhere, and cannot be changed (E0312).
