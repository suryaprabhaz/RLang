# Contributing to RLang

Thank you for contributing to RLang!

## Repository Layout

- `compiler/` — Lexer, AST, Parser, Types, Semantic Analyzer, IR, Optimizer, Cranelift Backend, Driver
- `runtime/` — Lightweight C-ABI runtime (`rlang_runtime`) and standard library runtime support
- `cli/` — `rlang` command-line interface
- `package-manager/` — `rlpkg` package manager
- `formatter/` — `rlang-fmt`
- `lsp/` — `rlang-lsp`
- `debugger/` — `rlang-debug`
- `editor/` — VS Code extension and editor configs
- `docs/` — Language specification, grammar, architecture, and 7-day learning guide
- `cli/tests/` & `examples/` — Integration test suite and example programs

## Development Workflow

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets
cargo build --workspace --locked
cargo test --workspace --locked
python3 scripts/protocols.py
```

Please update `docs/GRAMMAR.md`, `docs/LANGUAGE_SPEC.md`, and `docs/IMPLEMENTATION_STATUS.md` whenever syntax or compiler behavior changes.
