use std::{env, fs, path::PathBuf};

fn main() {
    slint_build::compile("ui/main.slint").expect("could not compile Rust Android UI");

    let crate_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let pony_root = crate_dir.join("../../Ponies");
    let mut names = fs::read_dir(&pony_root)
        .expect("could not read the Ponies directory")
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join("pony.ini").is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect::<Vec<_>>();
    names.sort_by_key(|name| name.to_lowercase());

    let generated = format!(
        "pub const PONY_NAMES: &[&str] = &[{}];\n",
        names.iter().map(|name| format!("{name:?}")).collect::<Vec<_>>().join(",")
    );
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("pony_names.rs");
    fs::write(out, generated).expect("could not write generated pony list");
    println!("cargo:rerun-if-changed={}", pony_root.display());
    println!("cargo:rerun-if-changed=ui/main.slint");
}
