# Installation and troubleshooting

Use current stable Rust via rustup, including Cargo and the native host standard library. Rust 2024 edition and locked Cranelift dependencies are required. Python 3.10+ runs the optional installer, benchmarks and protocol checks. Node.js 24 and npm are only needed to build the VS Code integration. A first build needs access to crates.io.

| Host | Native prerequisites |
| --- | --- |
| Linux x86-64 | GCC or Clang installed as `cc`, development headers and a system linker. Debian users can install `build-essential`. |
| Windows x64 | Visual Studio C++ Desktop workload, MSVC, Windows SDK, stable MSVC Rust. Use an x64 Developer PowerShell. |
| macOS | Xcode Command Line Tools via `xcode-select --install` and native Rust. |

From the unpacked source root run `cargo build --workspace --locked`. Run `target/debug/rlang doctor` and `target/debug/rlang run examples/hello.rl`. On Windows append `.exe` to executable names. The installer copies a matched runtime and tools into a bin directory. Choose a new prefix to avoid replacing another installation.

```sh
python3 scripts/install.py --prefix "$HOME/.rlang"
export PATH="$HOME/.rlang/bin:$PATH"
rlang doctor
rlang new hello
cd hello
rlang run
rlang test
```

In PowerShell use `py scripts/install.py --prefix "$HOME\.rlang"` followed by `$env:Path = "$HOME\.rlang\bin;$env:Path"`. Add `--debug` for quicker development installs. The installer never edits shell profiles. To uninstall, remove the installed tools and runtime from that prefix. Preserve the local registry if you use it.

## Common failures

- **Runtime missing / E4001** — Build the entire workspace. Keep `librlang_runtime.a` or `rlang_runtime.lib` beside the compiler. Reinstall everything together after ABI changes.
- **Cannot invoke cc or link.exe** — Check compiler tools in the same shell used to run RLang. Doctor reports runtime discovery. A successful native build verifies the linker.
- **Module missing / E4002** — Check file names and case, manifest dependencies and registry location. Run `rlang install` at the project root.
- **Editor diagnostics absent** — Compile the extension, use a trusted folder, check PATH in the editor process and set the three executable paths described in the CLI guide.
- **Tests cannot find the runtime** — Run the workspace build before the test command. If using a custom Cargo target directory, pass its debug directory to the protocol script.
