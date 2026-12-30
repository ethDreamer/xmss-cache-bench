// Included in eth_xmss_vrf::vrf::proving. All hashes and secret derivations
// stay in the pinned library. This adapter only handles full-range test keys.
pub mod bench {
    use super::*;

    const SLOTS: Range<u64> = 0..1u64 << TREE_DEPTH;

    pub fn fixture_node(seed: &[u8; 32], index: u32) -> [u8; 40] {
        let start = u64::from(index) << 13;
        let (_, levels) = subtrees(seed, &SLOTS, start..start + (1 << 13), 13);
        levels[13][0]
    }

    pub fn parents(nodes: &[Value]) -> Vec<Value> {
        let (pairs, remaining) = nodes.as_flattened().as_chunks::<NODE_INPUT_LEN>();
        assert!(remaining.is_empty());
        shake40_each(pairs)
    }

    // Upstream's public loader always selects level 16 for a full key.
    pub fn cached(seed: &Seed, level: usize, nodes: &[Value]) -> SecretKey {
        assert_eq!(nodes.len(), 1 << (TREE_DEPTH - level));
        SecretKey::cached(*seed, SLOTS, level, nodes.to_vec())
    }

    pub struct Active<'a> {
        key: &'a SecretKey,
        first: u64,
        lower: Vec<Vec<Value>>,
    }

    impl<'a> Active<'a> {
        pub fn new(key: &'a SecretKey, slot: Slot) -> Self {
            let index = u64::from(slot) >> key.level;
            let first = index << key.level;
            let below = first..first + (1 << key.level);
            let (_, mut lower) = subtrees(&key.seed, &key.slots, below, key.level);
            // Discard all secrets and the duplicate root.
            assert_eq!(lower.pop().unwrap(), [key.node(key.level, index)]);
            Self { key, first, lower }
        }

        pub fn prove(&self, slot: Slot) -> Proof {
            let slot = u64::from(slot);
            assert_eq!(slot >> self.key.level, self.first >> self.key.level);
            let secret = secrets(&self.key.seed, slot..slot + 1)[0];
            let path = core::array::from_fn(|z| {
                let sibling = (slot >> z) ^ 1;
                if z < self.key.level {
                    self.lower[z][(sibling - (self.first >> z)) as usize]
                } else {
                    self.key.node(z, sibling)
                }
            });
            Proof { secret, path }
        }
    }
}
