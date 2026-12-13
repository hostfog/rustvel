# Contributing

Thanks for helping. Small fixes, docs and tests are as welcome as new features.

## Questions

Ask in [Discussions](https://github.com/hostfog/rustvel/discussions). Issues are for bugs and planned work.

## Bug reports

Open an issue with the bug template. A report we can act on has:
- the Rustvel version (`rustvel --version`), Rust version and operating system;
- the smallest code that shows the problem (a new app from `rustvel new` plus the lines you changed);
- what you expected and what happened, with the full error.

Security problems: don't open an issue, see [SECURITY.md](SECURITY.md).

## Suggesting a feature

Open an issue with the feature template and say what you're trying to do before how it should work. Big changes are easier to agree on in an issue before any code is written.

## Pull requests

1. Fork, make a branch from `main`.
2. Keep one change per pull request.
3. Add or update a test. A bug fix needs a test that fails without it.
4. Add a line to `CHANGELOG.md` for anything a user would notice, and update `docs/` when behaviour changes.
5. Run the checks below, then open the pull request. CI runs the same checks on Linux, Windows and macOS.

```sh
cargo fmt --all
cargo clippy --workspace -- -D warnings
cargo test --workspace
```

Code style is whatever `cargo fmt` (see `rustfmt.toml`) and clippy accept. Prefer plain code over clever code, and comments that say why, not what.

The database, Redis, S3 and SQS tests run when these are set (they skip themselves otherwise):

```sh
RUSTVEL_TEST_DATABASE_URL=postgres://...   # or mysql://..., default is in-memory SQLite
RUSTVEL_TEST_REDIS_URL=redis://127.0.0.1:6379
RUSTVEL_TEST_S3_ENDPOINT=http://127.0.0.1:9000
RUSTVEL_TEST_SQS_ENDPOINT=http://127.0.0.1:9000
```

Docs live in `docs/`; `python3 tools/build-docs.py` rebuilds `website/docs`.

## Releases

Versions follow [semantic versioning](https://semver.org). Changes are collected under "Unreleased" in `CHANGELOG.md` and move under a version number when it is released.

Pushing a `v*` tag publishes to crates.io, npm, the GitHub release, Homebrew, Scoop, winget and the AUR.
[PUBLISHING.md](PUBLISHING.md) has the one-time setup and the secrets each channel needs.
