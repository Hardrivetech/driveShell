Contributing to driveshell
=========================

Thanks for your interest in contributing! A few simple guidelines:

- Filing issues: Open a clear issue describing the problem or feature with reproduction steps.
- Development setup: Use the Rust 2021 toolchain. Run `cargo build`, `cargo test`, and `cargo clippy` before opening a PR.
- Formatting: Run `cargo fmt` and ensure no formatting changes remain in your branch.
- Linting: We run `cargo clippy --all-targets --all-features -- -D warnings` in CI; fix clippy warnings before merging.
- Tests: Add unit or integration tests for new behavior. Integration tests belong in the `tests/` directory.
- Commits & PRs: Use clear, small commits. Rebase or squash locally if requested by maintainers.

If you're adding plugins or examples, include a short README or `PLUGIN.md` changes describing the plugin contract and any environment variables used.

Thank you — maintainers will review and provide feedback.
