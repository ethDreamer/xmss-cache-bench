# leanXMSS and leanVRF cache benchmark

Compare the disk space, memory and time needed to load a leanXMSS key, sign
its first message, sign subsequent messages, build authentication paths and
produce leanVRF proofs.
All modes use public full-height test keys. Signing uses the CPU implementation from
[eth-xmss-vrf 0.6.1](https://github.com/ethereum/eth-xmss-vrf/tree/3c8f5d4070933b8ed6027b715d50b6ce11b03e44), which retains the active signing subtree.
The traversal and VRF benchmarks use
[eth-xmss-vrf v0.4.1](https://github.com/ethereum/eth-xmss-vrf/tree/v0.4.1).
No validator key, mnemonic or GPU is needed.

| Mode | Default cache levels | What it measures |
| --- | --- | --- |
| `--tree xmss` | 10, 12, 13, 14, 16 | Cache read, signer load, first signature, same-subtree signature, signature across a subtree boundary, first path, sequential lookups, next-subtree preparation and rollover |
| `--tree vrf` | 13, 14, 15, 16, 17, 18 | First proof, boundary checks, reuse within a subtree and a jump to a different subtree |
| `--tree both` (default) | Both sets | All timings plus combined fleet estimates |

## Run with Docker

Run the published image to measure the XMSS signer at levels 10 through 14. Docker selects the native arm64 or amd64 image.

```sh
docker run --rm ethdreamer/xmss-cache-bench:0.6.0 \
  --tree xmss --levels 10,11,12,13,14 --trials 7 --html - > report.html
```

The tables appear in the terminal. Open `report.html` to explore the
independent XMSS and VRF levels, key count and memory settings offline.
The `--html -` option sends HTML to stdout and tables to stderr. Leave off
`-t` to keep the streams separate. Docker Desktop CPU limits and emulation
can affect timings.

```sh
docker run --rm ethdreamer/xmss-cache-bench:0.6.0 --tree vrf --trials 1
docker run --rm ethdreamer/xmss-cache-bench:0.6.0 --tree both --json > results.json
```

The image includes the public fixtures. The container runs as a non-root
user and needs no network access after the build.

## Run from source

Install Git, Python 3.9+ and [Rust with Cargo](https://rustup.rs/) 1.89+.
Allow about 1 GiB of available RAM for setup and verification.

```sh
git clone https://github.com/ethDreamer/xmss-cache-bench.git
cd xmss-cache-bench
python3 bench.py
```

The first run downloads the pinned Rust crate, signer source and Cargo
dependencies. XMSS downloads an 80 MiB public fixture. VRF generates a 20 MiB
fixture on this CPU once, which can take several minutes. The setup runs before timing and
prints progress to stderr. Subsequent runs reuse the validated files in
`.deps/`. Use `python3 bench.py --prepare` to do setup separately.

Open `target/xmss-cache.html` to explore the results. The default fleet
size is 100 validators. The report runs offline.

### Customize a run

```sh
# Fast smoke test
python3 bench.py --levels 12,13 --vrf-levels 15,16 --trials 1

# Measure the real signer at every level from 10 through 14
python3 bench.py --tree xmss --levels 10,11,12,13,14 --trials 7 --json > signing.json

# Run either benchmark independently
python3 bench.py --tree xmss --levels 10,12,13
python3 bench.py --tree vrf --vrf-levels 14,15,16,17

# Include the active and next subtrees in the fleet memory estimate
python3 bench.py --ram prefetch --levels 10,12,13,16

# Choose the worker count, initial fleet settings and report filename
python3 bench.py --threads 8 --keys 500 --ram staged --html eight-workers.html

# Save individual trials and an interactive report from the same run
python3 bench.py --label "Intel Core i9-9900K" --html i9.html --json > i9.json

# Compare medians across machines (older reports may only have XMSS data)
python3 compare.py examples/m3-max.json i9.json
```

Use `--levels` for any comma-separated subset of XMSS levels 10 through 20,
and `--vrf-levels` for VRF levels 13 through 18. In VRF-only mode,
`--levels` aliases `--vrf-levels`. XMSS level 20 is
opt-in because each sequential trial visits 1,048,576 paths. The `--ram`
options are `upper`, `staged`, `active` and `prefetch`. They change only
the fleet memory estimate. With `--json`, stdout contains
only JSON and HTML is written only if you supply `--html`. Progress and tables go to
stderr in JSON mode. Run `python3 bench.py --help` for the full set of options.

For hardware comparisons, keep the revision, trial count and levels the same.
`--threads` controls parallel XMSS builds. VRF timings use the upstream
single-threaded prover with its CPU-specific batching. Fixture generation
uses the available CPU workers. Record the CPU model in `--label`. The included
[M3 Max sample](examples/m3-max.json) used 16 workers and seven measured
trials per level with the original release build.

## What the timer covers

### XMSS signing

Each level from 10 through 20 has a CPU signer compiled from the same
[upstream revision](https://github.com/ethereum/eth-xmss-vrf/tree/3c8f5d4070933b8ed6027b715d50b6ce11b03e44).
L13 calls the stock signer directly. The other variants change the single
internal `CACHED_LEVEL` constant. The upstream loader checks the node count
for that level, constructs the upper tree and checks the trusted public root.
The first signature builds and retains the active subtree. A signature in a
different subtree evicts it and builds the requested one.

For each level, setup writes one full-range ERC-format cache to a temporary
file. Each trial opens it afresh, reads the bytes and adapts the header,
calls `SecretKey::from_cache_bytes`, then times the first `SecretKey::sign`
on that key. The total is elapsed time across all three phases. Each trial
uses the same message and leaf as its counterpart at every other level.
Verification against the fixture public key and hashing the signature for
comparison happen after the timer stops. JSON includes the raw phases and
signature SHA-256 for every measured trial. One warm-up is discarded.

The benchmark also measures two calls on a retained key at each cache level.

- **Same-subtree signature.** Sign the preceding leaf, then time signing the
  target inside the same subtree. The target and message match the fresh-key
  trial. JSON records the samples in `steady_signing_trials`.
- **First signature across a subtree boundary.** Sign the last leaf of one
  subtree, then time signing the first leaf of the next subtree. That call
  evicts the old subtree and builds its replacement. A separate freshly
  loaded key signs the same boundary leaf and message for comparison. All
  levels use the same nonzero boundary leaves, chosen at multiples of 2²⁰.
  JSON records both times in `boundary_signing_trials`.

Each signature is verified outside the timed call. Each retained-key result
must match the fresh-key signature for its target leaf.

The file is in the OS page cache. Keystore decryption, process startup,
validator duties and durable signing-state updates are outside these timings.
The CPU signer runs on one thread. `--threads` controls the separate parallel
path measurements.

### XMSS authentication-path startup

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

### Sequential XMSS paths

A separate run retains the verified upper tree and builds the active subtree
before timing. Each trial starts at the beginning of the subtree selected by
the startup trial and walks all 2ᴸ leaves in order. If the selected subtree is
the last one, the walk starts one subtree earlier. The benchmark discards one
warm-up and reports the median across trials for each metric.

| Metric | What it measures |
| --- | --- |
| Rebuild + check path | The lower phase from the startup table, with the upper path available |
| Amortized rebuild/path | That parallel wall time divided by 2ᴸ, assuming every path gets used |
| Cached path lookup | Mean time to assemble 32 siblings from retained nodes, timed in batches of 64 |
| Incremental preparation/path | Mean time on one thread to generate one leaf of the next subtree and all newly completed parents, including the final subtree root check |
| Rollover without precomputation | Build the next subtree in parallel, check its root and look up its first path |
| Rollover with precomputation | Swap in the completed subtree and look up the same first path |

The incremental measurement runs inline. It includes neither initial buffer
reservation nor scheduling a background worker. Parallel rebuilds use the
configured worker pool, so the amortized estimate and the measured time on
one thread can differ considerably. A prepared rollover measures only the
handoff and lookup. Its single sample per trial can be close to clock resolution.

Every lookup is checked against the public root outside the sequential timers.
Both rollover paths must also match byte for byte. Skipped leaves, restarts
and jumps to other subtrees can leave less time for preparation. The benchmark
does not simulate a validator duty schedule.

### VRF proofs

The benchmark uses the same deterministic test slots at every level. Each
level gets one warm-up and seven measured trials by default. The cache is
converted to the selected level outside the timer.

- **Verify cache** copies the decoded nodes into the key, reconstructs all
  higher levels and checks the resulting 40-byte root.
- **First proof** uses the upstream prover to derive the slot secret and
  rebuild its 2ᴸ-leaf subtree. The first verified total measures the elapsed
  time from the start of the cache check through proof verification.
- **Boundary checks** generate and verify proofs at slots 0 and 2³²−1. The
  upstream loader performs both on import. The report shows their cost
  separately so the first proof metric can be compared across strategies.
  Each trial's load cost combines the upper-tree check with these two checks.
- **Same subtree** measures a second proof with the active public nodes
  retained. The new slot differs by bit 12, placing it in a different
  1,024-slot secret batch. The signer derives its secret again. Building
  the active cache for this comparison happens outside the timer.
- **Different subtree** jumps to a distant deterministic slot and uses the
  upstream prover again. Both subsequent proofs are verified outside their
  generation timers. These two requests isolate cache hits and misses.
  Their frequency depends on the application.

The VRF cache size models a proposed two-byte version and level header plus
40 bytes per node. The native library uses an eight-byte slot range header.
For each tree, upper RAM includes all nodes from the cache level to the
root. Retaining an active subtree adds all nodes below one cached node.
Transient secrets and scratch space are excluded.

## Reading the storage and RAM estimates

The XMSS file contains a two-byte header and 2^(32−L) nodes of 20 bytes each.
The RAM rows model four ways a signer could retain tightly packed nodes.

| RAM setting | Nodes retained |
| --- | --- |
| `upper` | All nodes from the cached level through the root |
| `staged` | Upper tree, levels 10 through L−1 of the active subtree, and one 1,024-leaf subtree below level 10 |
| `active` | Upper tree plus every node below one cached node |
| `prefetch` | Upper tree plus both the active subtree and its successor |

Shared nodes count once. These are calculated payload sizes. The parallel
path benchmark discards intermediate layers. Sequential trials retain the
upper tree and up to two complete lower subtrees. Estimates exclude allocator overhead, temporary
buffers, process overhead and signing history. Fleet estimates multiply
per-key node sizes and medians by the key count, assuming serial key loads.
The combined time adds the XMSS file-to-first-signature median and the first
verified VRF proof median. The two components use separate test keys.

## Implementation and fixtures

The XMSS fixture uses the historical ERC-8517 test case 2 builder seed,
path `m/5326/3600/1/1/0`. The [release asset](https://github.com/ethDreamer/xmss-cache-bench/releases/tag/fixture-v1)
contains the ERC-8519 v1 level-10 header and 4,194,304 public nodes.
Its SHA-256 is `ea7fa499a8e279276da148dd9486099ce2728c40b8755a2a686bfac88e0fbdea`.
The runner checks the hash, converts the header to the native full-range
encoding and validates the seed, parameter and root using upstream
`SecretKey::from_cache_bytes` before timing.

For the parallel path measurements, the [v0.4.1 loader](https://github.com/ethereum/eth-xmss-vrf/blob/v0.4.1/src/xmss/keygen.rs)
fixes the cached level at 10. To measure the other levels, `bench.py`
checks the published crate's SHA-256 and unpacks it under `.deps/`.
It appends an include and a re-export for [bridge.rs](bridge.rs) to that
private copy. The adapter calls upstream parameter derivation, batched
WOTS leaf generation, batched parent hashing and single-node hashing.
The benchmark supplies the traversal and Rayon scheduling for **all**
levels, including 10. Parallel builds use batches of 64 leaves and up to 2,048 parent
nodes. The alternative levels are experimental and require this adapter.

The VRF fixture uses the validator VRF seed from
[ERC-8517 test case 0](https://ercs.ethereum.org/ERCS/erc-8517#test-case-0).
[The fixture generator](examples/vrf_fixture.rs) builds 524,288 level-13
nodes with the pinned upstream subtree code. The fixture SHA-256 is
`753280be82655a7a5bfc44e9bbd7ef94a3e69c787e1f658738d5360b3aedc88b`.
Every tested level must reproduce the full root from
[ERC-8519 PR #2446](https://github.com/ethereum/ERCs/pull/2446).

The upstream full-range VRF loader uses level 16. [The VRF adapter](vrf_bridge.rs)
exposes the same upper tree builder at other levels and adds a comparison
with public subtree retention. The prover and verifier used for the first
proof and sparse jump come directly from the pinned crate.

## Development

```sh
python3 bench.py --prepare
cargo test --release --locked
cargo clippy --release --locked --all-targets -- -D warnings
cargo fmt --check
rustfmt --edition 2024 --check bridge.rs vrf_bridge.rs
```

Once the inputs and Cargo dependencies are cached, you can run
`cargo run --release --locked --offline -- --levels 10,12,13,14,16` from the
repository root. To run the compiled binary on a compatible machine, copy
`target/release/xmss-cache-bench`, `.deps/erc8517-case2-l10.treecache` and
`.deps/erc8517-case0-l13.vrfcache`,
preserving the fixture's relative path from the working directory.

To build the Docker image for the local platform, run
`docker build -t xmss-cache-bench .`. The multi-platform build uses the
host Rust compiler and a cross-linker for the other architecture.

```sh
docker buildx build --platform linux/amd64,linux/arm64 \
  --build-arg VCS_REF="$(git rev-parse HEAD)" \
  --tag xmss-cache-bench:local --output type=oci,dest=target/xmss-cache-bench.tar .
```
