use super::{Layout, Report, Summary, Tree, vrf};
use clap::ValueEnum;
use serde::Serialize;
use std::io::{self, Write};

#[derive(Clone, Copy, ValueEnum, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Ram {
    Upper,
    Staged,
    Active,
    Prefetch,
}

impl Ram {
    fn bytes(self, layout: &Layout) -> u64 {
        match self {
            Self::Upper => layout.upper_bytes,
            Self::Staged => layout.upper_plus_staged_bytes,
            Self::Active => layout.upper_plus_active_bytes,
            Self::Prefetch => layout.upper_plus_two_subtrees_bytes,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Upper => "Upper tree only",
            Self::Staged => "Upper tree + level-10 staging",
            Self::Active => "Upper tree + full active subtree",
            Self::Prefetch => "Upper tree + active and next subtrees",
        }
    }
}

fn grouped(n: u64) -> String {
    if n < 1000 {
        return n.to_string();
    }
    format!("{},{:03}", grouped(n / 1000), n % 1000)
}

fn quantity(value: f64, unit: &str) -> String {
    let digits = if value < 10. { 2 } else { 1 };
    let number = if value >= 100. {
        grouped(value.round() as u64)
    } else {
        format!("{value:.digits$}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    };
    format!("{number} {unit}")
}

fn bytes(n: u64) -> String {
    let mut value = n as f64;
    for unit in ["B", "KiB", "MiB", "GiB"] {
        if value < 1024. {
            return quantity(value, unit);
        }
        value /= 1024.;
    }
    quantity(value, "TiB")
}

fn duration(ms: f64) -> String {
    let mut value = ms;
    for (unit, radix) in [("ms", 1000.), ("s", 60.), ("min", 60.), ("h", 24.)] {
        if value < radix {
            return quantity(value, unit);
        }
        value /= radix;
    }
    quantity(value, "days")
}

fn nanos(ns: f64) -> String {
    if ns < 1_000. {
        quantity(ns, "ns")
    } else if ns < 1_000_000. {
        quantity(ns / 1_000., "µs")
    } else {
        duration(ns / 1_000_000.)
    }
}

fn range(s: &Summary) -> String {
    let (lo, hi) = (s.min_total_ms, s.max_total_ms);
    if lo == hi {
        duration(lo)
    } else if hi >= 1000. {
        format!("{:.1}–{:.1} s", lo / 1000., hi / 1000.)
    } else if hi < 10. {
        format!("{lo:.2}–{hi:.2} ms")
    } else {
        format!("{lo:.0}–{hi:.0} ms")
    }
}

type Table = Vec<Vec<String>>;

fn print_table(out: &mut impl Write, table: Table) -> io::Result<()> {
    let widths: Vec<_> = (0..table[0].len())
        .map(|i| {
            table
                .iter()
                .map(|row| row[i].chars().count())
                .max()
                .unwrap()
        })
        .collect();
    for (i, row) in table.iter().enumerate() {
        if i == 1 {
            writeln!(
                out,
                "{}",
                "─".repeat(widths.iter().sum::<usize>() + 2 * (widths.len() - 1))
            )?;
        }
        write!(out, "{:<width$}", row[0], width = widths[0])?;
        for (cell, width) in row.iter().zip(&widths).skip(1) {
            write!(out, "  {cell:>width$}")?;
        }
        writeln!(out)?;
    }
    Ok(())
}

impl Report {
    fn subtitle(&self) -> String {
        let machine = if self.label.is_empty() {
            format!("{} {} CPU", self.os, self.arch)
        } else {
            self.label.clone()
        };
        let worker = if self.threads == 1 {
            "worker"
        } else {
            "workers"
        };
        let sample = if self.trials_per_level == 1 {
            "1 measured trial".to_owned()
        } else {
            format!("Median of {} measured trials", self.trials_per_level)
        };
        let parallelism = match self.tree {
            Tree::Xmss => format!("XMSS paths {} {worker} · signer 1 thread", self.threads),
            Tree::Vrf => "VRF 1 thread".to_owned(),
            Tree::Both => format!(
                "XMSS paths {} {worker} · signer and VRF 1 thread each",
                self.threads
            ),
        };
        format!("{machine} · {parallelism} · {sample}")
    }

    fn row(&self, title: &str, value: impl Fn(&Summary) -> String) -> Vec<String> {
        std::iter::once(title.to_owned())
            .chain(self.results.iter().map(value))
            .collect()
    }

    fn header(&self, title: &str) -> Vec<String> {
        self.row(title, |s| format!("Level {}", s.level))
    }

    fn signing(&self) -> Table {
        vec![
            self.header("Upstream XMSS signer"),
            self.row("Read cache + adapt header", |s| {
                duration(s.median_cache_read_ms)
            }),
            self.row("Load signer from bytes", |s| {
                duration(s.median_signer_load_ms)
            }),
            self.row("First signature on loaded key", |s| {
                duration(s.median_first_sign_ms)
            }),
            self.row("Cache file to first signature", |s| {
                duration(s.median_read_load_sign_ms)
            }),
            self.row("Same-subtree signature on loaded key", |s| {
                duration(s.median_steady_sign_ms)
            }),
            self.row("First signature across subtree boundary", |s| {
                duration(s.median_boundary_sign_ms)
            }),
        ]
    }

    fn per_key(&self) -> Table {
        vec![
            self.header("Per key"),
            self.row("Cache on disk", |s| bytes(s.layout.file_bytes)),
            self.row("RAM · Upper tree only", |s| bytes(s.layout.upper_bytes)),
            self.row("RAM · With level-10 staging", |s| {
                bytes(s.layout.upper_plus_staged_bytes)
            }),
            self.row("RAM · With full active subtree", |s| {
                bytes(s.layout.upper_plus_active_bytes)
            }),
            self.row("Leaves rebuilt", |s| grouped(s.layout.leaves_rebuilt)),
            self.row("Verify cache", |s| duration(s.median_upper_ms)),
            self.row("Build active subtree + check path", |s| {
                duration(s.median_lower_ms)
            }),
            self.row("First path ready", |s| duration(s.median_total_ms)),
            self.row("Observed first-path range", range),
        ]
    }

    fn sequential(&self) -> Table {
        vec![
            self.header("Sequential paths per key"),
            self.row("RAM · Upper + active + next", |s| {
                format!(
                    "{:.2} MiB",
                    s.layout.upper_plus_two_subtrees_bytes as f64 / 1048576.
                )
            }),
            self.row("Paths per subtree", |s| grouped(s.layout.leaves_rebuilt)),
            self.row("Rebuild + check path", |s| duration(s.median_lower_ms)),
            self.row("Amortized rebuild/path (estimate)", |s| {
                nanos(s.amortized_lower_ns_per_path)
            }),
            self.row("Cached path lookup", |s| nanos(s.median_lookup_ns_per_path)),
            self.row("Incremental preparation/path", |s| {
                nanos(s.median_prepare_ns_per_path)
            }),
            self.row("Rollover without precomputation", |s| {
                nanos(s.median_unprepared_rollover_ns)
            }),
            self.row("Rollover with precomputation", |s| {
                nanos(s.median_prepared_rollover_ns)
            }),
        ]
    }

    fn fleet(&self, keys: u32, ram: Ram) -> Table {
        let n = u64::from(keys);
        vec![
            self.header(&format!(
                "{} {}",
                grouped(n),
                if n == 1 { "key" } else { "keys" }
            )),
            self.row("Storage", |s| bytes(n * s.layout.file_bytes)),
            self.row("RAM", |s| bytes(n * ram.bytes(&s.layout))),
            self.row("Cache file to first signature", |s| {
                duration(f64::from(keys) * s.median_read_load_sign_ms)
            }),
        ]
    }

    fn vrf_row(&self, title: &str, value: impl Fn(&vrf::Summary) -> String) -> Vec<String> {
        std::iter::once(title.to_owned())
            .chain(self.vrf_results.iter().map(value))
            .collect()
    }

    fn vrf(&self) -> Table {
        vec![
            self.vrf_row("Per key", |s| format!("Level {}", s.level)),
            self.vrf_row("Cache on disk", |s| bytes(s.file_bytes)),
            self.vrf_row("RAM · Upper tree only", |s| bytes(s.upper_bytes)),
            self.vrf_row("RAM · With full active subtree", |s| {
                bytes(s.upper_plus_active_bytes)
            }),
            self.vrf_row("Leaves rebuilt", |s| grouped(s.leaves_rebuilt)),
            self.vrf_row("Verify cache", |s| nanos(s.median_upper_ms * 1e6)),
            self.vrf_row("Generate proof", |s| nanos(s.median_generation_ms * 1e6)),
            self.vrf_row("Verify proof", |s| nanos(s.median_verification_ms * 1e6)),
            self.vrf_row("First verified proof ready", |s| {
                nanos(s.median_total_ms * 1e6)
            }),
            self.vrf_row("Check both boundary slots", |s| {
                nanos(s.median_boundary_checks_ms * 1e6)
            }),
            self.vrf_row("Cache load incl. boundary checks", |s| {
                nanos(s.median_load_ms * 1e6)
            }),
            self.vrf_row("Next proof · Active subtree", |s| {
                nanos(s.median_same_subtree_ms * 1e6)
            }),
            self.vrf_row("Next proof · Different subtree", |s| {
                nanos(s.median_different_subtree_ms * 1e6)
            }),
        ]
    }

    fn vrf_fleet(&self, keys: u32) -> Table {
        let n = u64::from(keys);
        let title = format!("{} {}", grouped(n), if n == 1 { "key" } else { "keys" });
        vec![
            self.vrf_row(&title, |s| format!("Level {}", s.level)),
            self.vrf_row("Storage", |s| bytes(n * s.file_bytes)),
            self.vrf_row("RAM", |s| bytes(n * s.upper_bytes)),
            self.vrf_row("First proof", |s| {
                duration(f64::from(keys) * s.median_total_ms)
            }),
            self.vrf_row("Load with checks", |s| {
                duration(f64::from(keys) * s.median_load_ms)
            }),
        ]
    }

    fn combined(&self, keys: u32, ram: Ram) -> Table {
        let xmss = self
            .results
            .iter()
            .find(|s| s.level == 13)
            .unwrap_or(&self.results[0]);
        let vrf = self
            .vrf_results
            .iter()
            .find(|s| s.level == 16)
            .unwrap_or(&self.vrf_results[0]);
        let n = u64::from(keys);
        let row = |name: &str, x: u64, v: u64| {
            vec![
                name.to_owned(),
                bytes(n * x),
                bytes(n * v),
                bytes(n * (x + v)),
            ]
        };
        let ms = |t| duration(f64::from(keys) * t);
        vec![
            vec![
                format!(
                    "{} {}",
                    grouped(n),
                    if n == 1 { "validator" } else { "validators" }
                ),
                format!("XMSS L{}", xmss.level),
                format!("VRF L{}", vrf.level),
                "Combined".to_owned(),
            ],
            row("Storage", xmss.layout.file_bytes, vrf.file_bytes),
            row("RAM", ram.bytes(&xmss.layout), vrf.upper_bytes),
            vec![
                "First signature/proof".to_owned(),
                ms(xmss.median_read_load_sign_ms),
                ms(vrf.median_total_ms),
                ms(xmss.median_read_load_sign_ms + vrf.median_total_ms),
            ],
        ]
    }

    pub fn print(&self, mut out: impl Write, keys: u32, ram: Ram) -> io::Result<()> {
        writeln!(out, "\n{}\n", self.subtitle())?;
        if !self.results.is_empty() {
            writeln!(out, "leanXMSS · Full 2³²-leaf key\n")?;
            print_table(&mut out, self.signing())?;
            writeln!(
                out,
                "Warm filesystem cache · Same-subtree and boundary calls reuse one key per level · Verification follows timing.\n"
            )?;
            writeln!(out, "Parallel authentication-path benchmark\n")?;
            print_table(&mut out, self.per_key())?;
            writeln!(
                out,
                "Decoded cache to verified path · Excludes disk I/O, KDF and signing."
            )?;
            writeln!(out)?;
            print_table(&mut out, self.sequential())?;
            writeln!(
                out,
                "One leaf prepared per path · Lookup and rollover exclude path verification."
            )?;
            writeln!(out, "\nFleet estimates · {}\n", ram.label())?;
            print_table(&mut out, self.fleet(keys, ram))?;
            writeln!(
                out,
                "Serial loads · Packed XMSS nodes only · Excludes VRF and temporary buffers."
            )?;
        }
        if !self.vrf_results.is_empty() {
            writeln!(out, "\nleanVRF · Full 2³²-slot key\n")?;
            print_table(&mut out, self.vrf())?;
            writeln!(
                out,
                "First proof includes cache verification. Boundary checks are separate."
            )?;
            writeln!(
                out,
                "Next proofs exclude verification. Active subtree retains public nodes only."
            )?;
            writeln!(out, "\nFleet estimates · VRF upper tree only\n")?;
            print_table(&mut out, self.vrf_fleet(keys))?;
            writeln!(
                out,
                "Load with checks includes cache verification and proofs at both endpoints."
            )?;
        }
        if self.tree == Tree::Both {
            writeln!(out, "\nCombined fleet estimates\n")?;
            print_table(&mut out, self.combined(keys, ram))?;
            writeln!(
                out,
                "Serial first signature + first proof · Excludes separate VRF boundary checks."
            )?;
        }
        Ok(())
    }

    pub fn html(&self, keys: u32, ram: Ram) -> String {
        let data = serde_json::json!({
            "subtitle": self.subtitle(), "rows": self.per_key(), "signing": self.signing(), "sequential": self.sequential(),
            "vrfRows": self.vrf(), "vrfLevels": self.vrf_results.iter().map(|s| {
                serde_json::json!({
                    "level": s.level, "ms": s.median_total_ms, "load": s.median_load_ms,
                    "disk": s.file_bytes, "upper": s.upper_bytes, "active": s.upper_plus_active_bytes,
                })
            }).collect::<Vec<_>>(),
            "keys": keys, "ram": ram, "levels": self.results.iter().map(|s| {
                serde_json::json!({
                    "level": s.level, "ms": s.median_total_ms, "sign": s.median_read_load_sign_ms, "disk": s.layout.file_bytes,
                    "upper": s.layout.upper_bytes, "staged": s.layout.upper_plus_staged_bytes,
                    "active": s.layout.upper_plus_active_bytes, "prefetch": s.layout.upper_plus_two_subtrees_bytes,
                })
            }).collect::<Vec<_>>(),
        });
        // A machine label may contain HTML, including a closing script tag.
        let json = data.to_string().replace('<', "\\u003c");
        include_str!("report.html").replace("__BENCH_DATA__", &json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readable_units() {
        assert_eq!(grouped(1_048_576), "1,048,576");
        assert_eq!(bytes(Layout::new(10).file_bytes * 100), "7.81 GiB");
        assert_eq!(bytes(Layout::new(20).upper_plus_staged_bytes), "240 KiB");
        assert_eq!(duration(8868.09), "8.87 s");
        assert_eq!(duration(10907.2278 * 100.), "18.2 min");
    }
}
