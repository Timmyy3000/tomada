# Contributing to Tomada

Tomada is a local video editing engine with an MCP server and a Rust SDK. This repository is a good place to work on editing operations, rendering, audio, project history and client integrations.

## Start with a small change

- **Found a bug?** [Open a bug report](https://github.com/Timmyy3000/tomada/issues/new?template=bug_report.yml) with the smallest edit that reproduces it. For a timing issue, include the frame rate, sample rate and the first frame or sample that differs.
- **Proposing an editing feature?** [Describe the workflow](https://github.com/Timmyy3000/tomada/issues/new?template=feature_request.yml) and the result you expect. Discuss changes to the project format or public API before doing a large implementation.
- **Improving the docs?** A small pull request with a corrected command or a clearer example is welcome.
- **Reporting a vulnerability?** Follow the [security policy](SECURITY.md).

## Set up a checkout

Fork the repository, clone your fork and create a branch from `main`. Install the [build requirements](docs/development.md#build-and-test). Rustup uses the pinned toolchain in this repository.

```sh
git switch -c improve-clip-trimming
cargo check --locked --all-targets
cargo test --locked --test clip_trims
```

Replace `clip_trims` with the relevant file name from [tests](tests), without the extension. The [first cut example](README.md#try-the-engine-locally) exercises the server with generated footage. See the [test guide](docs/development.md) for graphics and media dependencies.

## Send a pull request

1. Keep the change focused. Format the Rust code you touch and avoid unrelated formatting changes.
2. Add a regression test for a bug fix. Use generated media when possible. Never include private footage, credentials or local project files.
3. Run the relevant tests and, when practical, `cargo test --locked`. Tell reviewers which checks you ran and what you could not verify.
4. Update the [engine reference](docs/reference.md) for API changes and an Unreleased section at the top of the [changelog](CHANGELOG.md) for user-facing changes.
5. Open a pull request against `main`. For visual changes, a before-and-after frame or a short clip helps reviewers see the difference.

By contributing, you agree to license your original contributions under the [MIT License](LICENSE). Identify the source and license of any third-party material.

Please follow our [Code of Conduct](CODE_OF_CONDUCT.md).
