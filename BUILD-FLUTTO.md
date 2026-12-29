# Build Flutto for Windows

The source archive contains the code and packaging scripts for the matching release, including the C# profile helper, local Cargo patches and artwork. It contains no private signing material. See [NOTICE](NOTICE), [LICENSE](LICENSE), [the third-party notices](THIRD_PARTY_NOTICES.md) and [dependency licenses](THIRD_PARTY_LICENSES.md).

## Build the application from the ZIP

Extract the source to a short path. Use Windows x64 with the Rust MSVC toolchain, Visual Studio C++ Build Tools, Windows SDK, .NET Framework 4.x and Python 3.10 or newer. Run PowerShell from the extracted directory. The first build downloads Cargo dependencies.

```powershell
rustup target add x86_64-pc-windows-msvc
cargo build --release --locked --target x86_64-pc-windows-msvc -p arke-app --bin flutto
```

The result is `target/x86_64-pc-windows-msvc/release/flutto.exe`. Labs is disabled by default. A local rebuild has no publisher signature. For ARM64, install the ARM64 C++ tools and substitute `aarch64-pc-windows-msvc`.

## Package a release from Git

Use a clean checkout of the release commit with cargo-about and Inno Setup 6.7.4 installed. Set ISCC to the path of ISCC.exe. Run `cargo xtask build stable --arch x64`. The packager regenerates the license inventory, remaps build paths, stores private symbols in target/private-symbols and audits dist against the commit. Keep dist free of older releases. The audit requires an installer for each architecture. Run `python tools/audit-isark-release.py <version>` to verify the output again.

The Flutto source ZIP and checksum belong alongside the binaries, LICENSE, NOTICE and both third-party documents. In the app, the source link opens the matching archive when a release repository is configured. Offline builds show the archive name and license terms. The intended GitHub repository is recorded in release.toml. Keep updates disabled until production Minisign public keys are pinned. Update signing is mandatory. Windows Authenticode is optional unless FLUTTO_REQUIRE_SIGNING is set. Do not distribute private keys.

## App icon

The checked-in assets require no extra tools for ordinary builds. The editable
reference for the current mark is `crates/app/assets/brand/flutto/Flutto.svg`.
Export the chosen artwork as a square transparent `master.png` in that folder.
For art tuned to specific pixel sizes add `overrides/16.png`, `overrides/20.png`
and so on. Unspecified sizes use the master. The Windows ICO includes 16, 20,
24, 32, 40, 48, 64, 80, 96, 128 and 256 px. The app also embeds the 32 and 96 px
frames. The installer accepts optional full-frame overrides such as
`overrides/wizard-small-100.png` at 55×55 or `overrides/wizard-100.png` at
164×314. See `tools/flutto-icons.py` for the 125–200% variants.

Run `python tools/flutto-icons.py` with ImageMagick 7, then
`python tools/flutto-icons.py --check`. Commit the updated ICO, PNG and BMP
assets with the artwork. The About screen renders the product name as text.

## Flutto versioning

The workspace version is the prepared stable release. Only notes under
`.flutto-changeset/` affect the next version and pending in-app notes.
Keep upstream Arke notes in .changeset/ for reference. Record the selected
upstream commit IDs in the Git commit when backporting a change.

Run cargo xtask release-version stable or cargo xtask release-version rc
to preview the number without publishing. With no pending notes the RC tests
the prepared stable version. With notes it previews the next bump. After
review, cargo xtask version consumes the Flutto notes. Refresh Cargo.lock
and review the diff before committing. Private Labs builds use the upcoming
patch number and a separate monotonic dev counter. No version command
creates a release tag.

Private development tags use flutto-v (for example flutto-v0.9.0-rc.1).
The separate GitHub release repository uses v0.9.0-rc.1 and v0.9.0.
Legacy [Isark and Arke notes](docs/legacy-CHANGELOG.md) are archived separately
because both projects have used the same version numbers.
