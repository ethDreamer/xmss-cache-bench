//! Build the full public ERC-8517 case 0 VRF fixture once, outside the benchmark.
use anyhow::{Context, Result};
use eth_xmss_vrf::vrf::bench::fixture_node;
use rayon::prelude::*;
use std::{
    fs::OpenOptions,
    io::Write,
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};

fn main() -> Result<()> {
    let mut seed = [0u8; 32];
    hex::decode_to_slice(
        "e5048c4e07939596458c5b78ce63143c8ba44d228254ab5d8e8325349d740b42",
        &mut seed,
    )?;
    let path = std::env::args_os()
        .nth(1)
        .context("provide a fixture output path")?;
    const NODES: usize = 1 << 19;
    let mut bytes = vec![0; 2 + 40 * NODES];
    bytes[..2].copy_from_slice(&[1, 13]);
    let start = Instant::now();
    let completed = AtomicUsize::new(0);
    eprintln!(
        "Generating ERC-8517 case 0 VRF fixture on {} workers",
        rayon::current_num_threads()
    );
    bytes[2..]
        .par_chunks_mut(40)
        .enumerate()
        .for_each(|(i, out)| {
            out.copy_from_slice(&fixture_node(&seed, i as u32));
            let done = 1 + completed.fetch_add(1, Ordering::Relaxed);
            if done.is_multiple_of(NODES / 32) {
                eprintln!(
                    "VRF nodes {done}/{NODES} ({:.1}s)",
                    start.elapsed().as_secs_f64()
                );
            }
        });
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)?
        .write_all(&bytes)?;
    Ok(())
}
