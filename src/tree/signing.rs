use super::{Fixture, HEIGHT, N, Node, PUBLIC_KEY};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
    time::Instant,
};
use tempfile::NamedTempFile;
use upstream_signer::{Error, xmss};

pub const SIGNER_REV: &str = "3c8f5d4070933b8ed6027b715d50b6ce11b03e44";

#[derive(Serialize)]
pub struct SigningTrial {
    pub leaf: u32,
    pub read_ms: f64,
    pub load_ms: f64,
    pub first_sign_ms: f64,
    pub total_ms: f64,
    pub signature_sha256: String,
}

#[derive(Serialize)]
pub struct SteadySigningTrial {
    pub previous_leaf: u32,
    pub leaf: u32,
    pub sign_ms: f64,
    pub signature_sha256: String,
}

#[derive(Serialize)]
pub struct BoundarySigningTrial {
    pub previous_leaf: u32,
    pub leaf: u32,
    pub sign_ms: f64,
    pub fresh_sign_ms: f64,
    pub signature_sha256: String,
}

pub struct SigningTrials {
    pub fresh: Vec<SigningTrial>,
    pub steady: Vec<SteadySigningTrial>,
    pub boundary: Vec<BoundarySigningTrial>,
}

const MESSAGE: xmss::Message = [0; xmss::MESSAGE_LEN];

// Keep the same fresh and cache-hit targets across levels. Even the smallest
// supported subtree (L10) must contain both the target and its predecessor.
fn same_subtree_leaf(i: u32) -> u32 {
    let leaf = crate::leaf(i);
    leaf + u32::from(leaf.is_multiple_of(1 << 10))
}

// A nonzero L20 boundary is a boundary at every supported level (L10–L20).
// Thus every level signs the identical message and leaf in the rollover test.
fn boundary_leaf(i: u32) -> u32 {
    const STRIDE: u32 = 1 << 20;
    (crate::leaf(i) & !(STRIDE - 1)).max(STRIDE)
}

struct Inputs<'a> {
    seed: &'a [u8; 32],
    public_key: xmss::PublicKey,
    file: &'a Path,
    level: u8,
}

// Read the ERC header into offsets 6..8, then replace the first eight bytes
// with the native full-range header. The nodes stay in place.
fn read_cache(path: &Path, level: u8) -> Result<Vec<u8>> {
    let node_bytes = N << (HEIGHT - usize::from(level));
    let mut bytes = Vec::with_capacity(8 + node_bytes);
    bytes.extend_from_slice(&[0; 6]);
    File::open(path)?.read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() == 8 + node_bytes && bytes[6..8] == [1, level],
        "expected a full-range ERC cache at level {level}"
    );
    bytes[..4].copy_from_slice(&0u32.to_le_bytes());
    bytes[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    Ok(bytes)
}

