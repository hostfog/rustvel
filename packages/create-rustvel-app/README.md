# create-rustvel-app

```sh
npx create-rustvel-app@latest my-app
# or: pnpm create rustvel-app my-app · yarn create rustvel-app my-app · bun create rustvel-app my-app
```

Makes a new [Rustvel](https://github.com/hostfog/rustvel) app. It asks what you'd like (front end, database, Docker), or takes
flags: `--yes` for the recommended defaults, `--react --ssr`, `--spa`, `--vue`, `--live`, `--plain`,
`--db postgres`, `--docker`, `--no-install`, `--no-git`.

Rustvel is a Rust program: this package installs the `rustvel` command from crates.io with cargo if it's missing or older (you need Rust from
https://rustup.rs), then runs `rustvel new` with what you typed.
