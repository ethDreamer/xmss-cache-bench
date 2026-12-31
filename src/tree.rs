mod signing;
pub use signing::{
    BoundarySigningTrial, SIGNER_REV, SigningTrial, SigningTrials, SteadySigningTrial,
};
mod sequential;
pub use sequential::{Sequential, Traversal};

use anyhow::{Context, Result, ensure};
use eth_xmss_vrf::xmss::{LOG_LIFETIME as HEIGHT, PublicKey, SecretKey, bench};
use rayon::prelude::*;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{fs, time::Instant};

pub const FIXTURE: &str = ".deps/erc8517-case2-l10.treecache";
const HASH: &str = "ea7fa499a8e279276da148dd9486099ce2728c40b8755a2a686bfac88e0fbdea";
// ERC-8517 test case 2. This is a published test seed, never a validator key.
const TEST_SEED: &str = "00d635c0a0c0ff0790158dde24c629ccfdf0e91ee5d3d871fc902a470b68c203";
const PUBLIC_KEY: &str =
    "c926d2c206749afa76419c5a9a52358d1aba17822543a38bf1ecc73c0422a3042f0e4cf087c1f198";
const N: usize = 20;
pub type Node = [u8; N];
type Path = [Node; HEIGHT];
const LEAF_BATCH: usize = 64;
const PARENT_BATCH: usize = 2048;

pub struct Fixture {
    seed: [u8; 32],
    pp: Node,
    root: Node,
}

#[derive(Debug, Serialize)]
pub struct Trial {
    pub leaf: u32,
    pub upper_ms: f64,
    pub lower_ms: f64,
    pub total_ms: f64,
}

impl Fixture {
    pub fn load() -> Result<(Self, Vec<Node>)> {
        let data = fs::read(FIXTURE).context("run python3 bench.py --prepare first")?;
        ensure!(
            data.len() == 2 + (N << (HEIGHT - 10)) && data[..2] == [1, 10],
            "expected an ERC-8519 v1 level-10 cache"
        );
        ensure!(
            hex::encode(Sha256::digest(&data)) == HASH,
            "unexpected public fixture SHA-256"
        );
        let mut seed = [0; 32];
        hex::decode_to_slice(TEST_SEED, &mut seed)?;
        let pk = PublicKey::from_bytes(&hex::decode(PUBLIC_KEY)?)?;
        let pp = bench::parameter(&seed);
        ensure!(pp == pk.to_bytes()[..N], "public parameter mismatch");
        let root = pk.to_bytes()[N..].try_into()?;

        // Validate the exact same nodes with the unmodified public loader. Its
        // native encoding uses LE32(first) || LE32(last) instead of version/level.
        let mut native = Vec::with_capacity(data.len() + 6);
        native.extend_from_slice(&0u32.to_le_bytes());
        native.extend_from_slice(&u32::MAX.to_le_bytes());
        native.extend_from_slice(&data[2..]);
        drop(data);
        let key = SecretKey::from_cache_bytes(&seed, &pk, &native)?;
        ensure!(key.public_key() == pk, "upstream public key mismatch");
        drop(key);
        let nodes = native[8..].as_chunks::<N>().0.to_vec();
        Ok((Self { seed, pp, root }, nodes))
    }

    // 'first' is the global index of the first *parent* at this height.
    pub fn parents(&self, height: usize, first: u32, children: &[Node]) -> Vec<Node> {
        let (pairs, rem) = children.as_chunks::<2>();
        assert!(rem.is_empty());
        let mut parents = vec![[0; N]; pairs.len()];
        parents
            .par_chunks_mut(PARENT_BATCH)
            .enumerate()
            .for_each(|(i, out)| {
                let start = i * PARENT_BATCH;
                let batch = &pairs[start..start + out.len()];
                out.copy_from_slice(&bench::parents(
                    &self.pp,
                    height,
                    first + start as u32,
                    batch,
                ));
            });
        parents
    }

    fn leaves(&self, first: u32, level: usize) -> Vec<Node> {
        let mut nodes = vec![[0; N]; 1 << level];
        nodes
            .par_chunks_mut(LEAF_BATCH)
            .enumerate()
            .for_each(|(i, out)| {
                let start = first + (i * LEAF_BATCH) as u32;
                out.copy_from_slice(&bench::leaves(&self.pp, &self.seed, start, out.len()));
            });
        nodes
    }

    fn check_path(&self, mut leaf: u32, mut node: Node, path: &Path) -> Result<()> {
        for (h, &sibling) in path.iter().enumerate() {
            let pair = if leaf & 1 == 0 {
                [node, sibling]
            } else {
                [sibling, node]
            };
            leaf >>= 1;
            node = bench::parent(&self.pp, h + 1, leaf, &pair);
        }
        ensure!(node == self.root, "authentication path mismatch");
        Ok(())
    }

    pub fn trial(&self, cache: &[Node], level: usize, leaf: u32) -> Result<Trial> {
        let mut path = [[0; N]; HEIGHT];
        let expected = cache[(leaf >> level) as usize];
        let start = Instant::now();
        let mut layer = cache;
        let mut next;
        for (h, sibling) in path.iter_mut().enumerate().skip(level) {
            *sibling = layer[((leaf >> h) ^ 1) as usize];
            next = self.parents(h + 1, 0, layer);
            layer = &next;
        }
        ensure!(layer == [self.root], "upper tree root mismatch");
        let mid = Instant::now();

        let first = (leaf >> level) << level;
        let offset = (leaf - first) as usize;
        let mut lower = self.leaves(first, level);
        let target = lower[offset];
        for (h, sibling) in path.iter_mut().enumerate().take(level) {
            *sibling = lower[(offset >> h) ^ 1];
            lower = self.parents(h + 1, first >> (h + 1), &lower);
        }
        ensure!(lower == [expected], "rebuilt subtree differs from cache");
        self.check_path(leaf, target, &path)?;
        let end = Instant::now();
        Ok(Trial {
            leaf,
            upper_ms: (mid - start).as_secs_f64() * 1000.,
            lower_ms: (end - mid).as_secs_f64() * 1000.,
            total_ms: (end - start).as_secs_f64() * 1000.,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_paths_and_corrupted_cache() -> Result<()> {
        let (tree, mut cache) = Fixture::load()?;
        tree.trial(&cache, 10, 0)?;
        let mut upper = tree.parents(11, 0, &cache);
        upper = tree.parents(12, 0, &upper);
        tree.trial(&upper, 12, u32::MAX)?;
        let traversal = Traversal::new(&tree, 12, &upper)?;
        let last = traversal.trial(u32::MAX)?;
        assert_eq!(last.first_leaf, u32::MAX - 8191);
        // Cross the midpoint, where all the upper siblings change.
        let middle = traversal.trial((1 << 31) - 1)?;
        assert_eq!(middle.first_leaf, (1 << 31) - 4096);
        cache[42][0] ^= 1;
        assert!(Traversal::new(&tree, 10, &cache).is_err());
        assert!(
            tree.trial(&cache, 10, 0)
                .unwrap_err()
                .to_string()
                .contains("upper tree")
        );
        Ok(())
    }
}
