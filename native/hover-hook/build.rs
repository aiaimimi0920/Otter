//! Generate the same compatibility symbol for the EXE's rlib and the portable DLL.
//! This is an accidental-mixing detector, not a cryptographic signature.
use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
};

fn main() {
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=../../version-state.json");
    let mut sources: Vec<_> = fs::read_dir("src")
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .collect();
    sources.sort();
    sources.push("../../version-state.json".into());
    let mut fingerprint = DefaultHasher::new();
    for path in sources {
        fs::read_to_string(path)
            .unwrap()
            .replace("\r\n", "\n")
            .hash(&mut fingerprint);
    }
    println!(
        "cargo:rustc-env=OTTER_HOOK_MARKER=otter_live_hook_abi1_{}_{:016x}",
        env!("CARGO_PKG_VERSION").replace('.', "_"),
        fingerprint.finish()
    );
}
