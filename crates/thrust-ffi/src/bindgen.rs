//! Generates the Swift bindings: `cargo run -p thrust-ffi --features bindgen
//! --bin uniffi-bindgen -- generate --library <libthrust_ffi.a|dylib> --language swift --out-dir <dir>`.
fn main() {
    uniffi::uniffi_bindgen_main()
}
