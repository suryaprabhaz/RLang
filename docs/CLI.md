# Command-line and editor reference

Run `rlang --help` or `rlang <command> --help`. Source commands accept a file or use the entry in the current directory's rlang.toml, falling back to main.rl.

| Command | Effect |
| --- | --- |
| `new demo` / `init` | Create a project or add missing starter files to the current directory |
| `check [files...] [--quiet]` | Parse and analyze source and local imports, returning nonzero on errors |
| `run [file] [args...]` | Build a temporary native program and forward its exit status |
| `build [file] [-o path] [--release] [--debug]` | Write an executable under build/ or at a chosen path. Flags select optimization and line hooks. |
| `test [directory]` | Build and run each top-level .rl file in tests/ or the given directory. Empty suites fail. |
| `format [path] [--check]` | Recursively format or report changes. Review diffs before committing. |
| `repl` | Submit statements to the native compiler interactively |
| `add name [--version V]` / `remove name` | Modify direct dependencies |
| `install` / `update` | Resolve direct dependencies from the local registry and write rlang.lock |
| `doctor` / `target` / `version` | Inspect runtime discovery, host architecture or version |
| `clean` | Delete the current project's build directory |

## Checking multiple programs

Run `rlang check examples/hello.rl examples/loops.rl` to analyze independent entries in one invocation. Each entry resolves its own imports. The checker continues after an error and exits with status 1 if any entry failed. Use `-q` in a pre-commit hook to suppress the success line. Diagnostics remain on standard error.

## Interactive session

Run `rlang repl` and enter the following lines.

```text
:keep
x = 6
:end
say x * 7
:quit
```

The result is 42. Each submission compiles and starts a fresh process. The prelude retained by `:keep` runs again on each submission, including side effects. Use `:begin` and `:end` for a one-off multiline block or `:reset` to discard retained source. Use `say` for output.

## Packages

Set `RLPKG_REGISTRY` to a trusted directory outside the project or use ~/.rlang/registry. In a library project define functions in main.rl and run `rlpkg publish` to copy the package locally. Change package.version before republishing. In a consuming project run `rlang add geometry --version 0.1.0`, then `rlpkg verify`. Use `from geometry import twice` for a function named twice. Imports merge declarations into one compilation unit. Prefer explicit versions. Wildcard resolution sorts version strings lexically. `rlpkg search QUERY` and `rlpkg info NAME` inspect local metadata. There is no hosted service.

## Editor and debugging

- Run `rlang-debug examples/loops.rl`. Use `s` to step, `b 3` to stop at line 3, `c` to continue and `q` to quit.
- `rlang-fmt --check examples` checks formatting. `rlang-lsp` and `rlang-debug --dap` speak framed protocols over standard I/O.
- In editor/vscode run `npm ci` and `npm run compile`. Open that folder as an extension development project and use VS Code's Run Extension command. Choose a trusted workspace. Configure `rlang.compilerPath`, `rlang.lspPath` and `rlang.debugPath` if binaries are outside PATH.
- For a launch configuration use `{"type":"rlang","request":"launch","name":"Run RLang","program":"${file}"}`. Breakpoints target executable statements in the entry file. The adapter returns the current statement, supports step-in and continue, and streams line output. Use the CLI for interactive input.
