# Isark localization

When adding or changing visible text in Isark, complete all 15 translations in the same change.

- Use `crates/app/locales/*.yml` and `t!` for the UI. Keep one translation per line, preserve substitutions, and avoid copying English as a temporary translation. Include tooltips, errors, accessibility labels and confirmation dialogs.
- Profile helper strings belong in `profiles.yml` under `profile.*`. Use `Program.T` in C#. The Cargo build embeds them in the helper. Preserve `#p` for a profile name and `#n` for a count.
- Add installer strings to every language in `installer/arke.iss`. Use localized Inno Setup messages where possible. Preserve `[name]` and download filenames. The repository carries Chinese and Vietnamese language files for the pinned Inno Setup 6.7.4.
- Run `python tools/check-isark-i18n.py` and `cargo xtask i18n check`. Only add reviewed, genuinely identical spellings to `SHARED`. The checker detects common literal labels, so review dynamically composed text and layout separately.
- When changing the profile helper, run `cargo check -p arke-app` before `tools/test-isark-profiles.ps1`. When changing setup messages, compile both x64 and arm64 installer definitions with ISCC and review warnings.

## Isark plugin caches

Use a static \`crate::plugins::cache::Cache<T>::new("Isark <unique label>")\` for
rebuildable data. It joins last-window and low-memory cleanup on first use.
For owner-specific caches register an Arc of \`Local<T>\` with \`Instances\` and
\`Local::discard\`. Take \`generation()\` before starting slow work and only write
through \`publish(generation)\` on completion. Never hold a guard across I/O or
await. Keep unsaved edits, active operations and durable data outside caches.
Test eviction, stale replies and reloading without restarting the app.
