use std::{fs, process::Command};

#[test]
fn setup_rejects_wrong_game_without_starting_or_writing_assets() {
    let dir = std::env::temp_dir().join(format!("shadowjog setup {}", std::process::id()));
    let data = dir.join("recompdata");
    fs::create_dir(&dir).unwrap();
    fs::create_dir(&data).unwrap();
    fs::write(data.join("wrong.sfc"), b"wrong game").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_shadowjog"))
        .current_dir(&dir)
        .env("RECOMPLAUNCHER_DATA", &data)
        .args(["--prepare", "--game=wrong.sfc"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.starts_with("wrong-input game Select the US version"),
        "{error}"
    );
    assert!(!data.join("assets").exists());
    fs::remove_dir_all(dir).unwrap();
}
