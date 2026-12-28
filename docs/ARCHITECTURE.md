# RLang Compiler & Runtime Architecture

## Overview

RLang is an independently designed, statically typed, indentation-based programming language compiled directly to native machine code via Cranelift.

```
SOURCE CODE (.rl)
    |
    v
[rlang-lexer]     -> Token stream with INDENT / DEDENT / NEWLINE & interpolation tokens
    |
    v
[rlang-parser]    -> Abstract Syntax Tree (AST) with source spans & error recovery
    |
    v
[rlang-semantic]  -> Name resolution, scope table, static type inference & checking
    |
    v
[rlang-ir]        -> Backend-independent Typed CFG Intermediate Representation
    |
    v
[rlang-optimizer] -> Constant folding, propagation, CSE, DCE, CFG simplification, inlining
    |
    v
[rlang-cranelift] -> Native object file (.obj / .o) via Cranelift
    |
    v
[System Linker]   -> Links object + rlang_runtime staticlib + OS system libs
    |
    v
NATIVE EXECUTABLE
```

## Runtime Model (`rlang-runtime`)

- **Primitives**: `integer` (`i64`), `decimal` (`f64`), `boolean` (`i8`), `char` (`u32`), `nothing` (`()`).
- **Managed heap values** use a tagged RlVal with reference counts. Release insertion is incomplete. Long-running programs can retain allocations.
- **Closures** pair a code pointer and arity with captured bindings. Indirect arguments and results use a boxed ABI. Named functions use generated adapters. The layout of a subclass begins with inherited fields.
- **Exceptions** use a thread-local error slot and explicit branches. The optimizer preserves error edges. The builder emits cleanup blocks when a return or loop transfer leaves a protected region.
- **Debugging** inserts source hooks. An instrumented process waits for acknowledgments over loopback. The adapter translates hooks into entry-file line stops and exposes the current statement.

## Driver and runtime boundary

The driver merges local modules once per canonical file path. It checks the merged program, lowers it to typed blocks and selects an optimization level. Cranelift emits a temporary object. The host linker combines it with the static runtime beside the compiler. The resulting executable needs neither source files nor an RLang installation. Host system libraries remain necessary.

## Crate Dependency Graph

- `rlang-diagnostics` (zero internal deps)
- `rlang-lexer` -> `rlang-diagnostics`
- `rlang-ast` -> `rlang-diagnostics`
- `rlang-parser` -> `rlang-diagnostics`, `rlang-lexer`, `rlang-ast`
- `rlang-types` -> `rlang-diagnostics`
- `rlang-semantic` -> `rlang-diagnostics`, `rlang-ast`, `rlang-types`
- `rlang-ir` -> `rlang-diagnostics`, `rlang-ast`, `rlang-types`, `rlang-semantic`
- `rlang-optimizer` -> `rlang-ir`
- `rlang-cranelift` -> `rlang-ir`, `rlang-diagnostics`, `cranelift-*`, `target-lexicon`
- `rlang-driver` -> compiler crates. The native linker consumes the runtime archive separately.

### Runtime diagnostics and temporary strings

Each error check carries the enclosing statement's source ID, line and column. The runtime records the first failing statement on the error value, so caller checks preserve its origin. Source 0 is the entry file. Imports receive successive IDs as the driver loads them. Runtime locations identify statements, while parser diagnostics can point directly at tokens.

The lowering pass releases intermediate interpolation buffers after concatenation. It also releases fresh literal and converted text after printing. A text reference read from a variable, field or function result can be shared, so the print path leaves its ownership unchanged.
