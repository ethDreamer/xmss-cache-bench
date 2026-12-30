//! Traverse one full subtree, preparing its successor one leaf at a time.
//! Time path assembly separately from the checks against the public root.
use super::{Fixture, HEIGHT, N, Node, Path, bench};
use anyhow::{Result, ensure};
use serde::Serialize;
use std::{hint::black_box, time::Instant};

#[derive(Debug, Serialize)]
pub struct Sequential {
    pub first_leaf: u32,
    pub lookup_ns_per_path: f64,
    pub prepare_ns_per_path: f64,
    pub unprepared_rollover_ns: f64,
    pub prepared_rollover_ns: f64,
}

// Layer zero holds leaves. The root lives in the imported cache.
type Subtree = Vec<Vec<Node>>;

pub struct Traversal<'a> {
    tree: &'a Fixture,
    level: usize,
    cache: &'a [Node],
    upper: Vec<Vec<Node>>,
}

impl<'a> Traversal<'a> {
    pub fn new(tree: &'a Fixture, level: usize, cache: &'a [Node]) -> Result<Self> {
        let mut upper = Vec::new();
        let mut layer = cache;
        for h in level + 1..=HEIGHT {
            upper.push(tree.parents(h, 0, layer));
            layer = upper.last().unwrap();
        }
        ensure!(layer == [tree.root], "upper tree root mismatch");
        Ok(Self {
            tree,
            level,
            cache,
            upper,
        })
    }

    fn build(&self, first: u32) -> Result<Subtree> {
        let mut layers = vec![self.tree.leaves(first, self.level)];
        for h in 1..self.level {
            layers.push(self.tree.parents(h, first >> h, &layers[h - 1]));
        }
        self.check_subtree(first, &layers)?;
        Ok(layers)
    }

    fn check_subtree(&self, leaf: u32, layers: &Subtree) -> Result<()> {
        let index = leaf >> self.level;
        let pair = layers[self.level - 1].as_slice().try_into()?;
        let root = bench::parent(&self.tree.pp, self.level, index, pair);
        ensure!(root == self.cache[index as usize], "subtree root mismatch");
        Ok(())
    }

    // Add exactly one leaf and every parent whose right child just arrived.
    fn prepare(&self, layers: &mut Subtree, leaf: u32) -> Result<()> {
        let tree = self.tree;
        layers[0].push(bench::leaves(&tree.pp, &tree.seed, leaf, 1)[0]);
        for h in 1..self.level {
            let children = &layers[h - 1];
            let n = children.len();
            if !n.is_multiple_of(2) {
                return Ok(());
            }
            let pair = [children[n - 2], children[n - 1]];
            let parent = bench::parent(&tree.pp, h, leaf >> h, &pair);
            layers[h].push(parent);
        }
        if layers[self.level - 1].len() == 2 {
            self.check_subtree(leaf, layers)?;
        }
        Ok(())
    }

    fn lookup(&self, lower: &Subtree, leaf: u32) -> Path {
        let mut path = [[0; N]; HEIGHT];
        let offset = (leaf as usize) & ((1 << self.level) - 1);
        for (h, layer) in lower.iter().enumerate() {
            path[h] = layer[(offset >> h) ^ 1];
        }
        let mut index = (leaf >> self.level) as usize;
        let layers = std::iter::once(self.cache).chain(self.upper.iter().map(Vec::as_slice));
        for (sibling, layer) in path[self.level..].iter_mut().zip(layers) {
            *sibling = layer[index ^ 1];
            index >>= 1;
        }
        path
    }

    pub fn trial(&self, leaf: u32) -> Result<Sequential> {
        let count = 1u32 << self.level;
        // The final subtree has no successor. In that case cross into it.
        let first = ((leaf >> self.level).min(self.cache.len() as u32 - 2)) << self.level;
        let boundary = first + count;
        let mut active = self.build(first)?;
        let mut next: Subtree = (1..=self.level)
            .rev()
            .map(|h| Vec::with_capacity(1 << h))
            .collect();

        // Batch the timer reads for sub-microsecond lookups. Keep every path
        // for verification outside the timed region.
        const BATCH: usize = 64;
        let mut paths = [[[0; N]; HEIGHT]; BATCH];
        let mut lookup_ns = 0;
        let mut prepare_ns = 0;
        for base in (0..count).step_by(BATCH) {
            let start = Instant::now();
            for (i, path) in paths.iter_mut().enumerate() {
                *path = self.lookup(&active, first + base + i as u32);
            }
            black_box(&paths);
            lookup_ns += start.elapsed().as_nanos();

            for (i, path) in paths.iter().enumerate() {
                let offset = base + i as u32;
                self.tree
                    .check_path(first + offset, active[0][offset as usize], path)?;
                let start = Instant::now();
                self.prepare(&mut next, boundary + offset)?;
                prepare_ns += start.elapsed().as_nanos();
            }
        }

        let start = Instant::now();
        std::mem::swap(&mut active, &mut next);
        let prepared = black_box(self.lookup(&active, boundary));
        let prepared_rollover_ns = start.elapsed().as_nanos() as f64;
        self.tree.check_path(boundary, active[0][0], &prepared)?;
        drop(active);
        drop(next);

        // Replay the same boundary with only the upper tree available.
        let start = Instant::now();
        let rebuilt = self.build(boundary)?;
        let unprepared = black_box(self.lookup(&rebuilt, boundary));
        let unprepared_rollover_ns = start.elapsed().as_nanos() as f64;
        self.tree.check_path(boundary, rebuilt[0][0], &unprepared)?;
        ensure!(unprepared == prepared, "rollover paths differ");

        Ok(Sequential {
            first_leaf: first,
            lookup_ns_per_path: lookup_ns as f64 / f64::from(count),
            prepare_ns_per_path: prepare_ns as f64 / f64::from(count),
            unprepared_rollover_ns,
            prepared_rollover_ns,
        })
    }
}
