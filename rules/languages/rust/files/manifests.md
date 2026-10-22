# Rust manifests and configuration

This template intentionally uses `source/cargo/` for application-owned Cargo metadata:

```text
source/
├── build.toml
├── cargo/
│   ├── Cargo.toml
│   ├── Cargo.lock
│   └── config.toml
└── app/
    └── main.rs
```

Use explicit manifest paths: `cargo --manifest-path source/cargo/Cargo.toml build`. Code outside the manifest directory requires explicit `[[bin]]` or `[lib]` paths such as `../app/main.rs`.

`source/cargo/config.toml` is not automatically discovered as Cargo's usual `.cargo/config.toml`; the project fabricator must explicitly supply it with `--config source/cargo/config.toml`.

No root `Cargo.toml`, `source/Cargo.toml`, or hidden `source/.cargo/` is required. The entire `source/cargo/` directory is optional for projects without Rust.
