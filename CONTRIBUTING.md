# Contributing to MySkills

The most useful contribution is a small, reproducible case where the application draws the wrong conclusion about a skill. A failed request followed by a successful retry is a good example. A reader should preserve both observations, and the user should still decide whether the delivered work passes review.

## Get a local build

Use stable Rust, Cargo and your platform’s C/C++ build tools. The [build guide](docs/guide.md#build-from-source) and [desktop workflow](.github/workflows/native.yml) describe the native packages and targets.

```sh
cargo build --release --locked
python3 scripts/demo.py --check
python3 scripts/demo.py
```

The first demo command checks the event sequence and exits. The second opens a [fictional session](docs/demo.md) in a temporary workspace. To test your own fixtures, pass separate `--home` and `--data` directories to the MySkills executable. Keep private logs and real skill files out of fixtures.

The [design notes](DESIGN.md) explain what a recorded event can tell you. The [engineering guide](docs/engineering.md) maps features to source files and describes how data is stored. Both are in Chinese.

## Make one focused change

- **Readers and evidence** live in [src/logreaders](src/logreaders), [src/logreaders.rs](src/logreaders.rs) and [src/evidence.rs](src/evidence.rs). Add a synthetic fixture and assertions about turn numbers, status, missing receipts and recovery. Preserve the distinction between a request, a read, an explicit load and a human verdict.
- **Desktop screens** live in [src/ui](src/ui) and the replay, backup and experiment modules. Test keyboard access, narrow and wide windows, and both themes. For layout regressions, check the rendered positions with long translated labels. Keep user input, filenames and model replies unchanged.
- **Translations** use Chinese source strings with [five bundled catalogs](locales) and [a small lookup module](src/i18n.rs). Use `tr` for interface labels and `msg!` for formatted copy. Keep placeholders in source order, including formatting instructions. Map visible labels separately from storage keys. Recheck the language selector on the welcome screen and under **Settings → Appearance**.
- **Documentation** starts at [the language index](docs/languages.md). Keep file names, commands and link targets consistent. Use the actual control names in the target language.

## Verify and submit

```sh
cargo fmt --all -- --check
cargo clippy --release --all-targets --locked -- -D warnings
cargo test --release --locked
git diff --check
```

Mention the platform, tests run and any untested behavior. Include a screenshot for visible changes only when the entire frame uses invented data. Do not commit build products, real logs, private configuration, recordings of your desktop or generated state. Please [report security problems privately](SECURITY.md).

You can [open an issue](https://github.com/HankLei818/MySkills/issues/new/choose) in any supported language. If you want to add a new log format, start with the smallest fictional exchange that shows how the client records a request and its outcome.
