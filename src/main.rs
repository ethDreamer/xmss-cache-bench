mod report;
mod tree;

use report::Ram;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Parser;
use serde::Serialize;
use std::{env::consts, num::NonZeroUsize, thread};
use tree::{Fixture, Sequential, Traversal, Trial};

#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// Comma-separated tree cache levels, 10 through 20
    #[arg(long, value_delimiter = ',', default_value = "10,12,13,14,16",
          value_parser = clap::value_parser!(u8).range(10..=20))]
    levels: Vec<u8>,
    /// Measured trials per level, after one discarded warm-up
    #[arg(long, default_value = "7", value_parser = clap::value_parser!(u32).range(1..=1000))]
    trials: u32,
    /// CPU workers (default: available parallelism)
    #[arg(long)]
    threads: Option<NonZeroUsize>,
    /// Optional machine label to include in the report
    #[arg(long, default_value = "")]
    label: String,
    /// Key count for fleet estimates
    #[arg(long, default_value = "100", value_parser = clap::value_parser!(u32).range(1..=1_000_000))]
    keys: u32,
    /// Nodes retained in RAM for each key
    #[arg(long, value_enum, default_value = "upper")]
    ram: Ram,
    /// Interactive report path, or - for stdout (default: target/xmss-cache.html unless --json)
    #[arg(long)]
    html: Option<PathBuf>,
    /// Print machine-readable results including every trial to stdout
    #[arg(long)]
    json: bool,
}

#[derive(Serialize)]
struct Report {
    version: &'static str,
    eth_xmss_vrf: &'static str,
    os: &'static str,
    arch: &'static str,
    label: String,
    threads: usize,
    trials_per_level: u32,
    results: Vec<Summary>,
}

#[derive(Debug, Serialize)]
struct Layout {
    leaves_rebuilt: u64,
    file_bytes: u64,
    upper_bytes: u64,
    upper_plus_staged_bytes: u64,
    upper_plus_active_bytes: u64,
    upper_plus_two_subtrees_bytes: u64,
}

impl Layout {
    fn new(level: usize) -> Self {
        let count = 1u64 << (32 - level);
        let leaves = 1u64 << level;
        let upper_bytes = 20 * (2 * count - 1);
        // Counts omit the root of each subtree, already present one tier up.
        let staged = (2 * (leaves >> 10) - 2) + (2 * 1024 - 2);
        Self {
            leaves_rebuilt: leaves,
            file_bytes: 2 + 20 * count,
            upper_bytes,
            upper_plus_staged_bytes: upper_bytes + 20 * staged,
            upper_plus_active_bytes: upper_bytes + 20 * (2 * leaves - 2),
            upper_plus_two_subtrees_bytes: upper_bytes + 40 * (2 * leaves - 2),
        }
    }
}

#[derive(Serialize)]
struct Summary {
    level: usize,
    layout: Layout,
    median_upper_ms: f64,
    median_lower_ms: f64,
    median_total_ms: f64,
    min_total_ms: f64,
    max_total_ms: f64,
    trials: Vec<Trial>,
    amortized_lower_ns_per_path: f64,
    median_lookup_ns_per_path: f64,
    median_prepare_ns_per_path: f64,
    median_unprepared_rollover_ns: f64,
    median_prepared_rollover_ns: f64,
    sequential_trials: Vec<Sequential>,
}

fn median(values: impl Iterator<Item = f64>) -> f64 {
    let mut v: Vec<_> = values.collect();
    v.sort_unstable_by(f64::total_cmp);
    (v[(v.len() - 1) / 2] + v[v.len() / 2]) / 2.
}

impl Summary {
    fn new(level: usize, trials: Vec<Trial>, sequential_trials: Vec<Sequential>) -> Self {
        let median_lower_ms = median(trials.iter().map(|t| t.lower_ms));
        let layout = Layout::new(level);
        Self {
            level,
            amortized_lower_ns_per_path: median_lower_ms * 1e6 / layout.leaves_rebuilt as f64,
            layout,
            median_upper_ms: median(trials.iter().map(|t| t.upper_ms)),
            median_lower_ms,
            median_total_ms: median(trials.iter().map(|t| t.total_ms)),
            min_total_ms: trials.iter().map(|t| t.total_ms).reduce(f64::min).unwrap(),
            max_total_ms: trials.iter().map(|t| t.total_ms).reduce(f64::max).unwrap(),
            trials,
            median_lookup_ns_per_path: median(
                sequential_trials.iter().map(|t| t.lookup_ns_per_path),
            ),
            median_prepare_ns_per_path: median(
                sequential_trials.iter().map(|t| t.prepare_ns_per_path),
            ),
            median_unprepared_rollover_ns: median(
                sequential_trials.iter().map(|t| t.unprepared_rollover_ns),
            ),
            median_prepared_rollover_ns: median(
                sequential_trials.iter().map(|t| t.prepared_rollover_ns),
            ),
            sequential_trials,
        }
    }
}

