# leanXMSS cache benchmark

How long does it take to get the first verified authentication path after
importing a full-range [ERC-8519 tree cache](https://ercs.ethereum.org/ERCS/erc-8519#tree-cache)?
This CPU benchmark compares levels 10, 12, 14 and 20 using
[ethereum/eth-xmss-vrf v0.4.1](https://github.com/ethereum/eth-xmss-vrf/tree/v0.4.1).
It uses one public test key with 2³² leaves. There is no need for a GPU,
validator key, mnemonic or full tree generation.

## Run with Docker

[ethdreamer/xmss-cache-bench](https://hub.docker.com/r/ethdreamer/xmss-cache-bench)
includes the public fixture and release binary. Docker selects `linux/amd64`
or `linux/arm64` automatically. Use the native platform for timing.

```sh
docker run --rm ethdreamer/xmss-cache-bench --html - > report.html
```

Both tables appear in the terminal. Open `report.html` to change the number
of keys and RAM strategy. The `--html -` option sends HTML to stdout and
the tables to stderr. Leave off `-t` so Docker keeps the two streams
separate. Without `--html -`, the default report stays inside the temporary
container and disappears on exit.

```sh
# Quick check
docker run --rm ethdreamer/xmss-cache-bench --levels 10,12,14 --trials 1

# Save raw results from a specific release
docker run --rm ethdreamer/xmss-cache-bench:0.1.0 --label "i9-9900K" --json > i9.json
```

The container runs as a non-root user and needs no network access after
the image is pulled. Docker Desktop CPU limits and emulation can affect
timings, so check the architecture and worker count in the output.

## Run from source

Install Git, Python 3.9+ and [Rust with Cargo](https://rustup.rs/) 1.89+.
Allow about 1 GiB of available RAM for setup and verification.

```sh
git clone https://github.com/ethDreamer/xmss-cache-bench.git
cd xmss-cache-bench
python3 bench.py
```

The first run downloads a pinned Rust crate, an 80 MiB public fixture and
the dependencies in `Cargo.lock`. It compiles in release mode and uses the
available CPU parallelism. Results stay on your machine.

The terminal shows **per-key results** and **fleet estimates**. Open
`target/xmss-cache.html` in a browser to change the number of keys and the
RAM strategy without running the benchmark again. The report works offline.
The default is 100 keys with only the upper tree retained.

### Customize a run

```sh
# Fast smoke test
python3 bench.py --levels 10,12,14 --trials 1

# Choose the worker count, initial fleet settings and report filename
python3 bench.py --threads 8 --keys 500 --ram staged --html eight-workers.html

# Save individual trials and an interactive report from the same run
python3 bench.py --label "Intel Core i9-9900K" --html i9.html --json > i9.json

# Compare median time to the first verified path with the included reference run
python3 compare.py examples/m3-max.json i9.json
```

Use `--levels` for any comma-separated subset of 10 through 20. Use
`--ram upper`, `--ram staged` or `--ram active`. With `--json`, stdout contains
only JSON and HTML is written only if you supply `--html`. Progress goes to
stderr. Run `python3 bench.py --help` for the full set of options.

For hardware comparisons, keep the revision, trial count and levels the same.
Use a fixed thread count for equal parallelism or omit `--threads` to compare
whole machines. Record the CPU model in `--label`. The included
[M3 Max sample](examples/m3-max.json) used 16 workers and seven measured
trials per level with the default release build.

## What the timer covers

The benchmark starts with one decoded array of nodes at level `L`. Every
level uses the same deterministic leaf indices, one discarded warm-up and
seven measured trials by default.

1. **Verify cache.** Fold all cached nodes to the known public root, saving
   the upper part of the authentication path.
2. **Build active subtree and check path.** Generate the 2ᴸ leaves beneath
   the selected cached node, rebuild their subtree and compare its root
   with that node. Verify the complete 32-sibling path against the public root.
3. **First path ready.** Measure elapsed time across both phases. The
   report takes each median independently and gives the minimum and maximum
   total times across the measured trials.

Downloads, disk I/O, decoding, fixture validation, conversion between levels,
password derivation, signing and persistence are outside the timer. These
results describe CPU work for a newly imported cache. Actual validator
startup includes other work. Subsequent jumps to unprepared subtrees may
repeat the lower phase. Sequential access allows precomputation.

## Reading the storage and RAM estimates

The file contains a two-byte header and 2^(32−L) nodes of 20 bytes each.
The RAM rows model three ways a signer could retain tightly packed nodes.

| RAM setting | Nodes retained |
| --- | --- |
| `upper` | All nodes from the cached level through the root |
| `staged` | Upper tree, levels 10 through L−1 of the active subtree, and one 1,024-leaf subtree below level 10 |
| `active` | Upper tree plus every node below one cached node |

Shared nodes count once. These are calculated payload sizes. The benchmark
itself discards intermediate layers and uses temporary buffers. Process RSS,
allocator overhead, the VRF cache and signing history are excluded. Fleet
estimates multiply the per-key sizes and median startup time by the key
count, assuming keys are loaded serially with the selected workers.

## Implementation and fixture

The source of the fixture is the builder seed in
[ERC-8517 test case 2](https://ercs.ethereum.org/ERCS/erc-8517#test-case-2),
path `m/5326/3600/1/1/0`. The [release asset](https://github.com/ethDreamer/xmss-cache-bench/releases/tag/fixture-v1)
contains the ERC-8519 v1 level-10 header and 4,194,304 public nodes.
Its SHA-256 is `ea7fa499a8e279276da148dd9486099ce2728c40b8755a2a686bfac88e0fbdea`.
The runner checks the hash, converts the header to the native full-range
encoding and validates the seed, parameter and root using upstream
`SecretKey::from_cache_bytes` before timing. The benchmark never signs.

The [upstream loader](https://github.com/ethereum/eth-xmss-vrf/blob/v0.4.1/src/xmss/keygen.rs)
fixes the cached level at 10. To measure the other levels, `bench.py`
checks the published crate's SHA-256 and unpacks it under `.deps/`.
It appends an include and a re-export for [bridge.rs](bridge.rs) to that
private copy. The adapter calls upstream parameter derivation, batched
WOTS leaf generation, batched parent hashing and single-node hashing.
The benchmark supplies the traversal and Rayon scheduling for **all**
levels, including 10. It uses batches of 64 leaves and up to 2,048 parent
nodes. The alternative levels are experimental and require this adapter.

## Development

```sh
python3 bench.py --prepare
cargo test --release --locked
cargo clippy --release --locked --all-targets -- -D warnings
cargo fmt --check
rustfmt --edition 2024 --check bridge.rs
```

Once the inputs and Cargo dependencies are cached, you can run
`cargo run --release --locked --offline -- --levels 10,12,14,20` from the
repository root. To run the compiled binary on a compatible machine, copy
`target/release/xmss-cache-bench` and `.deps/erc8517-case2-l10.treecache`,
preserving the fixture's relative path from the working directory.

To build the Docker image for the local platform, run
`docker build -t xmss-cache-bench .`. The multi-platform build uses the
host Rust compiler and a cross-linker for the other architecture.

```sh
docker buildx build --platform linux/amd64,linux/arm64 \
  --build-arg VCS_REF="$(git rev-parse HEAD)" \
  --tag xmss-cache-bench:local --output type=oci,dest=target/xmss-cache-bench.tar .
```
