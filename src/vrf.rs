//! Full-range leanVRF measurements on the public ERC-8517 validator test case 0.
use crate::{leaf, median};
use anyhow::{Context, Result, ensure};
use eth_xmss_vrf::vrf::{PublicKey, SecretKey, TREE_DEPTH, VALUE_LEN, Value, bench};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{fs, time::Instant};

const FIXTURE: &str = ".deps/erc8517-case0-l13.vrfcache";
const HASH: &str = "753280be82655a7a5bfc44e9bbd7ef94a3e69c787e1f658738d5360b3aedc88b";
const SEED: &str = "e5048c4e07939596458c5b78ce63143c8ba44d228254ab5d8e8325349d740b42";
const ROOT: &str =
    "e22c4092384937850e5376b7976d1455e58a0cd8d7c11f6cdd175c6576fc4149cb2332a32d9582eb";
const BASE: usize = 13;

struct Fixture {
    seed: [u8; 32],
    root: PublicKey,
}

#[derive(Serialize)]
pub struct Trial {
    pub slot: u32,
    pub same_subtree_slot: u32,
    pub different_subtree_slot: u32,
    pub upper_ms: f64,
    pub generation_ms: f64,
    pub verification_ms: f64,
    pub total_ms: f64,
    pub boundary_checks_ms: f64,
    pub load_ms: f64,
    pub same_subtree_ms: f64,
    pub different_subtree_ms: f64,
}

#[derive(Serialize)]
pub struct Summary {
    pub level: usize,
    pub file_bytes: u64,
    pub upper_bytes: u64,
    pub upper_plus_active_bytes: u64,
    pub leaves_rebuilt: u64,
    pub median_upper_ms: f64,
    pub median_generation_ms: f64,
    pub median_verification_ms: f64,
    pub median_total_ms: f64,
    pub median_boundary_checks_ms: f64,
    pub median_load_ms: f64,
    pub median_same_subtree_ms: f64,
    pub median_different_subtree_ms: f64,
    pub trials: Vec<Trial>,
}

impl Summary {
    fn new(level: usize, trials: Vec<Trial>) -> Self {
        let nodes = 1u64 << (TREE_DEPTH - level);
        let leaves = 1u64 << level;
        let upper_bytes = VALUE_LEN as u64 * (2 * nodes - 1);
        Self {
            level,
            file_bytes: 2 + VALUE_LEN as u64 * nodes,
            upper_bytes,
            upper_plus_active_bytes: upper_bytes + VALUE_LEN as u64 * (2 * leaves - 2),
            leaves_rebuilt: leaves,
            median_upper_ms: median(trials.iter().map(|t| t.upper_ms)),
            median_generation_ms: median(trials.iter().map(|t| t.generation_ms)),
            median_verification_ms: median(trials.iter().map(|t| t.verification_ms)),
            median_total_ms: median(trials.iter().map(|t| t.total_ms)),
            median_boundary_checks_ms: median(trials.iter().map(|t| t.boundary_checks_ms)),
            median_load_ms: median(trials.iter().map(|t| t.load_ms)),
            median_same_subtree_ms: median(trials.iter().map(|t| t.same_subtree_ms)),
            median_different_subtree_ms: median(trials.iter().map(|t| t.different_subtree_ms)),
            trials,
        }
    }
}

impl Fixture {
    fn load() -> Result<(Self, Vec<Value>)> {
        let bytes = fs::read(FIXTURE).context("prepare the VRF fixture with bench.py first")?;
        ensure!(
            bytes.len() == 2 + (VALUE_LEN << (TREE_DEPTH - BASE)) && bytes[..2] == [1, BASE as u8],
            "expected a v1 level-13 VRF cache"
        );
        ensure!(
            hex::encode(Sha256::digest(&bytes)) == HASH,
            "unexpected VRF fixture SHA-256"
        );
        let mut seed = [0; 32];
        hex::decode_to_slice(SEED, &mut seed)?;
        let root = PublicKey::from_bytes(&hex::decode(ROOT)?)?;
        let nodes = bytes[2..].as_chunks::<VALUE_LEN>().0.to_vec();
        Ok((Self { seed, root }, nodes))
    }

    fn check_boundaries(&self, key: &SecretKey) -> Result<()> {
        // Same endpoint checks as eth-xmss-vrf 0.4.1's from_cache_bytes.
        for endpoint in [0, u32::MAX] {
            self.root.verify(endpoint.into(), &key.prove(endpoint)?)?;
        }
        Ok(())
    }

