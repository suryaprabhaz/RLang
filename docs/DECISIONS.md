# Design goals and decisions

These are design targets. See [implementation status](IMPLEMENTATION_STATUS.md) for current limitations.


## ADR-001: Unboxed Primitives + Reference-Counted Heap Objects
- **Decision**: `integer` (`i64`), `decimal` (`f64`), `boolean` (`i8`), `char` (`u32`) are passed unboxed in registers/stack in Cranelift IR. Heap values (`text`, `list`, `map`, `set`, `class`, `closure`, `any`) carry a uniform `RlHeader` with atomic reference counts and type tags.
- **Rationale**: Combines C-like speed on numeric code with deterministic memory cleanup and zero GC pauses.

## ADR-002: Thread-Local Error Slot for `try`/`catch`/`finally`
- **Decision**: Runtime errors set a thread-local `RLError` slot checked after potentially-throwing calls, lowering `try`/`catch`/`finally` to standard Cranelift basic-block branches.
- **Rationale**: Avoids brittle platform-specific SEH (Windows) vs DWARF (Linux/macOS) unwinding tables in Cranelift while preserving clean stack cleanup and `finally` execution.

## ADR-003: Windows Native Linking via MSVC `link.exe` or `rust-lld`
- **Decision**: On Windows, the compiler locates MSVC `link.exe` + Windows SDK libraries (or `rust-lld.exe` fallback) to link the Cranelift `.obj` directly with `rlang_runtime` static library so generated `.exe` binaries run standalone without Rust installed.

## ADR-004: Debug Instrumentation + DAP Server
- **Decision**: Debug builds emit lightweight source-location step hooks (`__rl_dbg_hook`) controlled by an IPC channel when launched under `rlang-debug`, enabling portable breakpoints, stepping, stack inspection, and variable watching across Windows, Linux, and macOS.
