use super::{Layout, Report, Summary};
use anyhow::{Context, Result};
use clap::ValueEnum;
use serde::Serialize;
use std::{fs, path::Path};

#[derive(Clone, Copy, ValueEnum, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Ram {
    Upper,
    Staged,
    Active,
}

impl Ram {
    fn bytes(self, layout: &Layout) -> u64 {
        match self {
            Self::Upper => layout.upper_bytes,
            Self::Staged => layout.upper_plus_staged_bytes,
            Self::Active => layout.upper_plus_active_bytes,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Upper => "Upper tree only",
            Self::Staged => "Upper tree + level-10 staging",
            Self::Active => "Upper tree + full active subtree",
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

fn print_table(table: Table) {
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
            println!(
                "{}",
                "─".repeat(widths.iter().sum::<usize>() + 2 * (widths.len() - 1))
            );
        }
        print!("{:<width$}", row[0], width = widths[0]);
        for (cell, width) in row.iter().zip(&widths).skip(1) {
            print!("  {cell:>width$}");
        }
        println!();
    }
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
        format!("{machine} · {} {worker} · {sample}", self.threads)
    }

    fn row(&self, title: &str, value: impl Fn(&Summary) -> String) -> Vec<String> {
        std::iter::once(title.to_owned())
            .chain(self.results.iter().map(value))
            .collect()
    }

    fn header(&self, title: &str) -> Vec<String> {
        self.row(title, |s| format!("Level {}", s.level))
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
            self.row("Observed startup range", range),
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
            self.row("Startup", |s| duration(f64::from(keys) * s.median_total_ms)),
        ]
    }

    pub fn print(&self, keys: u32, ram: Ram) {
        println!("\nleanXMSS · Full 2³²-leaf key\n{}\n", self.subtitle());
        print_table(self.per_key());
        println!("Decoded cache to verified path · Excludes disk I/O, KDF and signing.");
        println!("\nFleet estimates · {}\n", ram.label());
        print_table(self.fleet(keys, ram));
        println!("Serial loads · Packed XMSS nodes only · Excludes VRF and temporary buffers.");
    }

    pub fn write_html(&self, path: &Path, keys: u32, ram: Ram) -> Result<()> {
        let data = serde_json::json!({
            "subtitle": self.subtitle(), "rows": self.per_key(),
            "keys": keys, "ram": ram, "levels": self.results.iter().map(|s| {
                serde_json::json!({
                    "ms": s.median_total_ms, "disk": s.layout.file_bytes,
                    "upper": s.layout.upper_bytes, "staged": s.layout.upper_plus_staged_bytes,
                    "active": s.layout.upper_plus_active_bytes,
                })
            }).collect::<Vec<_>>(),
        });
        // A machine label may contain HTML, including a closing script tag.
        let json = data.to_string().replace('<', "\\u003c");
        let html = include_str!("report.html").replace("__BENCH_DATA__", &json);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, html).with_context(|| format!("writing {}", path.display()))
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
