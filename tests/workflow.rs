#[test]
fn workflow() {
    let result = std::process::Command::new("sh")
        .arg("tests/workflow.sh")
        .arg(env!("CARGO_BIN_EXE_versioner"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .unwrap();
    assert!(result.success());
}

#[test]
fn github_integration() {
    let status = std::process::Command::new("sh")
        .arg("tests/github.sh")
        .arg(env!("CARGO_BIN_EXE_versioner"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn standalone_assets() {
    assert!(
        std::process::Command::new("sh")
            .arg("tests/assets.sh")
            .arg(env!("CARGO_BIN_EXE_versioner"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn legacy_gitflow() {
    assert!(
        std::process::Command::new("sh")
            .arg("tests/legacy.sh")
            .arg(env!("CARGO_BIN_EXE_versioner"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn refresh_and_commit() {
    assert!(
        std::process::Command::new("sh")
            .arg("tests/refresh.sh")
            .arg(env!("CARGO_BIN_EXE_versioner"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn ticket_free_workflow() {
    assert!(
        std::process::Command::new("sh")
            .arg("tests/plain.sh")
            .arg(env!("CARGO_BIN_EXE_versioner"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .status()
            .unwrap()
            .success()
    );
}
