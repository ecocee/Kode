# Kode syntax reference

This is the single syntax reference for the language as the compiler implements it
today. The numbered chapters in [`spec/`](spec/) give the full rules; this page
collects the shapes in one place. If this page and the compiler disagree, the
compiler and its conformance tests win, and this page is the bug.

Kode is a statically typed language with a small surface. It compiles to one
native binary. It has no `let`, `var`, `new`, `struct`, `trait`, `async fn`,
macros, or lifetimes. Those words are not part of the language.

## Source files and comments

```kode
// line comment
/* block comment */
```

- Files end in `.kode` and are UTF-8. A leading BOM is accepted.
- A statement ends at the newline. `;` is not a statement separator and is an error.
- A line continues after a binary operator, after a comma, or inside `( )`.
- Identifiers are letters, digits and `_`; they cannot start with a digit.

## Program structure

A program is a list of top-level items and statements.

```kode
import "lib/util"

const LIMIT: int = 100

fn add(a: int, b: int) -> int => a + b

class Counter {
    value: int = 0

    fn next() -> int {
        value += 1
        return value
    }
}

c = Counter()
print(add(c.next(), LIMIT))
```

- Top-level statements run in order. There is no required `main` function.
- Imports must come before the code that uses them.
- A module file may contain items but no top-level statements (`E0403`). The
  entry file may contain both.

## Variables and constants

```kode
name = "Asha"          // first assignment declares the variable
age: int = 30          // explicit type
age = age + 1          // assignment changes the value
age += 1               // compound assignment
```

- The first assignment declares the name. Its type is fixed (`E0202`).
- All variables are mutable. There is no `let` or `mut`.
- A variable belongs to the block that declared it.
- An unused variable gives `W0001`; names starting with `_` are exempt.
- `const NAME = value` declares a constant. A constant is immutable (`E0312`)
  and can have a type: `const LIMIT: int = 100`.

## Types

| Type | Written as | Notes |
|---|---|---|
| Integer | `int` | 64-bit signed. Overflow wraps. |
| Float | `float` | 64-bit IEEE. |
| Boolean | `bool` | `true`, `false`. |
| String | `string` | Immutable UTF-8, reference counted. |
| Bytes | `bytes` | `bytes(n)`; `size()`, `get(i)`, `set(i, v)`. |
| Text builder | `StringBuilder` | `StringBuilder()`; `push(s)`, `build()`. |
| List | `[T]` | Ordered, same item type. |
| Map | `{string: T}` | String keys only. |
| Optional | `T?` | A value of `T` or `none`. |
| Function | `fn(T, U) -> R` | Named function or closure. |
| Task | `Task<T>` | Result of `spawn`. |
| Channel | `Channel<T>` | Queue shared with tasks. |
| Class | `ClassName` | Reference type. |
| Enum | `EnumName` | Tag-only or payload variants. |
| Interface | `InterfaceName` | Method contract. |

Generic classes and functions are written with type parameters:
`Box<T>`, `fn first<T>(xs: [T]) -> T`. Type arguments are inferred at the call.
Explicit call arguments such as `first::<int>(xs)` are not supported.

## Operators

From highest to lowest precedence:

| Level | Operators |
|---|---|
| 1 | call `f(x)`, field `.`, index `[i]`, parentheses |
| 2 | unary `-`, `~` |
| 3 | `* / %` |
| 4 | `+ -` |
| 5 | `<< >>` |
| 6 | `< <= > >= == != in` |
| 7 | `not` |
| 8 | `&` |
| 9 | `^` |
| 10 | `\|` |
| 11 | `and` |
| 12 | `or` |

- `int / int` truncates toward zero. `%` keeps the sign of the left side.
- `+` also joins strings. `& | ^ ~ << >>` work on integers only.
- `and` and `or` stop early.
- The logical operators are words. `&&`, `||` and `!` are not aliases.
  `!` after a value unwraps an optional; `||` starts a closure.
- Conditions must be `bool`. There is no truthy value.
- Assignment forms: `= += -= *= /= %= &= |= ^= <<= >>=`.

## Control flow

```kode
if score >= 90 {
    print("A")
} else if score >= 75 {
    print("B")
} else {
    print("C")
}

while n < 10 {
    n += 1
}

for i in 0..5 { print(i) }        // 0 1 2 3 4
for i in 0..=5 { print(i) }       // 0 1 2 3 4 5
for x in xs { print(x) }
for i, x in xs { print(i, x) }
for k, v in ages { print(k, v) }

break
continue
return value
```

- Braces are required. Parentheses around a condition are optional.
- `else` must be on the same line as the closing `}`.
- A range end is evaluated once. `5..2` is empty.
- `break` and `continue` apply to the nearest loop; outside a loop is `E0314`.
- `if` and `match` are statements, not expressions.

## Functions and methods

```kode
fn add(a: int, b: int) -> int {
    return a + b
}

fn square(x: int) -> int => x * x

fn log(msg: string) {
    print(msg)
}

pub fn exported(x: int) -> int => x + 1
```

