# Contributing

## Development

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-features
cargo build --locked -p adamantium --no-default-features
cargo clippy --locked -p adamantium --all-targets --no-default-features -- -D warnings
cargo test --locked -p adamantium --no-default-features
node --test style/scripts/evaluate-decisions.test.mjs
```

[GitHub Actions](.github/workflows/ci.yml) runs the same commands on pull requests and pushes to `main`.

CI also runs the library's tests on `wasm32-wasip1` under Wasmtime, with and without Tokio. To run them locally, install the target and Wasmtime:

```sh
export CARGO_TARGET_WASM32_WASIP1_RUNNER="wasmtime run"
cargo test --locked --target wasm32-wasip1 -p adamantium --lib --tests
cargo test --locked --target wasm32-wasip1 -p adamantium --lib --tests --no-default-features
cargo test --locked --target wasm32-wasip1 -p adamantium --lib --tests --features serde,tracing
```

Tokio on WASI has no multi-threaded runtime and no paused clock, so tests that need either are compiled out there with `#[cfg(not(target_os = "wasi"))]`. Tests that need a second thread or catch a panic are marked `#[cfg_attr(target_os = "wasi", ignore = "...")]`. Doctests and examples are not run on WASI.

The repository follows its own rules. Where the library needs restricted features, such as the `JoinSet` inside `Tasks` and the `Mutex` inside `Actor`, the code uses an `allow` with a reason. The CLI tests run `cargo adamantium check` against fixture crates with and without rule violations. They require Clippy and network access on the first run.

Use plain technical English to document public Rust functions and structs. Keep
internal comments for non-obvious concurrency invariants. Leave Kan card keys
out of comments.

## Releasing

Both crates use the MIT license and share the version in `[workspace.package]`.
Record user-visible changes for both crates under `Unreleased` in
[CHANGELOG.md](CHANGELOG.md), grouped by the Keep a Changelog categories
(`Added`, `Changed`, `Deprecated`, `Removed`, `Fixed`, and `Security`). Name the
affected crate when a change applies to only one of them.

Prepare each release in a pull request:

1. Bump `[workspace.package].version` and update the lockfiles to match.
   Update the GitHub Action versions in `docs/cli.md` and the error example in `action.yml`.
2. Move the `Unreleased` entries into a section for the new version with its
   release date (`YYYY-MM-DD`), newest release first. Keep an empty `Unreleased`
   section for future changes.
3. Add a comparison link for the new version and update the `Unreleased` link
   to compare the new tag with `HEAD`.
4. Inspect both crate archives and run the publish dry runs below. Each
   archive must contain `CHANGELOG.md`. Edit only the root changelog:
   `cli/CHANGELOG.md` is a symlink to it, which
   [Cargo packages as a regular file](https://doc.rust-lang.org/cargo/commands/cargo-package.html#description).
5. After the release pull request merges, push the matching `v<version>` tag and
   send Mauricio the publish workflow run link. The workflow's `assets` job
   creates and publishes the GitHub release for the tag before either crate is
   published, with generated notes and both native deep-lint libraries attached.
   To use that version's changelog entry as the release notes, including any
   link definitions it uses, edit the release the run created rather than
   creating another one. The `crates-io` approval gates only the `publish`
   job, so the release is public before it is approved.

Pull requests run `cargo publish --dry-run` for each crate to verify that its
archive builds independently of this checkout. To inspect the archives locally:

```sh
cargo package --list -p adamantium
cargo package --list -p cargo-adamantium
cargo publish --locked --registry crates-io -p adamantium --all-features --dry-run
cargo publish --locked --registry crates-io -p cargo-adamantium --dry-run
```

Pushing a tag named `v` followed by the workspace version, such as `v0.1.0`,
starts the [publish workflow](.github/workflows/publish.yml), which runs its
jobs in this order:

1. `verify` checks the tag against both crate versions, requires its commit to
   have been merged into `main`, runs the Rust tests and Clippy, and dry-runs
   both archives.
2. `libraries` calls [deep-libraries.yml](.github/workflows/deep-libraries.yml)
   to build and stage the native deep-lint libraries and their release pins for
   Linux x86_64 and macOS arm64.
3. `assets` creates or updates the GitHub release for the tag, attaches both
   libraries, and checks the public downloads against the built files.
4. `publish` runs once per crate. Before publishing `cargo-adamantium`, it
   packages the verified pins (`cli/src/deep/{linux-x86_64,darwin-arm64}.json`)
   into the CLI.

The jobs that check out code all use the triggering commit SHA, and `assets`
and `publish` take the libraries and pins as downloaded artifacts, so moving
the tag cannot change the source between jobs. Each crate publishes in its own
matrix job so a failed upload can be retried without uploading the other crate
again.

The publish jobs use crates.io [Trusted Publishing](https://crates.io/docs/trusted-publishing):
each job exchanges a GitHub OIDC identity for a crates.io token that lasts for
that job, so the repository stores no registry credential. Both crates trust
only `publish.yml` running in the `crates-io` environment, which makes the
environment the release approval boundary. A repository administrator must
configure its protections in GitHub:

- Protect `main` so release commits enter it through reviewed pull requests
  with passing checks.
- Create an active tag ruleset for `v*` that restricts tag creation, updates and
  deletion to authorized release maintainers.
- Create the `crates-io` environment with authorized release maintainers as
  required reviewers, disable protection-rule bypasses, and restrict deployment
  refs to selected **tags** matching `v*`.
- On crates.io, give each crate a Trusted Publisher for this repository with
  workflow `publish.yml` and environment `crates-io`. Omitting the environment
  would let any run of the workflow publish without approval.
- Don't store a `CARGO_REGISTRY_TOKEN` secret. A repository or organization
  secret is available to other workflows and would bypass the release approval
  boundary.

An environment reviewer must check that the pending job's commit SHA is the
approved release commit before allowing either publish job to run. A job
waiting for approval has no OIDC identity and so no crates.io token.
Referencing an environment in YAML does not configure these protections: GitHub
automatically creates a missing environment without reviewers. See GitHub's
[environment setup](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments)
and [tag rules](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/available-rules-for-rulesets).

Version 0.1.0 of both crates was published by hand to create them, because
Trusted Publishing only works for crates that already exist. It has no tag;
0.1.1 was the first tagged release. Prepare and review each release before
pushing its tag: published crate versions cannot be overwritten or deleted.
