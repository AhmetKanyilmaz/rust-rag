#[test]
fn cli_reports_scaffold_status() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_rust-rag"))
        .output()
        .expect("CLI binary should run");

    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).expect("CLI output should be UTF-8"),
        "rust-rag CLI scaffold\n"
    );
}
