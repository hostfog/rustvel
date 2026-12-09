import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("../index.js", import.meta.url));

function stub(dir, name, body) {
  const file = join(dir, name);
  writeFileSync(file, `#!/bin/sh\n${body}\n`);
  chmodSync(file, 0o755);
}

function run(path, args) {
  return spawnSync(process.execPath, [script, ...args], { env: { PATH: path, HOME: tmpdir() }, encoding: "utf8" });
}

test("hands everything after the name to `rustvel new`", () => {
  const dir = mkdtempSync(join(tmpdir(), "cra-"));
  stub(dir, "rustvel", `echo "$@" > "${dir}/args"`);
  const result = run(dir, ["shop", "--react", "--ssr", "--db", "postgres", "--yes"]);
  assert.equal(result.status, 0, result.stderr);
  assert.equal(readFileSync(join(dir, "args"), "utf8").trim(), "new shop --react --ssr --db postgres --yes");
});

test("installs the command with cargo when it's missing", () => {
  const dir = mkdtempSync(join(tmpdir(), "cra-"));
  // The fake cargo "installs" rustvel by writing it.
  stub(dir, "cargo", `echo "$@" > "${dir}/cargo-args"\ncat > "${dir}/rustvel" <<'X'\n#!/bin/sh\necho "$@" > "${dir}/args"\nX\nchmod +x "${dir}/rustvel"`);
  const result = run(`${dir}:/usr/bin:/bin`, ["shop"]);
  assert.equal(result.status, 0, result.stderr);
  assert.match(readFileSync(join(dir, "cargo-args"), "utf8"), /^install --git .*rustvel-cli --locked --force/);
  assert.equal(readFileSync(join(dir, "args"), "utf8").trim(), "new shop");
});

test("says what to do when there is no Rust", () => {
  const dir = mkdtempSync(join(tmpdir(), "cra-"));
  const result = run(dir, ["shop"]);
  assert.equal(result.status, 1);
  assert.match(result.stderr, /rustup\.rs/);
});
