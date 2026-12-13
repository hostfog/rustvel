# Publishing Rustvel

Pushing a tag publishes Rustvel to every package manager at once:

```sh
git tag v1.0.0 && git push origin v1.0.0
```

The [release workflow](.github/workflows/release.yml) checks that the tag matches `Cargo.toml` and
`package.json`, runs the tests, and then does the following:

| Channel | What users run | Needs |
| --- | --- | --- |
| crates.io | `cargo add rustvel`, `cargo install rustvel-cli` | `CARGO_REGISTRY_TOKEN` |
| npm | `npx`/`pnpm`/`yarn`/`bun create rustvel-app` | `NPM_TOKEN` |
| GitHub release | download the binaries, `cargo binstall rustvel-cli` | nothing (built in) |
| Homebrew | `brew install hostfog/tap/rustvel` | `TAP_GITHUB_TOKEN` + `hostfog/homebrew-tap` repo |
| Scoop | `scoop install hostfog/rustvel` | `TAP_GITHUB_TOKEN` + `hostfog/scoop-bucket` repo |
| winget | `winget install HostFog.Rustvel` | `WINGET_GITHUB_TOKEN` |
| AUR | `yay -S rustvel-bin` | `AUR_SSH_PRIVATE_KEY` |

If a channel's secret isn't set, that channel is skipped and the run shows a notice saying so. That means you
can release first and set channels up later. Re-running the workflow is safe, because anything already published
is skipped.

The first release of the crates takes a few hours, because crates.io only accepts about one brand-new crate every
10 minutes. The binaries and the GitHub release don't wait for that. npm, Homebrew, Scoop, winget and the AUR do
wait, because a new app needs the crates on crates.io.

Add secrets under **Settings → Secrets and variables → Actions → New repository secret** in `hostfog/rustvel`.

## One-time setup

### crates.io: `CARGO_REGISTRY_TOKEN`

1. Sign in at [crates.io](https://crates.io) with GitHub. Your account needs a verified email address.
2. Go to **Account Settings → API Tokens → New Token** and give it the `publish-new` and `publish-update` scopes.
3. After the first release, add co-owners if you need them: `cargo owner --add github:hostfog:maintainers <crate>`.

### npm: `NPM_TOKEN`

1. Sign in at [npmjs.com](https://www.npmjs.com) and turn on two-factor authentication.
2. Go to **Access Tokens → Generate New Token → Granular Access Token**, with read and write access to packages.
   The token needs to be able to create `create-rustvel-app`. Allow "bypass 2FA" so CI can publish.

### Homebrew and Scoop: `TAP_GITHUB_TOKEN`

1. Create two **public** repositories under the `hostfog` account, each with a README:
   - `hostfog/homebrew-tap`. The name has to start with `homebrew-` so that `brew install hostfog/tap/rustvel`
     can find it. The workflow writes `Formula/rustvel.rb` there.
   - `hostfog/scoop-bucket`. The workflow writes `bucket/rustvel.json` there.
2. Create a **fine-grained personal access token** at [github.com/settings/tokens](https://github.com/settings/personal-access-tokens/new).
   Set the resource owner to `hostfog`, give it access to only those two repositories, and set
   **Contents: Read and write**.
3. Save it as `TAP_GITHUB_TOKEN`.

### winget: `WINGET_GITHUB_TOKEN`

winget packages live in [microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs). Each release opens a
pull request there using [wingetcreate](https://github.com/microsoft/winget-create).

1. Create a **classic** personal access token with the `public_repo` scope. wingetcreate doesn't support
   fine-grained tokens. The account the token belongs to gets a fork of `winget-pkgs`.
2. Save it as `WINGET_GITHUB_TOKEN`.
3. Microsoft's bots and moderators review the first pull request (for the new `HostFog.Rustvel` package)
   before merging it. This usually takes a few days. Later versions are usually merged automatically once the
   checks pass. The package shows up in `winget search rustvel` after the merge.

### AUR: `AUR_SSH_PRIVATE_KEY`

1. Create an account at [aur.archlinux.org](https://aur.archlinux.org/register).
2. Make a key just for this: `ssh-keygen -t ed25519 -C "rustvel AUR" -f aur_rustvel -N ""`.
3. Paste `aur_rustvel.pub` into **My Account → SSH Public Key** on the AUR.
4. Save the whole contents of `aur_rustvel`, the private key, as `AUR_SSH_PRIVATE_KEY`. Then delete the local
   copy.

The package `rustvel-bin` is created the first time the workflow pushes to it.

## Checking a release

- `brew install hostfog/tap/rustvel && rustvel --version`
- `scoop bucket add hostfog https://github.com/hostfog/scoop-bucket && scoop install hostfog/rustvel`
- `winget install HostFog.Rustvel`, once the pull request is merged
- `yay -S rustvel-bin`
- `cargo binstall rustvel-cli`. It should say it's downloading, not compiling.

## Writing the manifests by hand

`tools/package-manifests.py` writes the Homebrew formula, the Scoop manifest, the winget manifests and the
PKGBUILD from the release's checksum files. To see exactly what will be published, or to fix a channel by hand:

```sh
gh release download v1.0.0 --repo hostfog/rustvel --pattern '*.sha256' --dir sums
python3 tools/package-manifests.py --version 1.0.0 --checksums sums --out packages
```

## Not covered yet

- **Chocolatey, Nix (nixpkgs), Debian/Ubuntu (apt) and Fedora (dnf).** Each of these needs its own maintainer
  account or review process. The static Linux binaries on the release work on any distribution in the meantime.
- **Signed binaries.** macOS users installing with Homebrew aren't affected. A binary downloaded by hand from the
  release may need `xattr -d com.apple.quarantine rustvel` on macOS, and Windows SmartScreen may warn the first
  time it runs.