    fn trial(&self, nodes: &[Value], level: usize, slot: u32) -> Result<Trial> {
        // Deterministic distinct slots, common to all tested levels. The second
        // request stays inside the same subtree but uses a different secret batch.
        let same_subtree_slot = slot ^ (1 << (BASE - 1));
        let different_subtree_slot = slot.wrapping_add(0x9e37_79b9);

        let start = Instant::now();
        let key = bench::cached(&self.seed, level, nodes);
        ensure!(key.public_key() == self.root, "VRF cache root mismatch");
        let upper = Instant::now();
        let proof = key.prove(slot)?;
        let generated = Instant::now();
        self.root.verify(slot.into(), &proof)?;
        let verified = Instant::now();

        // Keep optional boundary validation out of the comparable first-proof total.
        self.check_boundaries(&key)?;
        let boundary_checks_ms = verified.elapsed().as_secs_f64() * 1000.;

        // Model a signer retaining only the active public nodes. Set up that
        // state separately so the first proof uses the upstream prove() verbatim.
        let active = bench::Active::new(&key, slot);
        let same = Instant::now();
        let warm = active.prove(same_subtree_slot);
        let same_subtree_ms = same.elapsed().as_secs_f64() * 1000.;
        self.root.verify(same_subtree_slot.into(), &warm)?;
        drop(active);

        let jump = Instant::now();
        let sparse = key.prove(different_subtree_slot)?;
        let different_subtree_ms = jump.elapsed().as_secs_f64() * 1000.;
        self.root.verify(different_subtree_slot.into(), &sparse)?;

        let upper_ms = (upper - start).as_secs_f64() * 1000.;
        Ok(Trial {
            slot,
            same_subtree_slot,
            different_subtree_slot,
            upper_ms,
            generation_ms: (generated - upper).as_secs_f64() * 1000.,
            verification_ms: (verified - generated).as_secs_f64() * 1000.,
            total_ms: (verified - start).as_secs_f64() * 1000.,
            boundary_checks_ms,
            load_ms: upper_ms + boundary_checks_ms,
            same_subtree_ms,
            different_subtree_ms,
        })
    }
}

pub fn run(levels: &[u8], trials: u32, progress: bool) -> Result<Vec<Summary>> {
    eprintln!("Validating ERC-8517 test case 0 and benchmarking leanVRF ...");
    let (fixture, mut nodes) = Fixture::load()?;
    let mut current = BASE;
    let mut results = vec![];
    for &level in levels {
        let level = usize::from(level);
        // Convert the fixture outside the timers.
        while current < level {
            nodes = bench::parents(&nodes);
            current += 1;
        }
        let mut measured = vec![];
        for i in 0..=trials {
            if progress || level >= 17 {
                eprintln!("VRF level {level}, trial {i}/{trials} (0 = warm-up)");
            }
            let trial = fixture
                .trial(&nodes, level, leaf(i))
                .with_context(|| format!("VRF level {level}, trial {i}"))?;
            if i > 0 {
                measured.push(trial);
            }
        }
        results.push(Summary::new(level, measured));
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_level_16_proof_parity_and_root_check() -> Result<()> {
        let (fixture, mut nodes) = Fixture::load()?;
        for _ in BASE..16 {
            nodes = bench::parents(&nodes);
        }
        let key = bench::cached(&fixture.seed, 16, &nodes);
        let mut native = Vec::from(0u32.to_le_bytes());
        native.extend_from_slice(&u32::MAX.to_le_bytes());
        native.extend_from_slice(nodes.as_flattened());
        let upstream = SecretKey::from_cache_bytes(&fixture.seed, &fixture.root, &native)?;
        assert_eq!(key.cache_to_bytes(), upstream.cache_to_bytes());
        for slot in [0, 0xa5f0_1234, u32::MAX] {
            let reference = upstream.prove(slot)?.to_bytes();
            assert_eq!(key.prove(slot)?.to_bytes(), reference);
            let active = bench::Active::new(&key, slot ^ 4096);
            assert_eq!(active.prove(slot).to_bytes(), reference);
        }
        nodes[7][1] ^= 1;
        assert!(fixture.trial(&nodes, 16, 0).is_err());
        Ok(())
    }
}
