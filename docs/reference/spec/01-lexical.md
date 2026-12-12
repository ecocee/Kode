# 1. Lexical structure

- Source files end in `.kode` and are UTF-8. A file may start with a UTF-8
  byte-order mark, which is skipped; a mark anywhere else is E0007.
- A statement ends at the end of the line. There are no semicolons (`;` is an error, E0007).
- A line continues when it ends with a binary operator or a comma, or when it is inside `( )`.
- Comments: `// to end of line` and `/* block */`.
- Identifiers: letters, digits and `_`, not starting with a digit.
- Keywords: `fn const if else while for in is break continue return true false and or not class interface implements enum match import from as pub throw try catch finally none test spawn await weak`.
- Integers: `42`, `1_000`. Also base 2, 8 and 16: `0b1010`, `0o755`, `0x6b` (prefix
  in either case, `_` between digits). A literal that does not fit an `int` is
  E0005; a base prefix with no digits after it is E0006. The one value past
  `int`'s maximum, 2^63, is a literal only directly after a `-`, where it spells
  `int`'s minimum: `-9223372036854775808` (ADR 0049).
- Floats: `3.14`, `2.5e-3`, `1e6`. A range `1..5` is not a float, and `0x` never
  starts one.
- Strings: `"text"` on one line. Escapes: `\n \t \r \0 \" \\ \$`.
  Interpolation: `"${expression}"`; any expression may go inside, including nested strings.
