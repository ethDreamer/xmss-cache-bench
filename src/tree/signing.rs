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

pub const SIGNER_REV: &str = "3019616e8632016698a33dfd8f62f0008fdd05b5";

#[derive(Serialize)]
pub struct SigningTrial {
    pub leaf: u32,
    pub read_ms: f64,
    pub load_ms: f64,
    pub first_sign_ms: f64,
    pub total_ms: f64,
    pub signature_sha256: String,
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
    fn measure<K>(
        &self,
        leaf: u32,
        load: impl FnOnce(&[u8; 32], &xmss::PublicKey, &[u8]) -> Result<K, Error>,
        sign: impl FnOnce(&K, &xmss::Message, u32) -> Result<xmss::Signature, Error>,
    ) -> Result<SigningTrial> {
        let message = [0; xmss::MESSAGE_LEN];
        let start = Instant::now();
        let bytes = read_cache(self.file, self.level)?;
        let read = Instant::now();
        let key = load(self.seed, &self.public_key, &bytes)?;
        let loaded = Instant::now();
        let signature = sign(&key, &message, leaf)?;
        let signed = Instant::now();
        ensure!(
            signature.leaf_index() == leaf,
            "signer returned the wrong leaf"
        );
        self.public_key.verify(&message, &signature)?;
        Ok(SigningTrial {
            leaf,
            read_ms: (read - start).as_secs_f64() * 1000.,
            load_ms: (loaded - read).as_secs_f64() * 1000.,
            first_sign_ms: (signed - loaded).as_secs_f64() * 1000.,
            total_ms: (signed - start).as_secs_f64() * 1000.,
            signature_sha256: hex::encode(Sha256::digest(signature.to_bytes())),
        })
    }

    fn trial(&self, leaf: u32) -> Result<SigningTrial> {
        macro_rules! measure {
            ($key:ty) => {
                self.measure(leaf, <$key>::from_cache_bytes, <$key>::sign)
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
    pub fn signing_trials(
        &self,
        level: u8,
        cache: &[Node],
        trials: u32,
    ) -> Result<Vec<SigningTrial>> {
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
        let mut measured = Vec::with_capacity(trials as usize);
        for i in 0..=trials {
            let trial = inputs
                .trial(crate::leaf(i))
                .with_context(|| format!("level {level}, signing trial {i}"))?;
            if i > 0 {
                measured.push(trial);
            }
        }
        Ok(measured)
    }
}
