# RLang Language Specification (Draft 1.0)

See [implementation status](IMPLEMENTATION_STATUS.md) for the current native subset.

## 1. Lexical Structure

- UTF-8 source files with `.rl` extension.
- Comments: `#` single-line comments; `### ... ###` block comments.
- Indentation: Significant whitespace using spaces (4 spaces canonical). Mixing tabs and spaces on the same block level is a compile-time error.
- Keywords: `say`, `ask`, `constant`, `make`, `return`, `if`, `elif`, `else`, `while`, `for`, `in`, `repeat`, `break`, `continue`, `class`, `interface`, `enum`, `type`, `extends`, `implements`, `self`, `super`, `static`, `abstract`, `override`, `private`, `public`, `try`, `catch`, `finally`, `throw`, `match`, `case`, `import`, `from`, `as`, `export`, `async`, `await`, `unsafe`, `fn`, `true`, `false`, `nothing`, `and`, `or`, `not`, `is`.

## 2. Types

- `integer`: signed 64-bit value. Integer division truncates toward zero. Use `decimal(10) / decimal(4)` for a fractional result. Integer division by zero raises a runtime error.
- `decimal`: 64-bit IEEE-754 floating point (`f64`).
- `number`: Numeric supertype matching `integer` or `decimal` in function parameters/annotations; widens `integer` -> `decimal` in `number` contexts.
- `boolean`: `true` or `false`.
- `text`: UTF-8 immutable reference-counted string. Supports `{expr}` interpolation.
- `char`: Unicode scalar value (`'a'`).
- `nothing`: Unit/null value (`nothing`).
- `T?`: Optional type (`T` or `nothing`).
- `list<T>`, `tuple<T1, T2, ...>`, `map<K, V>`, `set<T>`.
- `fn(T1, ...) -> R`: Function / closure type.
- `class`, `interface`, `enum`, `type` aliases, generics `<T>`.
- `any`: Explicit dynamic boxed type.

## 3. Semantics

- Variables are introduced by `name = expr` or `name: Type = expr` in the current lexical scope.
- Reassignment `name = expr` checks type compatibility with the inferred or declared type.
- Constants `constant NAME = expr` cannot be reassigned.
- No implicit `integer` + `text` concatenation; use `text(x) + " ..."` or `"{x} ..."`.
- Uncaught runtime errors (division by zero, failed `integer("hello")`, index out of bounds, `throw`) propagate through call frames until handled by `try ... catch err: ... finally: ...`.
