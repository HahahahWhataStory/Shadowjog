use std::{env, fs, path::PathBuf};

fn main() {
    #[cfg(target_os = "macos")]
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/host/mac.m");
        cc::Build::new()
            .file("src/host/mac.m")
            .flag("-fobjc-arc")
            .compile("mac_host");
        for framework in ["AppKit", "GameController", "CoreHaptics"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
        // Match the stack used by the game thread on other platforms.
        println!("cargo:rustc-link-arg-bin=shadowjog=-Wl,-stack_size,0x1000000");
    }
    println!("cargo:rerun-if-changed=patches");
    let mut code = String::new();
    for (name, kind) in [("bundled", "patch"), ("bundled_mesh", "mesh")] {
        code.push_str(&format!(
            "pub fn {name}(id:u16)->Option<&'static str>{{match id {{"
        ));
        for id in 0..=0xa4 {
            let path = PathBuf::from(format!("patches/{id:02X}.{kind}"));
            if path.is_file() {
                let text = fs::read_to_string(path).unwrap();
                code.push_str(&format!("{id}=>Some({text:?}),"));
            }
        }
        code.push_str("_=>None}}\n");
    }
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("patches.rs"),
        code,
    )
    .unwrap();
}
