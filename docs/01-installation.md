# Installation

## Quick start

The fastest way to start is with `create-rustvel-app`, which sets everything up for you.

```sh
npx create-rustvel-app@latest
```

On installation you will see these prompts:

```txt
What is your project named?  my-app
Which type of app would you like?  › Full stack (React or Vue)
                                     API only (backend)
                                     Server pages (no JavaScript build)
Which database would you like?  › SQLite
Would you like Docker files?  No
Would you like to initialize a git repository?  Yes
```

Choose **Use recommended defaults** to skip the questions, or **Reuse previous settings** to repeat your last answers. After the prompts, `create-rustvel-app` creates a folder with your project name and installs everything it needs.

Already have the `rustvel` command? These do the same thing:

```sh
rustvel new my-app
```

## Install the rustvel command

Use the package manager you already have. Each installs the same `rustvel` command.

| Package manager | Command |
| --- | --- |
| Homebrew (macOS, Linux) | `brew install hostfog/tap/rustvel` |
| Scoop (Windows) | `scoop bucket add hostfog https://github.com/hostfog/scoop-bucket` then `scoop install hostfog/rustvel` |
| winget (Windows) | `winget install HostFog.Rustvel` |
| AUR (Arch Linux) | `yay -S rustvel-bin` or `paru -S rustvel-bin` |
| cargo-binstall | `cargo binstall rustvel-cli` |
| cargo | `cargo install rustvel-cli` |
| npm, pnpm, yarn, bun | `npx create-rustvel-app@latest` (and `pnpm`/`yarn`/`bun create rustvel-app`) |

Homebrew, Scoop, winget, the AUR and cargo-binstall download a ready-built binary, so they take seconds; `cargo install` compiles it, which takes a few minutes. The binaries are also on each [GitHub release](https://github.com/hostfog/rustvel/releases) with a `SHA256SUMS` file. Whichever you use, building your app still needs Rust (see below); winget installs rustup with it.

Or use the install script:

```sh
# macOS, Linux
curl -fsSL https://raw.githubusercontent.com/hostfog/rustvel/main/install/install.sh | sh
```

```powershell
# Windows
irm https://raw.githubusercontent.com/hostfog/rustvel/main/install/install.ps1 | iex
```

## System requirements

- Rust 1.82 or newer ([rustup.rs](https://rustup.rs)).
- Node.js 20.9 or newer, only for the React, Vue and SPA kits (not for API only).
- macOS, Windows (including WSL) or Linux.
- On Windows, the C++ build tools: install "Build Tools for Visual Studio" with **Desktop development with C++**, then open a new terminal. Without them, `cargo` stops with `linker link.exe not found`.

## Run the app

```sh
cd my-app
rustvel migrate
rustvel serve --watch      # http://127.0.0.1:8000
```

React, Vue and SPA apps also run Vite: use `rustvel dev` to start both together.

## Create with the CLI

`rustvel new [name]` asks the questions above. Pass flags to answer them up front; anything you skip is asked, or defaulted with `--yes`.

```sh
rustvel new my-app --yes
rustvel new my-app --react --ssr --db sqlite
rustvel new my-app --vue --db postgres --docker
rustvel new my-api --api --db postgres
```

| Flag | Meaning |
| --- | --- |
| `--yes`, `-y` | Use recommended defaults, no prompts |
| `--react`, `--vue`, `--spa` | Full stack |
| `--api` | API only: JSON and tokens, no pages, no Node |
| `--live`, `--plain` | Server pages |
| `--db sqlite\|postgres\|mysql` | Database |
| `--ssr` / `--no-ssr` | Server-side rendering (React only) |
| `--docker` / `--no-docker` | Docker (Docker) files |
| `--git` / `--no-git` | Initialise a git repository |
| `--install` / `--no-install` | Run `npm install` |
| `--path <dir>` | Build against a local Rustvel checkout |
| `--reset-preferences` | Forget remembered answers |

When there is no terminal (a script or CI), `rustvel new` never prompts: it uses flags and defaults.

Your answers are remembered, so the next `rustvel new` can offer to reuse them.

## Manual installation

Install the command from a checkout, then create an app:

```sh
cargo install --path crates/rustvel-cli
rustvel new blog --path ~/code/rustvel
```

If an app says `no matching package named rustvel`, the crate isn't on crates.io yet. Run `rustvel link` inside the app (or `rustvel link C:\path\to\rustvel`) and it points the app at your copy.

## The `rustvel` command

Inside an app, `rustvel <command>` runs the app's own command (it is `cargo run -- <command>`), and `rustvel make:*` writes boilerplate:

```sh
rustvel route:list
rustvel make:model Post --migration
rustvel make:controller Post --resource
rustvel migrate
```

`rustvel serve --watch` rebuilds and restarts the app whenever a `.rs` or `.toml` file changes. Views and translations reload by themselves in debug mode.

Run `rustvel --help` for the generators, and `rustvel help` inside an app for every command.

## Upgrading

Update the command, then bump the `rustvel` version in `Cargo.toml`:

```sh
cargo install rustvel-cli --force
cargo update -p rustvel
```
