# Contributing to Recdis

Thank you for helping. Recdis aims to be good enough to one day carry a type
approval, so a few rules are stricter than in most hobby projects.

## Rules for every change

1. **Layers.** A crate depends only on its own or lower layers. Run `cargo xtask layers`.
2. **No `unsafe`.** The workspace forbids it. A crate that truly needs it (a GPU or
   FFI wrapper) needs an ADR first.
3. **Tests with the change.** Parsers get tests for bad input, not only good input.
4. **Trace to requirements.** When a change implements or tests a requirement in
   [the register](docs/requirements/register.md), name its ID (`REQ-...`) in the test
   name or a comment, and in the pull request.
5. **No chart data in the repository.** ENCs, S-64 data and Presentation Library
   files are downloaded by each developer; see [test data](docs/test-data.md).
6. **No copied GPL code.** OpenCPN and others are welcome as references to read,
   but code is not copied into this Apache-2.0/MIT project.
7. **Decisions go in ADRs.** A choice that is hard to undo (a dependency, a file
   format, an interface) gets a short record in `docs/adr/`.

## Before you push

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo xtask layers
```

## Licence of contributions

Unless you state otherwise, any contribution you submit is dual licensed under
Apache-2.0 and MIT, without additional terms or conditions.