// Identical across all cache levels and machines, including the warm-up at i=0.
fn leaf(i: u32) -> u32 {
    0x1243a5u32.wrapping_add(0x118b213u32.wrapping_mul(i))
}

fn main() -> Result<()> {
    let mut args = Args::parse();
    let stream_html = args.html.as_deref() == Some(Path::new("-"));
    ensure!(
        !(stream_html && args.json),
        "--html - and --json both require stdout. Specify an HTML filename or choose one output."
    );
    args.levels.sort_unstable();
    args.levels.dedup();
    let workers = args
        .threads
        .unwrap_or_else(|| thread::available_parallelism().unwrap_or(NonZeroUsize::MIN));
    rayon::ThreadPoolBuilder::new()
        .num_threads(workers.get())
        .build_global()?;
    let threads = rayon::current_num_threads();
    ensure!(
        threads == workers.get(),
        "could only start {threads} workers"
    );
    let mut report = Report {
        version: env!("CARGO_PKG_VERSION"),
        eth_xmss_vrf: "0.4.1",
        os: consts::OS,
        arch: consts::ARCH,
        label: args.label,
        threads,
        trials_per_level: args.trials,
        results: vec![],
    };
    eprintln!(
        "Validating ERC-8517 test case 2 with eth-xmss-vrf {} ...",
        report.eth_xmss_vrf
    );
    let (tree, mut cache) = Fixture::load()?;
    let mut current = 10;
    for level in args.levels.into_iter().map(usize::from) {
        // Convert once before timing. Discard earlier levels as we go.
        while current < level {
            current += 1;
            cache = tree.parents(current, 0, &cache);
        }
        let mut trials = vec![];
        for i in 0..=args.trials {
            if level >= 17 || args.json {
                eprintln!("Level {level}, trial {i}/{} (0 = warm-up)", args.trials);
            }
            let trial = tree
                .trial(&cache, level, leaf(i))
                .with_context(|| format!("level {level}, trial {i}"))?;
            if i > 0 {
                trials.push(trial);
            }
        }
        let traversal = Traversal::new(&tree, level, &cache)?;
        let mut sequential = vec![];
        for i in 0..=args.trials {
            if level >= 16 || args.json {
                eprintln!(
                    "Level {level}, sequential trial {i}/{} (0 = warm-up)",
                    args.trials
                );
            }
            let trial = traversal
                .trial(leaf(i))
                .with_context(|| format!("level {level}, sequential trial {i}"))?;
            if i > 0 {
                sequential.push(trial);
            }
        }
        report.results.push(Summary::new(level, trials, sequential));
    }
    if stream_html || args.json {
        report.print(std::io::stderr().lock(), args.keys, args.ram)?;
    }
    if stream_html {
        println!("{}", report.html(args.keys, args.ram));
        return Ok(());
    }
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        report.print(std::io::stdout().lock(), args.keys, args.ram)?;
    }
    if let Some(path) = args
        .html
        .or_else(|| (!args.json).then(|| PathBuf::from("target/xmss-cache.html")))
    {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, report.html(args.keys, args.ram))
            .with_context(|| format!("writing {}", path.display()))?;
        eprintln!("Interactive report: {}", path.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_and_medians() {
        let ten = Layout::new(10);
        assert_eq!(ten.file_bytes, 83_886_082);
        assert_eq!(ten.upper_plus_staged_bytes, ten.upper_plus_active_bytes);
        assert_eq!(ten.upper_plus_two_subtrees_bytes, ten.upper_bytes + 81_840);
        let thirteen = Layout::new(13);
        assert_eq!(thirteen.upper_plus_two_subtrees_bytes, 21_626_780);
        let twenty = Layout::new(20);
        assert_eq!(twenty.file_bytes, 81_922);
        assert_eq!(twenty.upper_plus_staged_bytes, 245_660);
        assert_eq!(twenty.upper_plus_active_bytes, 42_106_820);
        assert_eq!(median([3., 2., 9., 1.].into_iter()), 2.5);
        assert_eq!(median([3., 2., 9.].into_iter()), 3.);
        assert_eq!(leaf(7), 129966634);
    }

    #[test]
    fn rejects_bad_parameters() {
        for (flag, value) in [
            ("--trials", "0"),
            ("--levels", "9"),
            ("--levels", "21"),
            ("--threads", "0"),
            ("--keys", "0"),
            ("--keys", "1000001"),
            ("--ram", "unknown"),
        ] {
            assert!(Args::try_parse_from(["bench", flag, value]).is_err());
        }
    }
}
