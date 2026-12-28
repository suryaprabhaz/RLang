# RLang

## Check a batch without executing it

```sh
rlang check examples/hello.rl examples/loops.rl
rlang check --quiet examples/fibonacci.rl
```

The checker visits every supplied entry and reports how many failed. With no files it uses the current project. Exit status 1 signals at least one failure. See the [CLI reference](docs/CLI.md) for the full command list.

## Reading compiler errors

An error after a trailing newline now has a source row and caret, including on Windows CRLF files. Terminal diagnostics replace escape controls and directional overrides with `�`. The compiler retains the original source and byte offsets.

Run `cargo test --workspace --locked empty_final_line_and_terminal_controls` to exercise both cases. Columns count Unicode scalars, so wide glyphs can still affect visual alignment.

![Stage](https://img.shields.io/badge/stage-alpha-orange) ![Rust edition](https://img.shields.io/badge/Rust-2024-934c21) ![License](https://img.shields.io/badge/license-Apache_2.0-blue)

**Learn in days. Build for years.**

RLang compiles indentation-based, statically checked source to a native executable. The compiler uses Cranelift and links a Rust runtime into each program.

```rlang
make fib(n: integer) -> integer:
    if n < 2:
        return n
    return fib(n - 1) + fib(n - 2)

say fib(10)
```

This prints `55`. Try [the complete example](examples/fibonacci.rl) or start with [the seven-day tutorial](docs/TUTORIAL.md).

## Quick start

Install current stable Rust and a system linker. Use GCC or Clang on Linux, Xcode Command Line Tools on macOS or the x64 MSVC C++ workload with Windows SDK on Windows. Open a terminal at the repository root.

```sh
cargo build --workspace --locked
cargo run --locked -p rlang -- doctor
cargo run --locked -p rlang -- run examples/hello.rl
cargo run --locked -p rlang -- build examples/fibonacci.rl --release
cargo test --workspace --locked
```

The first program prints `Hello, World!`. The build command writes a standalone program to `examples/build/`. To install all five tools with their runtime, run `python3 scripts/install.py` (Windows `py scripts/install.py`). See [installation and troubleshooting](docs/INSTALL.md).

## Explore the language

| Goal | Where to start |
| --- | --- |
| Learn syntax and types | [Syntax](docs/SYNTAX.md) · [Language draft](docs/LANGUAGE_SPEC.md) · [Grammar](docs/GRAMMAR.md) |
| Use modules | [Library reference](docs/STDLIB.md) · [Files](examples/file_handling.rl) |
| Practice control flow | [Calculator](examples/calculator.rl) · [Factorial](examples/factorial.rl) · [Loops](examples/loops.rl) |
| Work with data | [Sorting](examples/sorting.rl) · [Collections](examples/collections.rl) · [Classes](examples/objects.rl) |
| Build a project | [CLI, REPL and packages](docs/CLI.md) · [Functions](examples/functions.rl) · [Exceptions](examples/errors.rl) |
| Work on the compiler | [Internals](docs/ARCHITECTURE.md) · [Tests](docs/TESTING.md) · [Contributing](CONTRIBUTING.md) |

## Release scope

Version 0.1.0-alpha.1 targets native host compilation. Linux x86-64 has been exercised locally. Windows and macOS need CI confirmation. Read the [implementation checklist](docs/IMPLEMENTATION_STATUS.md), [roadmap](docs/ROADMAP.md) and [changelog](CHANGELOG.md) before relying on advanced features. Run trusted programs only. See [security](SECURITY.md) and [Apache 2.0 license](LICENSE).
