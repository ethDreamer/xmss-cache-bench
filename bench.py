#!/usr/bin/env python3
"""Prepare the two pinned inputs, then pass the command line through to Rust."""
from hashlib import sha256
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
from urllib.request import urlopen

ROOT = Path(__file__).resolve().parent
DEPS = ROOT / ".deps"
CRATE = "eth-xmss-vrf-0.4.1"
CRATE_URL = f"https://static.crates.io/crates/eth-xmss-vrf/{CRATE}.crate"
CRATE_HASH = "84273657ed3450cc4fd7286b1f4e3e10e47a1948187eb15a8ce628e1a5ae40d5"
FIXTURE_URL = ("https://github.com/ethDreamer/xmss-cache-bench/releases/download/"
               "fixture-v1/erc8517-case2-l10.treecache")
FIXTURE_HASH = "ea7fa499a8e279276da148dd9486099ce2728c40b8755a2a686bfac88e0fbdea"


def checked_file(url, expected):
    path = DEPS / url.rsplit("/", 1)[-1]
    with tempfile.TemporaryDirectory(dir=DEPS) as tmp:
        src = path
        if not path.exists():
            print(f"Downloading {url}", file=sys.stderr)
            src = Path(tmp) / path.name
            with urlopen(url, timeout=120) as response, src.open("wb") as out:
                shutil.copyfileobj(response, out)
        digest = sha256()
        with src.open("rb") as file:
            for chunk in iter(lambda: file.read(1024 * 1024), b""):
                digest.update(chunk)
        if digest.hexdigest() != expected:
            sys.exit(f"SHA-256 mismatch for {path.name}. Remove {path} and retry.")
        if src != path:
            src.replace(path)
    return path


def prepare_crate():
    # Only append the adapter and re-export it. No substitution in upstream code.
    additions = {
        "src/xmss/keygen.rs": b'\ninclude!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../bridge.rs"));\n',
        "src/xmss/mod.rs": b"\npub use keygen::bench;\n",
    }
    with tarfile.open(checked_file(CRATE_URL, CRATE_HASH), "r:gz") as archive:
        for entry in archive:
            if not entry.isfile():
                continue
            name = Path(entry.name).relative_to(CRATE)
            if ".." in name.parts:
                sys.exit("Invalid crate path")
            path = DEPS / CRATE / name
            data = archive.extractfile(entry).read() + additions.get(name.as_posix(), b"")
            if not path.exists() or path.read_bytes() != data:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)


def main(args):
    DEPS.mkdir(exist_ok=True)
    prepare_crate()
    if not any(a in ("-h", "--help", "-V", "--version") for a in args):
        checked_file(FIXTURE_URL, FIXTURE_HASH)
    if args == ["--prepare"]:
        return 0
    return subprocess.call(["cargo", "run", "--release", "--locked", "--", *args], cwd=ROOT)


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except (OSError, tarfile.TarError) as error:
        sys.exit(f"Setup failed: {error}")
