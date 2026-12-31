use std::process::Command;

#[test]
fn streaming_html_keeps_tables_on_stderr() {
    let output = Command::new(env!("CARGO_BIN_EXE_xmss-cache-bench"))
        .args([
            "--levels",
            "12",
            "--vrf-levels",
            "16",
            "--trials",
            "1",
            "--html",
            "-",
        ])
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{stderr}");
    assert!(stderr.contains("First path ready") && stderr.contains("Fleet estimates"));
    assert!(stderr.contains("Rollover with precomputation"));
    assert!(stderr.contains("Combined fleet estimates"));
    assert!(stderr.contains("XMSS L12") && stderr.contains("VRF L16"));
    let html = String::from_utf8(output.stdout).unwrap();
    assert!(html.contains("Cache file to first signature"));
    assert!(html.contains("Same-subtree signature on loaded key"));
    assert!(html.contains("First signature across subtree boundary"));
    assert!(html.contains("Incremental preparation/path"));
    assert!(html.contains("First verified proof ready"));
    assert!(html.contains("vrfLevels"));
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
            "--tree", "xmss", "--levels", "10", "--trials", "2", "--ram", "prefetch", "--json",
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
    let fresh = summary["signing_trials"].as_array().unwrap();
    let steady = summary["steady_signing_trials"].as_array().unwrap();
    assert_eq!(fresh.len(), 2);
    assert_eq!(steady.len(), 2);
    for (first, next) in fresh.iter().zip(steady) {
        assert_eq!(first["leaf"], next["leaf"]);
        assert_eq!(
            next["previous_leaf"].as_u64().unwrap() + 1,
            next["leaf"].as_u64().unwrap()
        );
        assert_eq!(first["signature_sha256"], next["signature_sha256"]);
        assert!(next["sign_ms"].as_f64().unwrap() > 0.);
    }
    let expected_median =
        (steady[0]["sign_ms"].as_f64().unwrap() + steady[1]["sign_ms"].as_f64().unwrap()) / 2.;
    assert!((summary["median_steady_sign_ms"].as_f64().unwrap() - expected_median).abs() < 1e-6);
    let boundaries = summary["boundary_signing_trials"].as_array().unwrap();
    assert_eq!(boundaries.len(), 2);
    let expected_boundary_median = (boundaries[0]["sign_ms"].as_f64().unwrap()
        + boundaries[1]["sign_ms"].as_f64().unwrap())
        / 2.;
    assert!(
        (summary["median_boundary_sign_ms"].as_f64().unwrap() - expected_boundary_median).abs()
            < 1e-6
    );
    let expected = summary["median_lower_ms"].as_f64().unwrap() * 1e6 / 1024.;
    assert!((summary["amortized_lower_ns_per_path"].as_f64().unwrap() - expected).abs() < 1e-6);
}

#[test]
fn upstream_signers_verify_identical_signatures_at_adjacent_cache_levels() {
    let output = Command::new(env!("CARGO_BIN_EXE_xmss-cache-bench"))
        .args([
            "--tree", "xmss", "--levels", "12,13,14", "--trials", "1", "--json",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        data["xmss_signer_revision"],
        "3c8f5d4070933b8ed6027b715d50b6ce11b03e44"
    );
    let levels = data["results"].as_array().unwrap();
    assert_eq!(levels.len(), 3);
    let reference_boundary = &levels[0]["boundary_signing_trials"][0];
    for summary in levels {
        let trials = summary["signing_trials"].as_array().unwrap();
        assert_eq!(trials.len(), 1);
        let t = &trials[0];
        assert_eq!(t["leaf"], summary["trials"][0]["leaf"]);
        // The default L13 upstream build produced this verified signature.
        assert_eq!(
            t["signature_sha256"],
            "dd7dcdcaf7dcff2aa4cabe2be0306cbdc00a1cacccdf95e7a73528c222de84b0"
        );
        let ms = |name: &str| t[name].as_f64().unwrap();
        for phase in ["read_ms", "load_ms", "first_sign_ms"] {
            assert!(ms(phase) > 0.);
        }
        assert!(
            (ms("read_ms") + ms("load_ms") + ms("first_sign_ms") - ms("total_ms")).abs() < 1e-6
        );
        let steady = summary["steady_signing_trials"].as_array().unwrap();
        assert_eq!(steady.len(), 1);
        assert_eq!(steady[0]["signature_sha256"], t["signature_sha256"]);
        let level = summary["level"].as_u64().unwrap();
        let same_start = steady[0]["previous_leaf"].as_u64().unwrap();
        let same_end = steady[0]["leaf"].as_u64().unwrap();
        assert_eq!(same_start + 1, same_end);
        assert_eq!(same_start >> level, same_end >> level);
        let boundary = summary["boundary_signing_trials"].as_array().unwrap();
        assert_eq!(boundary.len(), 1);
        let cross = &boundary[0];
        let last = cross["previous_leaf"].as_u64().unwrap();
        let first = cross["leaf"].as_u64().unwrap();
        assert_eq!(last + 1, first);
        assert_eq!(first % (1 << level), 0);
        assert_eq!((last >> level) + 1, first >> level);
        assert!(cross["fresh_sign_ms"].as_f64().unwrap() > 0.);
        assert!(cross["sign_ms"].as_f64().unwrap() > 0.);
        assert_eq!(cross["leaf"], reference_boundary["leaf"]);
        assert_eq!(
            cross["signature_sha256"],
            reference_boundary["signature_sha256"]
        );
        assert_eq!(cross["signature_sha256"].as_str().unwrap().len(), 64);
        assert_eq!(summary["median_boundary_sign_ms"], cross["sign_ms"]);
        assert_eq!(summary["median_steady_sign_ms"], steady[0]["sign_ms"]);
        assert_eq!(summary["median_first_sign_ms"], t["first_sign_ms"]);
        assert_eq!(summary["median_read_load_sign_ms"], t["total_ms"]);
    }
}

#[test]
fn vrf_only_reports_sparse_and_cached_requests() {
    let output = Command::new(env!("CARGO_BIN_EXE_xmss-cache-bench"))
        .args([
            "--tree", "vrf", "--levels", "16,13,13", "--trials", "1", "--json",
        ])
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{stderr}");
    assert!(!stderr.contains("leanXMSS"));
    let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["results"], serde_json::json!([]));
    let results = data["vrf_results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[1]["file_bytes"], 2_621_442);
    assert_eq!(results[1]["upper_bytes"], 5_242_840);
    assert_eq!(results[1]["upper_plus_active_bytes"], 10_485_640);
    for summary in results {
        let level = summary["level"].as_u64().unwrap();
        let trials = summary["trials"].as_array().unwrap();
        assert_eq!(trials.len(), 1);
        let val = |name: &str| trials[0][name].as_f64().unwrap();
        let index = |name: &str| trials[0][name].as_u64().unwrap() >> level;
        assert_eq!(index("slot"), index("same_subtree_slot"));
        assert_ne!(index("slot"), index("different_subtree_slot"));
        assert!(
            (val("upper_ms") + val("generation_ms") + val("verification_ms") - val("total_ms"))
                .abs()
                < 1e-6
        );
        assert!((val("upper_ms") + val("boundary_checks_ms") - val("load_ms")).abs() < 1e-6);
    }
}
