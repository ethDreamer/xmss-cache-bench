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
    let html = String::from_utf8(output.stdout).unwrap();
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
