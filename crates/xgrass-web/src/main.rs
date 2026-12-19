//! Compatibility entry point for `pnpm dev` / `cargo run -p xgrass-web`.
//! It runs the exact same authenticated Host implementation as
//! `xgrass-harness`; there is no second unauthenticated service.
fn main() {
    xgrass_host::cli::run();
}
