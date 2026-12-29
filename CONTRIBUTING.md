# Flutto Filer · Contribute

<p align="center"><b>English</b> · <a href="CONTRIBUTING.zh-CN.md">简体中文</a> · <a href="CONTRIBUTING.zh-TW.md">繁體中文</a> · <a href="CONTRIBUTING.ja.md">日本語</a> · <a href="CONTRIBUTING.de.md">Deutsch</a> · <a href="CONTRIBUTING.es.md">Español</a> · <a href="CONTRIBUTING.pt-BR.md">Português (Brasil)</a> · <a href="CONTRIBUTING.ru.md">Русский</a> · <a href="CONTRIBUTING.fr.md">Français</a> · <a href="CONTRIBUTING.ko.md">한국어</a></p>

[Questions and feedback](https://github.com/shibukawa-pc/Flutto/issues/new/choose) · [Security](SECURITY.md)

Reports are public. Remove personal data and real paths, including those in logs and screenshots.

Choose a Flutto issue form for bugs, suggestions, translations or usage questions. Report vulnerabilities privately. Discuss large changes in an issue first. Include the purpose, environment and checks in pull requests.

[Build Flutto](BUILD-FLUTTO.md) · [README](README.md)

## Development

```bash
cargo arke                     # run
cargo nextest run --workspace  # tests (GPUI UI tests run headless)
cargo lint                     # clippy with -D warnings
cargo fmt --all
```

Tests run with [cargo-nextest](https://nexte.st) (`cargo install cargo-nextest --locked`).
CI runs on pushes to `main` and on pull requests: fmt, [typos](https://github.com/crate-ci/typos)
(spelling), [cargo-shear](https://github.com/Boshen/cargo-shear) (unused dependencies), clippy,
tests and `cargo deny`. Run the same checks locally with `typos` and `cargo shear`
(`cargo install typos-cli cargo-shear --locked`).

Lints are set once in the workspace `Cargo.toml` (`clippy::pedantic` on, with a short list of
documented exceptions) and the rest of clippy's configuration in `clippy.toml` (std's locks are
disallowed in favor of `parking_lot`). `todo!`, `dbg!`, `println!`, `mod.rs` files and unsafe
blocks without a `// SAFETY:` comment or with more than one unsafe operation fail the build. A lint exception in code is `#[expect(..., reason = "...")]`,
not `#[allow]`, so one the code no longer needs is reported. Comments explain why, not what.

Commit messages follow [Conventional Commits](https://www.conventionalcommits.org):
`feat(search): add size filter`, `fix(dnd): keep selection after drop`. Keep the subject under
72 characters; use the body, if needed, for why. To check them locally, run
`git config core.hooksPath .githooks` once.

Keep file, shell and network I/O off the UI thread. Use the shared platform path helpers. Include translations for all supported languages and exercise the affected behavior.

## Adding a language

Flutto's languages are one list, `crates/lang/src/lib.rs`: each entry has the language's name in its
own words, the system locales that stand for it, whether its menus underline a letter of the words
or write the access key after them as `(C)`, and its plural forms. Everything else that used to
name the languages one by one (the setting, its list in Settings, the tests, the platform layer)
reads it. `cargo xtask i18n add` writes the entry, so a missing field is a decision to make, not a
compile error to find later:

```bash
cargo xtask i18n add vi --native "Tiếng Việt" --system vi --keys in-word --plural single \
    --files <a folder with Files' Strings/ folder> [--files-folder vi-VN] [--with zh-TW]
```

With `--files` it first takes, from a checkout of Files' `.resw` files that is already on this
disk (nothing is downloaded), their translation of every text whose English is word for word
the English source; their license is in `THIRD_PARTY_NOTICES.md`. It then writes `target/i18n-<code>.tsv`: the
other texts to translate, with the rules (variables, line breaks, access keys, full stops) and a
glossary of Files' words for our terms at its top. `cargo xtask i18n merge <code> <file>` takes the
translated file in, and writes nothing if a text has other `%{variables}` than the English one,
other line breaks, is empty, or an access key that isn't one letter. `cargo xtask i18n check` makes
the same checks over every language and over the places that list the languages and can't be made
from the list (the READMEs' language lines, `.typos.toml`, the changelogs' three languages, the
installer's); `cargo xtask i18n report` counts, per language, the texts from Files, the
translator's and those still missing. The app's access-key tests (`access_tests`) check that a
row's letter is in its word and that no two rows of a menu share one.
