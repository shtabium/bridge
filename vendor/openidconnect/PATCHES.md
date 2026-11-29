# Bridge patch for openidconnect

Source: [openidconnect 4.0.1](https://crates.io/crates/openidconnect/4.0.1), upstream commit [b639b5d](https://github.com/ramosbugs/openidconnect-rs/tree/b639b5d39eac6903238867aeb2b29326502e6b26). The original MIT license is in `LICENSE`.

RSA PKCS#1 v1.5, RSA-PSS and P-256/P-384 signature operations use `ring`, which Bridge already uses for TLS. The fork removes the `rsa`, `p256` and `p384` dependencies. The PKCS#1 crate remains for PEM and public key encoding. RSA verification requires a modulus of at least 2048 bits. OIDC verification and token handling continue to use the upstream implementation.

Both Cargo workspace roots point to this directory. When upgrading upstream, use both lockfiles to check that RUSTSEC-2023-0071 and RUSTSEC-2026-0387 remain resolved. Run the upstream library tests with `cargo test --manifest-path vendor/openidconnect/Cargo.toml --lib --features timing-resistant-secret-traits`.
