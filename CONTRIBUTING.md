# Contributing

## Build and test

You need [Rust](https://rustup.rs) 1.89 or newer and a C compiler (SQLite is built from source).
`git` must be installed for the tests. They use a fake `claude` and their own `HOME` and
`CLAUDE_CONFIG_DIR`, so they cost nothing and touch no settings of yours.

```bash
cargo build
cargo test
cargo clippy --all-targets
cargo fmt
```

`cargo run -- <command>` runs your build. `render --templates <dir>` tries templates without
building again; otherwise the files in `templates/` are compiled into the program.

## What tests protect

- `tests/golden/` holds what version 0.3 rendered, answered and wrote. The program must match it byte for
  byte, apart from [`tests/golden/DIFFERENCES.md`](tests/golden/DIFFERENCES.md). It cannot be recorded
  again. When you change a template or a message on purpose, update the expected text in the same commit.
- [`tests/TEST-MAP.md`](tests/TEST-MAP.md) says where each test of version 0.3 went.

## Dependencies

Keep the list short. After a change, run `cargo run --example notices` and commit
`THIRD-PARTY-NOTICES.md`; the generator stops on a licence that is not on its list.

## Release programs

Pushing a tag `vX.Y.Z` that matches `Cargo.toml` runs `.github/workflows/release.yml`. It builds static
(musl) programs for Linux and programs for macOS, each for x86_64 and arm64, with SHA-256 files, and
publishes them as a release.

To build one by hand:

```bash
rustup target add x86_64-unknown-linux-musl
CC_x86_64_unknown_linux_musl=musl-gcc cargo build --release --locked --target x86_64-unknown-linux-musl
```