- Parameters need types. A function that returns a value must write its return type.
- Every path of a value-returning function must return (`E0305`).
- `=> expr` is an expression body.
- Arguments may be named after positional ones: `add(1, b: 2)`.
- Functions may be generic: `fn first<T>(xs: [T]) -> T => xs[0]`.
- Methods are functions inside a class. Fields and sibling methods are used by
  their plain names inside a method.

## Classes

```kode
class Account {
    owner: string
    balance: int = 0
    tags: [string] = []
    parent: weak Account? = none

    fn deposit(amount: int) {
        balance += amount
    }

    fn summary() -> string => "${owner}: ${balance}"
}

a = Account(owner: "Asha")     // named argument
b = Account("Maya", 7)         // positional, in field order
a.deposit(50)
print(a.summary())
```

- A class is a reference type. `b = a` shares one object.
- A field without a default must be supplied at construction (`E0216`).
- There is no `new`; call the class name.
- There is no inheritance. Use composition or an interface.
- A field marked `weak` is a weak reference and must be optional:
  `parent: weak Parent? = none`.
- Classes may be generic: `class Box<T> { value: T }`. Type arguments are
  inferred from the constructor.

## Interfaces

```kode
interface Shape {
    fn area() -> int
    fn label(prefix: string) -> string
}

class Circle implements Shape {
    radius: int
    fn area() -> int => radius * radius
    fn label(prefix: string) -> string => prefix + "circle"
}

s: Shape = Circle(2)
print(s.area())
```

- An interface declares method signatures only; a body is `E0236`.
- A class lists interfaces after `implements`.
- It must implement every method with the same parameter and result types
  (`E0234`, `E0235`).
- A value typed as the interface dispatches to the class method.

## Enums and pattern matching

```kode
enum Color { Red, Green, Blue }

c = Color.Green
match c {
    Color.Red => print("red")
    Color.Green => print("green")
    _ => print("other")
}
```

Payload variants use named fields:

```kode
enum Shape {
    Circle(radius: float),
    Rect(width: float, height: float),
    Empty
}

s = Shape.Circle(radius: 1.5)

match s {
    Shape.Circle(r) => print(r)
    Shape.Rect(w, h) => print(w * h)
    Shape.Empty => print("empty")
}

if s is Shape.Circle {
    print(s.radius)      // narrowed in this branch
}
```

- A tag-only enum is stored as an integer. If any variant has fields, every
  value of that enum is a heap object.
- `match` works on `int`, `string`, `bool` and enums. It must be exhaustive or
  end with `_ =>` (`E0224`).
- Payload fields are bound by position in the arm: `Shape.Rect(w, h)`.
- `is` tests a variant. Inside a true branch the value is narrowed to that
  variant, so its fields may be read.
- `==` on a payload enum is `E0420`; compare variants or fields instead.

## Optionals

```kode
class User {
    name: string
}

u: User? = none
print(u?.name ?? "guest")    // field access stops at none

score: int? = none
if score != none {
    print(score + 1)         // narrowed to int
}
print(score ?? 0)            // default
print(score!)                // error if none
```

- `T?` holds `T` or `none`.
- `?.` reads a field only when the object is not none. `??` gives a default;
  `!` unwraps and stops with an error when the value is none.
- Narrowing applies inside `if x != none`, inside `while x != none`, and after
  `if x == none { return }`.
- An optional scalar works as a local, field, parameter and return. A list or
  map of an optional scalar is still `E0219`.

## Errors

```kode
throw "boom"
throw Error(message: "missing", code: 404)

try {
    might_fail()
} catch e {
    print(e.message, e.code)
} finally {
    print("always")
}

v = might_fail() catch e { -1 }
```

- `throw` with a string makes an `Error` with that message.
- `try`/`catch` handles a block. `finally` always runs.
- An expression may use `catch e { ... }` to handle one call.
- An uncaught error leaves the function and ends the program with exit code 1.
- `assert(cond)` throws when the condition is false.
- `catch` may be omitted when only cleanup is needed:
  `try { use(f) } finally { close(f) }`.

## Closures and function values

```kode
fn double(n: int) -> int => n * 2
fn apply(f: fn(int) -> int, n: int) -> int => f(n)

f = double
print(f(21))

add = |x: int| x + 10
print(add(5))
print(apply(|x: int| x * x, 7))
```

- A closure is written `|x: int| expression`. Its parameters need types.
- A closure captures visible variables by value.
- Named functions and closures have the same function type.
- A function value cannot be printed (`E0203`).
- Optional numbers and bools cannot be captured yet (`E0219`).
- A field of `this` is not visible inside a closure; copy it to a local first.

## Generics

```kode
fn first<T>(xs: [T]) -> T => xs[0]
fn pair<T>(a: T, b: T) -> [T] => [a, b]
fn apply_all<T, U>(xs: [T], f: fn(T) -> U) -> [U] => xs.map(f)

class Box<T> {
    value: T
}

class Util {
    fn id<T>(x: T) -> T => x
}
```

