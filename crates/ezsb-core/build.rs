//! Rebuilds the crate when a language file changes: `i18n!` builds `locales/` in, and cargo
//! doesn't see that by itself.

fn main() {
    println!("cargo:rerun-if-changed=locales");
}
