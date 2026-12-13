# Installs the `rustvel` command on Windows.
#
#   irm https://raw.githubusercontent.com/hostfog/rustvel/main/install/install.ps1 | iex
#
# It needs Rust (https://rustup.rs). Set $env:RUSTVEL_PATH to a checkout to install from it, or $env:RUSTVEL_REPO
# to use another git address.

$ErrorActionPreference = "Stop"
$repo = if ($env:RUSTVEL_REPO) { $env:RUSTVEL_REPO } else { "https://github.com/hostfog/rustvel" }

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host "  Rustvel needs Rust, and cargo wasn't found."
    Write-Host "  Install it from https://rustup.rs, open a new terminal, and run this again."
    exit 1
}

if ((rustc --version) -match "rustc (\d+)\.(\d+)") {
    if ([int]$Matches[1] -lt 1 -or ([int]$Matches[1] -eq 1 -and [int]$Matches[2] -lt 82)) {
        Write-Host "  Rustvel needs Rust 1.82 or newer. Run: rustup update"
        exit 1
    }
}

Write-Host "  Installing the rustvel command (this takes a few minutes the first time)..."
if ($env:RUSTVEL_PATH) {
    cargo install --path "$env:RUSTVEL_PATH\crates\rustvel-cli" --locked --force
} else {
    # crates.io first; the GitHub source when crates.io can't be reached.
    cargo install rustvel-cli --locked --force
    if ($LASTEXITCODE -ne 0) { cargo install --git $repo rustvel-cli --locked --force }
}
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host ""
Write-Host "  Done. Make an app:"
Write-Host "    rustvel new"