- Type parameters go after the function or class name.
- Type arguments are inferred at each call or constructor.
- Each concrete combination is compiled separately (monomorphization).
- Every type parameter must appear in a parameter type (`E0250`).
- A parameter used twice must receive one type; `pair(1, "a")` is `E0208`.
- A generic function is not a value (`E0251`).
- A method of a generic class cannot declare its own type parameters (`E0252`);
  a method of a non-generic class can.
- Not supported: constraints/traits, explicit call type arguments, generic
  interfaces.

## Lists, maps and slices

```kode
xs = [3, 1, 2]
xs.add(10)
xs.sort()
xs[1] = 99
print(xs[0], xs.len(), len(xs))
print(xs.contains(2), xs.index_of(2))
xs.insert(0, 7)
xs.remove_at(0)

part = xs[1..3]       // copy
head = xs[..2]
tail = xs[2..]
inc  = xs[0..=2]
print(xs[10..20].len())   // 0: clamped

ages = {"asha": 30, "ravi": 25}
ages["maya"] = 28
print(ages.has("asha"), "ravi" in ages)
for k, v in ages { print(k, v) }

doubled = xs.map(|x: int| x * 2)
evens = xs.filter(|x: int| x % 2 == 0)
```

- An empty list or map needs a declared type: `xs: [int] = []`.
- Map keys are always strings.
- A slice is a new list, not a view.
- Index out of range and a missing key are runtime errors.
- Lists and maps are reference counted. `b = a` shares one list.

## Imports, modules and packages

```kode
import "./util"
import "../lib/text" as text
from "./models" import User, Account
```

- A relative path is relative to the importing file.
- A bare path is relative to the package root.
- `.kode` is added when no extension is written.
- A file is loaded once. Import cycles are `E0402`.
- Imported files share one program namespace. `import "x" as y` adds `y`.
- `from "x" import a` needs `a` to be `pub`.
- `pub` marks an exported top-level function, constant, class, interface or enum.
- A package is a folder with `kode.toml`; `kode.lock` records resolved path
  dependencies.

## Tests

```kode
test "addition" {
    assert(1 + 1 == 2)
}
```

Run tests with `kode test file.kode`. A failing assertion reports the test name
and exits non-zero.

## Tasks and channels

```kode
fn work(n: int) -> int {
    total = 0
    for i in 0..n { total += i }
    return total
}

t = spawn work(1000)
print(await t)

jobs: Channel<int> = channel()
send(jobs, 1)
print(recv(jobs))
close(jobs)
```

- `spawn f(args)` starts a thread and returns `Task<T>`.
- `await t` waits and gives the result; an error in the task is raised by `await`.
- Task parameters may be `int`, `float`, `bool`, `string` and `Channel<T>`.
  Lists, maps and classes cannot cross into a task (`E0230`).
- `channel()` creates an unbounded channel; the declared type gives its payload.
- `send` queues without blocking; `recv` waits; `close` is idempotent.
- Not yet: bounded channels, shared classes, task cancellation.

## Built-in and standard-library names

```kode
print("answer:", 42)          // stdout
stderr("warning")             // stderr
assert(1 + 1 == 2)
n = int("42")
f = float("3.5")
s = string(42)
text = len("hello")

import "std/strings"
print(pad_left("7", 3, "0"))
```

Common runtime functions include `print`, `stderr`, `len`, `int`, `float`,
`string`, `assert`, `bytes`, `StringBuilder`, `read_file`, `write_file`,
`read_dir`, `is_file`, `is_dir`, `exec`, `args`, `env`, `sleep`, `now_ms`,
`now_ns`, `json_parse`, `json_encode`, `http_get`, `http_post` and
`http_request`.

The Kode-source modules under `std/` are imported by name: `std/strings`,
`std/collections`, `std/math`, `std/json`, `std/time`, `std/http`, `std/fs`,
`std/process`, `std/encoding` and `std/test`. See
[chapter 13](spec/13-stdlib.md) for the function list.

## Entry, build and project layout

```text
project/
  kode.toml
  kode.lock
  src/
    main.kode
```

```bash
kode run src/main.kode
kode check src/main.kode
kode build src/main.kode -o app
kode test src/main.kode
kode fmt src
kode doc src -o docs/api
```

- The entry file is the file passed to `kode run` or `kode build`.
- Top-level statements form the program body.
- `kode build` writes a standalone native binary.
- `kode.toml` declares the package and path dependencies.

## Not in the language

These are not syntax that exists today. Do not write them as if they do:

- `let`, `var`, `mut`, `new`, `struct`, `trait`, `impl`, `async`, `await fn`
- inheritance (`class A : B`)
- lifetimes or borrow annotations
- macros or attributes
- `&&`, `||`, `!` as logical operators
- `switch`; use `match`
- integer map keys
- checked arithmetic operators
- fixed-width integer types (`u8`, `i32`)
- C FFI (`extern fn`)
- generic constraints and explicit call type arguments
- a `main` function as a special entry point
