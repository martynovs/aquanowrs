# Working on aquanow

## Quality gates

Use the tools pinned in `mise.toml` with mise shims on `PATH`.

1. Run `just clippy` and fix all warnings. Use a narrowly scoped `#[expect(clippy::…, reason = "…")]` for intentional exceptions.
2. Run `just gate`. Cover at least 90% of lines in every measured function and fix CRAP regressions or new scores above the configured threshold. Report coverage is a percentage, not a fraction. Refresh the baseline only for explicitly accepted debt.
3. Run `cargo fmt --all`, then `just ci` for final verification, including doctests and the MSRV build.

Keep logs, scratch files, and the original Postman collection under `tmp/`.

## API boundaries

- Use distinct types for API keys, IDs, symbols, and tickers. Preserve decimal precision when sending monetary amounts.
- Sign the exact Aquanow REST contract: compact JSON in `httpMethod`, `path`, `nonce` order, excluding the query and body. Use the injected clock for nonce tests.
- Test new routes against local HTTP mocks. Keep credentials and arbitrary response bodies out of diagnostics. Public market data requests must never include authenticated headers.
