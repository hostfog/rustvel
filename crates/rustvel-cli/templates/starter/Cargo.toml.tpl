[package]
name = "__CRATE__"
version = "0.1.0"
edition = "2021"
publish = false

[dependencies]
rustvel = __RUSTVEL_DEP__
serde = { version = "1", features = ["derive"] }

[dev-dependencies]
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }

[profile.release]
strip = true
lto = true
codegen-units = 1
