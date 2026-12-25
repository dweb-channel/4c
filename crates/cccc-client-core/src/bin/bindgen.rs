//! The UniFFI generator, locked to the version the crate itself uses.
//! Run it through `scripts/generate_client_core_bindings.sh`.

fn main() {
    uniffi::uniffi_bindgen_main();
}
