use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=patches");
    let mut code = String::from("fn bundled(id:u16)->Option<&'static str>{match id {");
    for id in 0..=0xa4 {
        let path = PathBuf::from(format!("patches/{id:02X}.patch"));
        if path.is_file() {
            let text = fs::read_to_string(path).unwrap();
            code.push_str(&format!("{id}=>Some({text:?}),"));
        }
    }
    code.push_str("_=>None}}");
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("patches.rs"),
        code,
    )
    .unwrap();
}
