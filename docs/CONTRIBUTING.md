# Contributing to RLang

See the root [CONTRIBUTING.md](../CONTRIBUTING.md) for workspace layout and coding standards.

## Pull Request Checklist

- All new syntax is reflected in `docs/GRAMMAR.md` and `docs/LANGUAGE_SPEC.md`.
- Unit and native compilation tests are added for every new language feature.
- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, and `cargo test --workspace` pass cleanly without warnings.
- `docs/IMPLEMENTATION_STATUS.md` accurately reflects current status.
