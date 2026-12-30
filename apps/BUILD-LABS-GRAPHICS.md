# Building Labs Graphics

1. Install Rust (rustup). The toolchain version is pinned in `rust-toolchain.toml`.
2. From this folder: `cargo run -p labsgraphics --release`
3. First-time check: `cargo check --workspace` then `cargo test --workspace`
4. Linux needs the usual GUI libraries (see `book/src/getting-started/building.md`).
