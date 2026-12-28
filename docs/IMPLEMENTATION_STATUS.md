# Implementation checklist

The bundled language draft, grammar and roadmap describe a broader goal than this alpha. Test claims refer to Linux x86-64. A checked row indicates the listed behavior has been exercised.

| Milestone | Validation | Remaining scope |
| --- | --- | --- |
| M1 front end | ✅ UTF-8, indentation, interpolation, parser recovery and locations | Broader fuzzing and diagnostic goldens |
| M2 core | ✅ Native arithmetic, branching, loops, recursion, default and named arguments, list and map examples | Exhaustive collection and indexing edge cases |
| M3 types | ✅ Type checks, optional values, class members and invalid arguments | Full generic specialization and interface enforcement |
| M4 native compiler | ✅ IR, optimization, Cranelift, system linking and standalone execution | Windows and macOS verification. The architecture uses native code, with no separate VM. |
| M5 objects | ✅ Fields, constructors, inheritance, overrides and super calls | General dynamic dispatch and abstract-class enforcement |
| M5 errors | ✅ Conversion and division failures, propagation, catch, cleanup on return, break, continue and rethrow | More nested control-flow and source trace coverage |
| M5 functions | ✅ Named function values and nested closures capture current bindings | Indirect calls currently support at most two arguments. Captured object references share their contents. |
| M5 modules | ✅ Sibling files and direct installed package entries | Namespaces, selective exports and aliases are incomplete. |
| M5 concurrency | Open | Async and await use synchronous lowering. No task scheduler. Pattern matching needs broader native validation. |
| M6 runtime | Partial. See [library verification](STDLIB.md). | General release insertion and cycle reclamation, deeper I/O and networking tests |
| M7 tools | ✅ CLI, native source REPL, project tests, local packages, formatting, LSP diagnostics, DAP breakpoint and stepping tests | VS Code interactive validation, full stacks, variables and multi-file debugging |
| M8 distribution | ✅ Local debug installer, examples, tutorial and benchmark harness | Validate CI and tag artifacts on all hosts. Broader roadmap includes a website and 27-chapter manual. |

See [the testing guide](TESTING.md) for reproducible commands. The design documents describe goals where they exceed this table.
