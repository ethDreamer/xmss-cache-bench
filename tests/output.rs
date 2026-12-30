use std::process::Command;

#[test]
fn streaming_html_keeps_tables_on_stderr() {
    let output = Command::new(env!("CARGO_BIN_EXE_xmss-cache-bench"))
        .args(["--levels", "12", "--trials", "1", "--html", "-"])
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{stderr}");
    assert!(stderr.contains("First path ready") && stderr.contains("Fleet estimates"));
    assert!(stderr.contains("Rollover with precomputation"));
    let html = String::from_utf8(output.stdout).unwrap();
    assert!(html.contains("Incremental preparation/path"));
    assert!(html.starts_with("<!doctype html>") && html.trim_end().ends_with("</html>"));
    assert!(!html.contains("__BENCH_DATA__"));
}

#[test]
fn rejects_two_stdout_formats_before_starting_the_benchmark() {
    let output = Command::new(env!("CARGO_BIN_EXE_xmss-cache-bench"))
        .args(["--json", "--html", "-"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("both require stdout")
    );
}

#[test]
fn json_reports_separate_measured_trials_and_prefetch_ram() {
    let output = Command::new(env!("CARGO_BIN_EXE_xmss-cache-bench"))
        .args([
            "--levels", "10", "--trials", "2", "--ram", "prefetch", "--json",
        ])
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{stderr}");
    assert!(stderr.contains("Upper tree + active and next subtrees"));
    let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let summary = &data["results"][0];
    let startup = summary["trials"].as_array().unwrap();
    let sequential = summary["sequential_trials"].as_array().unwrap();
    assert_eq!(startup.len(), 2);
    assert_eq!(sequential.len(), 2);
    for (s, t) in startup.iter().zip(sequential) {
        assert_eq!(
            s["leaf"].as_u64().unwrap() & !1023,
            t["first_leaf"].as_u64().unwrap()
        );
        assert!(t["prepare_ns_per_path"].as_f64().unwrap() > 0.);
    }
    let expected = summary["median_lower_ms"].as_f64().unwrap() * 1e6 / 1024.;
    assert!((summary["amortized_lower_ns_per_path"].as_f64().unwrap() - expected).abs() < 1e-6);
}
