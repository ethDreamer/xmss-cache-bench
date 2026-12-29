// Included inside eth_xmss_vrf::xmss::keygen. Upstream exposes only level 10
// through SecretKey. Keep all cryptographic operations in the upstream crate.
pub mod bench {
    use super::*;
    use crate::xmss::primitives::node;

    pub fn parameter(seed: &Seed) -> PublicParam {
        key_values(seed, &(0..=u32::MAX)).0
    }

    pub fn leaves(pp: &PublicParam, seed: &Seed, first: u32, count: usize) -> Vec<Digest> {
        wots_public_leaves(pp, seed, first, count)
    }

    pub fn parents(
        pp: &PublicParam,
        height: usize,
        first: u32,
        pairs: &[[Digest; 2]],
    ) -> Vec<Digest> {
        let inputs = pairs
            .iter()
            .enumerate()
            .map(|(i, &pair)| (node_adrs(height, first + i as u32), pair));
        th_many(pp, inputs)
    }

    pub fn parent(pp: &PublicParam, height: usize, index: u32, pair: &[Digest; 2]) -> Digest {
        node(pp, height, index, pair)
    }
}
