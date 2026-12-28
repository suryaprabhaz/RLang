# Changelog

## 0.1.0-alpha.1 · development

- Restored the Cranelift build and fixed indentation, Unicode and source location handling.
- Preserve source positions on uncaught runtime errors and release temporary strings used for printing and interpolation.
- Added checked arithmetic and exception paths, closure environments, inherited methods and cleanup for early transfers.
- Added native REPL sessions, local dependency resolution, temporary build isolation and shared formatting.
- Connected debugger launches and stepping to the native runtime. Removed shell interpolation from editor commands.
- Added native examples, package and protocol regression checks, installation scripts and a cross-platform workflow.

Rebuild the static runtime with the compiler. Closure ABI changes require matching versions.
