# Verification

From the repository root, build the tools and runtime together before running native integration tests.

```sh
cargo build --workspace --locked
cargo test --workspace --locked
python3 scripts/protocols.py
python3 scripts/bench.py target/debug/rlang
cd editor/vscode
npm ci
npm run compile
```

The CLI integration tests exercise native examples, invalid syntax, source locations, checked errors, closures, inheritance, modules, packages and REPL sessions. The Python protocol test launches both language and debug servers. The benchmark checks Fibonacci(30) against 832040 and reports five warm runs after discarding the first. Timing includes process startup. Build timing also includes native linking.

The workflow repeats tests on Linux, macOS and Windows. Version tags beginning with v trigger packaging of each host toolchain as a workflow artifact. The workflow does not publish releases or upload packages to a registry.
