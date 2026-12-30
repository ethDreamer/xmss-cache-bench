#!/usr/bin/env python3
"""Prepare pinned benchmark inputs, then pass the command line through to Rust."""
import argparse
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
SIGNER_REV = "3019616e8632016698a33dfd8f62f0008fdd05b5"
SIGNER_URL = f"https://api.github.com/repos/ethereum/eth-xmss-vrf/tarball/{SIGNER_REV}"
SIGNER_HASH = "cc8eeaf6b9e90a3209a5b57ac8f886aa2c27c2deee907f3e7b82fb932b602fe2"
VRF_FIXTURE = DEPS / "erc8517-case0-l13.vrfcache"
VRF_HASH = "753280be82655a7a5bfc44e9bbd7ef94a3e69c787e1f658738d5360b3aedc88b"


def check_hash(path, expected):
    digest = sha256()
    with path.open("rb") as file:
        for chunk in iter(lambda: file.read(1024 * 1024), b""):
            digest.update(chunk)
    if digest.hexdigest() != expected:
        sys.exit(f"SHA-256 mismatch for {path.name}. Remove {path} and retry.")


def prepare_vrf():
    if VRF_FIXTURE.exists():
        check_hash(VRF_FIXTURE, VRF_HASH)
        return
    # Generate once, outside all benchmark timers. An interrupted run must
    # never leave a partial cache where another invocation can load it.
    with tempfile.TemporaryDirectory(dir=DEPS) as tmp:
        out = Path(tmp) / VRF_FIXTURE.name
        subprocess.run(["cargo", "run", "--release", "--locked", "--example",
                        "vrf_fixture", "--", str(out)], check=True, cwd=ROOT)
        check_hash(out, VRF_HASH)
        out.replace(VRF_FIXTURE)


def checked_file(url, expected):
    path = DEPS / url.rsplit("/", 1)[-1]
    with tempfile.TemporaryDirectory(dir=DEPS) as tmp:
        src = path
        if not path.exists():
            print(f"Downloading {url}", file=sys.stderr)
            src = Path(tmp) / path.name
            with urlopen(url, timeout=120) as response, src.open("wb") as out:
                shutil.copyfileobj(response, out)
        check_hash(src, expected)
        if src != path:
            src.replace(path)
    return path


def write_changed(path, data):
    if not path.exists() or path.read_bytes() != data:
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)


def prepare_signer():
    # Keep the production L13 module intact. Compile the same CPU loader and
    # sign.rs for each other level, sharing the stock verifier and SIMD kernels.
    dest = DEPS / "upstream-signer"
    xmss = dest / "src/xmss"
    with tarfile.open(checked_file(SIGNER_URL, SIGNER_HASH), "r:gz") as archive:
        for entry in archive:
            if not entry.isfile():
                continue
            name = Path(entry.name).relative_to(f"ethereum-eth-xmss-vrf-{SIGNER_REV[:7]}")
            if ".." in name.parts or name.is_absolute():
                raise ValueError("Invalid signer source path")
            if name.parts[0] != "src" and str(name) not in ("Cargo.toml", "LICENSE-APACHE", "LICENSE-MIT"):
                continue
            data = archive.extractfile(entry).read()
            if str(name) == "src/xmss/mod.rs":
                data += b'\ninclude!("bench_levels.rs");\n'
            write_changed(dest / name, data)

    keygen = (xmss / "keygen.rs").read_bytes()
    original = b"pub(super) const CACHED_LEVEL: usize = 13;"
    if keygen.count(original) != 1:
        raise ValueError("Unexpected upstream XMSS cache level")
    modules = []
    for level in range(10, 21):
        if level == 13:
            continue
        filename = f"bench_keygen_{level}.rs"
        write_changed(xmss / filename, keygen.replace(original, original.replace(b"13", str(level).encode())))
        # Explicit paths reuse the unchanged signing method, with its sibling
        # keygen module supplying the same constant to the loader and Tree::path.
        module = f'''use super::*;
#[path = "{filename}"]
mod keygen;
#[path = "sign.rs"]
mod sign;
pub use self::keygen::SecretKey;
'''
        write_changed(xmss / f"level{level}.rs", module.encode())
        modules.append(f'#[path = "level{level}.rs"] pub mod level{level};\n')
    write_changed(xmss / "bench_levels.rs", "".join(modules).encode())


def prepare_crate():
    # Add adapters inside the pinned modules without replacing any algorithms.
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
            if name.as_posix() == "src/vrf/mod.rs":
                # Unlike XMSS, the VRF prover module is inline.
                marker = b"\nmod proving {\n"
                if data.count(marker) != 1:
                    raise ValueError("unexpected VRF prover layout")
                data = data.replace(marker, marker + (
                    b'    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../vrf_bridge.rs"));\n'
                ))
                data += b'\n#[cfg(feature = "std")]\npub use proving::bench;\n'
            write_changed(path, data)


def main(args):
    DEPS.mkdir(exist_ok=True)
    prepare_crate()
    prepare_signer()
    parser = argparse.ArgumentParser(add_help=False, allow_abbrev=False)
    parser.add_argument("--tree", default="both", choices=["xmss", "vrf", "both"])
    parser.add_argument("--prepare", action="store_true")
    options, remaining = parser.parse_known_args(args)
    if options.prepare and remaining:
        sys.exit("Use --prepare alone or with --tree xmss|vrf|both")
    if not any(a in ("-h", "--help", "-V", "--version") for a in args):
        if options.tree != "vrf":
            checked_file(FIXTURE_URL, FIXTURE_HASH)
        if options.tree != "xmss":
            prepare_vrf()
    if options.prepare:
        return 0
    return subprocess.call(["cargo", "run", "--release", "--locked", "--", *args], cwd=ROOT)


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except (OSError, ValueError, subprocess.CalledProcessError, tarfile.TarError) as error:
        sys.exit(f"Setup failed: {error}")
