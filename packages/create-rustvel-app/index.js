#!/usr/bin/env node
// `npx create-rustvel-app@latest my-app`: makes a Rustvel app.
//
// Rustvel is a Rust program, so this only hands over to the `rustvel` command, installing it first with cargo
// when it isn't there. Everything you type after the name (--react --ssr --db postgres --yes ...) goes to
// `rustvel new`.

import { spawnSync } from "node:child_process";

const repo = process.env.RUSTVEL_REPO ?? "https://github.com/hostfog/rustvel";

/** Whether a program can be started. */
function exists(program, args = ["--version"]) {
  const result = spawnSync(program, args, { stdio: "ignore", shell: process.platform === "win32" });
  return !result.error && result.status === 0;
}

function fail(message) {
  console.error(`\n  ${message.split("\n").join("\n  ")}\n`);
  process.exit(1);
}

if (!exists("rustvel")) {
  if (!exists("cargo")) {
    fail("Rustvel needs Rust, and cargo wasn't found.\nInstall it from https://rustup.rs, open a new terminal, and run this again.");
  }
  console.log("\n  Installing the rustvel command (a few minutes the first time)...\n");
  const source = process.env.RUSTVEL_PATH
    ? ["install", "--path", `${process.env.RUSTVEL_PATH}/crates/rustvel-cli`, "--locked", "--force"]
    : ["install", "--git", repo, "rustvel-cli", "--locked", "--force"];
  const install = spawnSync("cargo", source, { stdio: "inherit", shell: process.platform === "win32" });
  if (install.status !== 0) fail("Installing rustvel didn't finish. The messages above say why.");
}

const run = spawnSync("rustvel", ["new", ...process.argv.slice(2)], { stdio: "inherit", shell: process.platform === "win32" });
process.exit(run.status ?? 1);
