//! Writes the Brotli form of each web view file that `serve.rs` serves compressed into `OUT_DIR`,
//! under its path from the repository's root, so the bytes come from the crate pinned in Cargo.lock.

use std::path::Path;

/// The files `serve.rs` marks `brotli`, from the repository's root.
const FILES: &[&str] = &[
    "crates/priory-core/web/dist/app.js",
    "crates/priory-core/web/dist/md-worker.js",
    "crates/priory-core/web/dist/chart.js",
    "crates/priory-core/web/dist/diff/page.js",
    "crates/priory-core/web/dist/diff/view.js",
    "crates/priory-core/web/dist/diff/worker.js",
    "crates/priory-core/web/dist/diff/rust.js",
    "crates/priory-core/web/dist/diff/typescript.js",
    "crates/priory-core/web/dist/diff/tsx.js",
    "crates/priory-core/web/dist/diff/javascript.js",
    "crates/priory-core/web/dist/diff/jsx.js",
    "crates/priory-core/web/dist/diff/css.js",
    "crates/priory-core/web/dist/diff/html.js",
    "crates/priory-core/web/dist/diff/json.js",
    "crates/priory-core/web/dist/diff/toml.js",
    "crates/priory-core/web/dist/diff/yaml.js",
    "crates/priory-core/web/dist/diff/sql.js",
    "crates/priory-core/web/dist/diff/python.js",
    "crates/priory-core/web/dist/diff/shellscript.js",
    "crates/priory-core/web/dist/diff/nix.js",
    "crates/priory-core/web/dist/diff/terraform.js",
    "crates/priory-core/web/dist/diff/markdown.js",
    "crates/priory-core/web/dist/LICENSES.txt",
    "crates/priory-core/web/sw.js",
    "crates/priory-core/web/app.css",
    "design/tokens/structure.css",
    "design/tokens/themes.css",
];

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Path::new(&std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR")).to_owned();
    // One thread a file, so the build waits for the largest, not their sum.
    std::thread::scope(|scope| {
        for file in FILES {
            scope.spawn(|| compress(&root, &out, file));
        }
    });
}

fn compress(root: &Path, out: &Path, file: &str) {
    let source = root.join(file);
    println!("cargo::rerun-if-changed={}", source.display());
    let plain = std::fs::read(&source).unwrap_or_else(|error| panic!("read {file}: {error}"));
    let params = brotli::enc::BrotliEncoderParams {
        quality: 11,
        lgwin: 22,
        size_hint: plain.len(),
        ..Default::default()
    };
    let mut compressed = Vec::new();
    brotli::BrotliCompress(&mut plain.as_slice(), &mut compressed, &params)
        .unwrap_or_else(|error| panic!("compress {file}: {error}"));
    let target = out.join(format!("{file}.br"));
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, compressed).unwrap_or_else(|error| panic!("write {file}.br: {error}"));
}