impl Inputs<'_> {
    fn verify(&self, leaf: u32, signature: &xmss::Signature) -> Result<()> {
        ensure!(
            signature.leaf_index() == leaf,
            "signer returned the wrong leaf"
        );
        self.public_key.verify(&MESSAGE, signature)?;
        Ok(())
    }

    fn measure<K>(
        &self,
        leaf: u32,
        load: impl FnOnce(&[u8; 32], &xmss::PublicKey, &[u8]) -> Result<K, Error>,
        sign: impl FnOnce(&K, &xmss::Message, u32) -> Result<xmss::Signature, Error>,
    ) -> Result<SigningTrial> {
        let start = Instant::now();
        let bytes = read_cache(self.file, self.level)?;
        let read = Instant::now();
        let key = load(self.seed, &self.public_key, &bytes)?;
        let loaded = Instant::now();
        let signature = sign(&key, &MESSAGE, leaf)?;
        let signed = Instant::now();
        self.verify(leaf, &signature)?;
        Ok(SigningTrial {
            leaf,
            read_ms: (read - start).as_secs_f64() * 1000.,
            load_ms: (loaded - read).as_secs_f64() * 1000.,
            first_sign_ms: (signed - loaded).as_secs_f64() * 1000.,
            total_ms: (signed - start).as_secs_f64() * 1000.,
            signature_sha256: hex::encode(Sha256::digest(signature.to_bytes())),
        })
    }

    fn sign_after<K>(
        &self,
        key: &K,
        leaf: u32,
        sign: &impl Fn(&K, &xmss::Message, u32) -> Result<xmss::Signature, Error>,
    ) -> Result<SteadySigningTrial> {
        let previous_leaf = leaf - 1;
        let previous = sign(key, &MESSAGE, previous_leaf)?;
        self.verify(previous_leaf, &previous)?;
        let start = Instant::now();
        let signature = sign(key, &MESSAGE, leaf)?;
        let sign_ms = start.elapsed().as_secs_f64() * 1000.;
        self.verify(leaf, &signature)?;
        Ok(SteadySigningTrial {
            previous_leaf,
            leaf,
            sign_ms,
            signature_sha256: hex::encode(Sha256::digest(signature.to_bytes())),
        })
    }

    fn measure_level<K>(
        &self,
        trials: u32,
        load: impl Fn(&[u8; 32], &xmss::PublicKey, &[u8]) -> Result<K, Error>,
        sign: impl Fn(&K, &xmss::Message, u32) -> Result<xmss::Signature, Error>,
    ) -> Result<SigningTrials> {
        let mut fresh = Vec::with_capacity(trials as usize);
        for i in 0..=trials {
            let trial = self
                .measure(same_subtree_leaf(i), &load, &sign)
                .with_context(|| format!("first signature, trial {i}"))?;
            if i > 0 {
                fresh.push(trial);
            }
        }

        // Keep one key loaded for all pairs. Signing the predecessor makes
        // the timed call consecutive while matching the fresh trial's leaf.
        let bytes = read_cache(self.file, self.level)?;
        let key = load(self.seed, &self.public_key, &bytes)?;
        drop(bytes);
        let mut steady = Vec::with_capacity(trials as usize);
        let mut boundary = Vec::with_capacity(trials as usize);
        for i in 0..=trials {
            let hit = self.sign_after(&key, same_subtree_leaf(i), &sign)?;

            let leaf = boundary_leaf(i);
            let crossing = self.sign_after(&key, leaf, &sign)?;
            // Control for message/leaf-dependent signing work on the exact
            // rollover input, using a fresh key outside the crossing timer.
            let control = self.measure(leaf, &load, &sign)?;
            ensure!(
                crossing.signature_sha256 == control.signature_sha256,
                "fresh and boundary signatures differ at leaf {leaf}"
            );
            if i > 0 {
                ensure!(
                    hit.signature_sha256 == fresh[i as usize - 1].signature_sha256,
                    "fresh and same-subtree signatures differ at leaf {}",
                    hit.leaf
                );
                steady.push(hit);
                boundary.push(BoundarySigningTrial {
                    previous_leaf: crossing.previous_leaf,
                    leaf,
                    sign_ms: crossing.sign_ms,
                    fresh_sign_ms: control.first_sign_ms,
                    signature_sha256: crossing.signature_sha256,
                });
            }
        }
        Ok(SigningTrials {
            fresh,
            steady,
            boundary,
        })
    }

    fn trials(&self, count: u32) -> Result<SigningTrials> {
        macro_rules! measure {
            ($key:ty) => {
                self.measure_level(count, <$key>::from_cache_bytes, <$key>::sign)
            };
        }
        match self.level {
            10 => measure!(xmss::level10::SecretKey),
            11 => measure!(xmss::level11::SecretKey),
            12 => measure!(xmss::level12::SecretKey),
            13 => measure!(xmss::SecretKey),
            14 => measure!(xmss::level14::SecretKey),
            15 => measure!(xmss::level15::SecretKey),
            16 => measure!(xmss::level16::SecretKey),
            17 => measure!(xmss::level17::SecretKey),
            18 => measure!(xmss::level18::SecretKey),
            19 => measure!(xmss::level19::SecretKey),
            20 => measure!(xmss::level20::SecretKey),
            level => bail!("unsupported XMSS signing level {level}"),
        }
    }
}

impl Fixture {
    pub fn signing_trials(&self, level: u8, cache: &[Node], trials: u32) -> Result<SigningTrials> {
        let mut file = NamedTempFile::new()?;
        file.write_all(&[1, level])?;
        file.write_all(cache.as_flattened())?;
        file.flush()?;
        let inputs = Inputs {
            seed: &self.seed,
            public_key: xmss::PublicKey::from_bytes(&hex::decode(PUBLIC_KEY)?)?,
            file: file.path(),
            level,
        };
        inputs
            .trials(trials)
            .with_context(|| format!("level {level} signing"))
    }
}
