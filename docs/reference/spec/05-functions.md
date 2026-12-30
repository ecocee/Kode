# 5. Functions

```kode
fn add(a: int, b: int) -> int {
    return a + b
}

fn square(x: int) -> int => x * x      // one expression

fn log(msg: string) {                  // returns nothing: no `->`
    print("log:", msg)
}
```

- Functions are defined at the top level only and may be used before their definition.
- Parameters must have types. **The return type must be written when the function returns a value.**
  This is a deliberate rule: the signature is the contract, which also helps AI agents (ADR 0007).
- Every path of a value-returning function must `return` (E0305).
- Recursion and mutual recursion work.
- A free function marked `const fn` can also be evaluated at compile time; see chapter 2.
- Arguments can be named: `greet(name: "Asha")`. Positional arguments come first.
- A function that can fail (`throw`, or a call to one that can) just propagates errors to its caller.
- A `const fn` takes scalar parameters and returns a scalar; its body is limited to scalars, `if`, `while`, `return`, local assignment and calls to other `const fn`s (E0424).
- Built-in functions: `print(...)`, `len(string | list | map)`, `int(x)`, `float(x)`, `string(x)`, `assert(cond)`.
  They cannot be redefined (E0302).
- `print` takes any number of values, separates them with a space and ends with a new line.

## Function values and closures

```kode
fn double(n: int) -> int => n * 2

fn apply(f: fn(int) -> int, n: int) -> int {
    return f(n)
}

f = double
print(f(21))                 // 42
print(apply(double, 5))      // 10

add = |x: int| x + 10        // a closure
print(add(5))                // 15
print(apply(|x: int| x * x, 7))   // 49
```

- A function type is written `fn(int) -> int`; `fn()` takes no arguments.
- A closure `|x: int| x * 2` has an expression body. Its parameters must have
  types (E0241): nothing is inferred across a closure boundary.
- A closure captures **by value** every variable visible where it is written, so
  changing a variable afterwards does not change the closure. Optional numbers
  and bools can be captured too (ADR 0072): the pair is boxed in the capture
  slot.
- A function value is called by name: `f(1)` where `f` is a variable. It cannot
  be called on an expression such as `make()(1)`.
- Inside a closure, a field of `this` is not visible (E0242); copy it into a
  variable before the closure and capture that.
- Named functions and closures have the same type, so either can be passed,
  returned or stored. A function value cannot be printed (E0203).
- ADR 0028 records the representation: one heap object holding the code address
  and the captures.

## C functions (`extern fn`)

```kode
extern fn llabs(x: int) -> int

print(llabs(-5))              // 5
```

- `extern fn` declares a C symbol with no body (ADR 0062). `extern` is a keyword only before `fn`.
- Parameters and the return type are `int`, `float` or `bool`; a declaration without `->` returns nothing (E0427 otherwise).
- Calls use the C ABI. Strings, lists, maps, classes, optionals, pointers and callbacks are not available yet (E0427).
- Link library symbols with `--link-lib <name>` and add search folders with `--link-search <dir>` on `run` and `build`. libc symbols such as `llabs` need no extra flag.
- A name starting with `kode_`, a duplicate, or a clash with another declaration is E0428.
- This is an unsafe boundary: match the real C signature; Kode's ownership rules do not apply inside C.

## Generic functions

```kode
fn first<T>(xs: [T]) -> T {
    return xs[0]
}

fn pair<T>(a: T, b: T) -> [T] => [a, b]

fn apply_all<T, U>(xs: [T], f: fn(T) -> U) -> [U] => xs.map(f)

print(first([10, 20, 30]))                        // 10
print(first(["a", "b"]))                          // a
print(pair(1, 2)[1])                              // 2
print(apply_all([1, 2], |n: int| "n${n}")[0])     // n1
```

- A function declares its type parameters after its name: `fn name<T, U>(...)`.
- Type arguments are inferred at each call from the argument types. They cannot
  be written explicitly yet.
- Every type parameter must appear in a parameter type, otherwise the call is
  E0250. A parameter that appears twice must receive the same type: `pair(1, "a")`
  is E0208.
- The body is checked and compiled once per concrete combination of types
  (monomorphization, ADR 0030), so a generic function is as fast as a
  hand-written one. Calls with identical types share one compiled function.
- A generic function is not a value: `f = first` is E0251. Wrap a concrete call
  in a closure instead.
- Methods cannot declare type parameters yet (E0252). Generic classes,
  constraints and explicit type arguments are not implemented.
