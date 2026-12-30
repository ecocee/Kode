# 10. Optionals and errors

## Optionals

```kode
class User {
    name: string
    nickname: string? = none
}

u: User? = none
print(u == none)
name = u?.name ?? "guest"       // ?. stops at none, ?? gives a default
first = u!                       // stop with an error if it is none
```

- `T?` can hold a value of type `T` or `none`. It works for `string`, lists, maps, classes,
  and for `int`, `float` and `bool`.
- `int?`, `float?` and `bool?` are stored as a pair (the value and a `present` flag): no boxing
  and no allocation. They work as a **local variable** and as a **class field** (ADR 0041): a
  field takes two slots, the value and the flag, and every read hands back the pair, so `??`,
  `!`, `== none` and narrowing behave as they do for a local. They also work as a parameter
  and as a return type: the pair travels across the call boxed (one reference, `null` for
  none), and the callee decodes it into the same two locals (ADR 0041). A **list** or a
  **map** of them works too: each item or value is a 16-byte value-and-flag pair (ADR 0058,
  ADR 0074). Closures capture them by value too: the pair is boxed in the capture slot
  (ADR 0072).
- A value that may be none cannot be used with `.` or passed where `T` is needed (E0220).
  Use `?.`, `??` or `!`.
- Narrowing: after `if x != none { ... }`, inside `while x != none { ... }`, and in the code
  after `if x == none { return }` (or `throw`), `x` has type `T` again. Narrowing ends at the
  end of the block, or at any assignment to `x`.
- `?.` works on fields whose type is a heap type (string, list, map, class), and on an
  optional-number field when the object itself may be none.
- `"${x}"` and `print(x)` on an optional number write the number or `none`.

```kode
n: int? = none
n = 5
print(n ?? 0, n == none, n! + 1)
if n != none {
    print(n * 2)          // narrowed to int inside the branch
}

ages: {string: int?} = {"asha": 30, "ravi": none}
print(ages["ravi"] ?? 0)
```

## Errors

```kode
fn parse(s: string) -> int {
    if s == "bad" {
        throw "not a number: ${s}"                // short for Error(message: ...)
    }
    if s == "neg" {
        throw Error(message: "negative", code: 7)
    }
    return 42
}

v = parse("bad") catch e {          // handle one expression
    print(e.message)
    -1                              // the value of the catch block
}

try {                               // handle a block
    parse("bad")
} catch err {
    print(err.message, err.code)
} finally {
    print("done")                  // runs on both paths
}
```

- An error that is not caught leaves the function and goes to its caller.
  At the top of the program it prints `kode: error: message` and exits with code 1.
- The block after `catch` must end with a value (when the call has one), or with `return`,
  `break`, `continue` or `throw` (E0227).
- `assert(cond)` throws an `Error("assertion failed at line N")`.
- Index and key errors, division by zero and `!` on none stop the program; they are not catchable yet.
- `catch` can be left out when you only need cleanup: `try { use(f) } finally { close(f) }`
  lets the error travel on after `finally` runs.
- `finally` runs when the block finishes, when it throws, when its handler throws again,
  and before a `return`, `break` or `continue` that leaves the block. It cannot swallow an
  error: a caught error still leaves the function.
