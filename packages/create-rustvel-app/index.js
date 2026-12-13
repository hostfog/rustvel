#!/usr/bin/env node
// `npx create-rustvel-app@latest my-app`: makes a Rustvel app. (Also `pnpm create rustvel-app`, `yarn create
// rustvel-app` and `bun create rustvel-app`.)
//
// Rustvel is a Rust program, so this only hands over to the `rustvel` command: it installs it with cargo, from
// crates.io, when it's missing or older than this package. Everything you type after the name (--react --ssr
// --db postgres --yes ...) goes to `rustvel new`.

import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";

const { version } = JSON.parse(readFileSync(new URL("./package.json", import.meta.url), "utf8"));
const repo = process.env.RUSTVEL_REPO ?? "https://github.com/hostfog/rustvel";
const shell = process.platform === "win32";

/** Runs a program quietly; its output, or null when it can't be started or fails. */
function output(program, args) {
  const result = spawnSync(program, args, { encoding: "utf8", shell });
  return !result.error && result.status === 0 ? result.stdout : null;
}

function fail(message) {
  console.error(`\n  ${message.split("\n").join("\n  ")}\n`);
  process.exit(1);
}

/** -1, 0 or 1, comparing "1.2.3" versions. */
function compare(a, b) {
  const [x, y] = [a, b].map((v) => v.split(".").map((n) => parseInt(n, 10) || 0));
  for (let i = 0; i < 3; i++) if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) < (y[i] ?? 0) ? -1 : 1;
  return 0;
}

function install() {
  const cargo = (args) => spawnSync("cargo", args, { stdio: "inherit", shell }).status === 0;
  if (process.env.RUSTVEL_PATH) {
    return cargo(["install", "--path", `${process.env.RUSTVEL_PATH}/crates/rustvel-cli`, "--locked", "--force"]);
  }
  // crates.io first; the GitHub source when crates.io can't be reached or doesn't have this version yet.
  return (
    cargo(["install", "rustvel-cli", "--version", version, "--locked", "--force"]) ||
    cargo(["install", "--git", repo, "rustvel-cli", "--locked", "--force"])
  );
}

const installed = output("rustvel", ["--version"]);
const current = installed?.match(/(\d+\.\d+\.\d+)/)?.[1];
const missing = installed === null;
const outdated = current !== undefined && compare(current, version) < 0;

if (missing || outdated) {
  if (output("cargo", ["--version"]) === null) {
    if (missing) {
      fail("Rustvel needs Rust, and cargo wasn't found.\nInstall it from https://rustup.rs, open a new terminal, and run this again.");
    }
    console.log(`\n  rustvel ${current} is installed; ${version} needs cargo to update. Going on with ${current}.\n`);
  } else {
    console.log(
      missing
        ? "\n  Installing the rustvel command (a few minutes the first time)...\n"
        : `\n  Updating the rustvel command from ${current} to ${version}...\n`,
    );
    if (!install()) {
      if (missing) fail("Installing rustvel didn't finish. The messages above say why.");
      console.log(`\n  Updating didn't finish; going on with rustvel ${current}.\n`);
    }
  }
}

const run = spawnSync("rustvel", ["new", ...process.argv.slice(2)], { stdio: "inherit", shell });
process.exit(run.status ?? 1);
