#!/usr/bin/env python3
"""Publishes every workspace crate to crates.io, dependencies first.

Safe to run again: a crate whose version is already on crates.io is skipped. crates.io lets an account add only a
few brand-new crates at once (then about one every 10 minutes), so when it answers "too many requests" this waits
and tries again instead of failing.

    CARGO_REGISTRY_TOKEN=... python3 tools/publish-crates.py

To check everything packages and builds first, without publishing: cargo publish --workspace --dry-run
"""
import json
import subprocess
import sys
import time
import urllib.error
import urllib.request

WAIT = 10 * 60  # seconds, between rate-limited attempts
TRIES = 30


def workspace():
    meta = json.loads(subprocess.check_output(["cargo", "metadata", "--no-deps", "--format-version", "1"]))
    members = set(meta["workspace_members"])
    packages = [p for p in meta["packages"] if p["id"] in members and p.get("publish") != []]
    return {p["name"]: p for p in packages}


def order(packages):
    """Dependencies before the crates that use them (dev-dependencies included: crates.io needs those too)."""
    done, out = set(), []

    def visit(name, path=()):
        if name in done:
            return
        if name in path:
            sys.exit(f"Dependency cycle: {' -> '.join(path + (name,))}")
        for dep in packages[name]["dependencies"]:
            if dep["name"] in packages and dep.get("req") != "*":
                visit(dep["name"], path + (name,))
        done.add(name)
        out.append(name)

    for name in sorted(packages):
        visit(name)
    return out


def published(name, version):
    req = urllib.request.Request(
        f"https://crates.io/api/v1/crates/{name}/{version}", headers={"User-Agent": "rustvel-release"}
    )
    try:
        with urllib.request.urlopen(req, timeout=30):
            return True
    except urllib.error.HTTPError as err:
        if err.code == 404:
            return False
        raise


def main():
    packages = workspace()
    for name in order(packages):
        version = packages[name]["version"]
        if published(name, version):
            print(f"  {name} {version}: already on crates.io")
            continue
        for attempt in range(1, TRIES + 1):
            run = subprocess.run(["cargo", "publish", "-p", name], capture_output=True, text=True)
            output = run.stdout + run.stderr
            if run.returncode == 0:
                print(f"  {name} {version}: published")
                break
            if "429" in output or "Too Many Requests" in output or "rate limit" in output.lower():
                print(f"  {name}: crates.io rate limit, waiting {WAIT // 60} minutes (try {attempt}/{TRIES})")
                time.sleep(WAIT)
                continue
            sys.exit(f"{name} {version} failed:\n{output}")
        else:
            sys.exit(f"{name}: still rate limited after {TRIES} tries")


if __name__ == "__main__":
    main()
