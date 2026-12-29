# Flutto Filer

[Overview](../README.md) · [日本語](../README.ja.md) · [Build](../BUILD-FLUTTO.md) · [Changes](../CHANGELOG.md)

[Tab design notes](flutto-tabs.md) · [プロファイル](flutto-profiles.ja.md) · [共有コードの開発資料](flutto-share-code.ja.md) · [ファイル選択](flutto-file-picker.ja.md)

[Questions and feedback](https://github.com/shibukawa-pc/Flutto/issues/new/choose) · [Security](../SECURITY.md) · [Contributing](../CONTRIBUTING.md)

## Arke reference

The following material describes upstream Arke. Features, defaults and support policies may differ in Flutto.

## Using Arke

| Page | What it covers |
| --- | --- |
| [Questions and known limitations](faq.md) ([简体中文](faq.zh-CN.md)) | Things that work differently than you might expect, and what to do about them |
| [Features](features.md) | Everything Arke does, area by area |
| [Keyboard guide](keyboard.md) | Every default shortcut, written to be read with a screen reader |
| [Search syntax](search.md) | Filters you can type in the search box (`ext:`, `size:`, `dm:` and more) |
| [What Arke changes on your system](system-changes.md) | Every file and registry key Arke writes, and how each is undone |
| [What Arke won't do](what-arke-wont-do.md) | Requests that are settled, why, and what to use instead |
| [The NTFS change journal](change-journal.md) | How whole-computer search keeps up with changes, and when it can't |
| [Integration API](integration.md) | How launchers and scripts read what Arke shows and ask it to open folders |

## Working on Arke

| Page | What it covers |
| --- | --- |
| [Architecture](architecture.md) | How the crates are split and the rules that keep them apart |
| [Design rules](design.md) | Colors, sizes, motion, focus and wording, as the code has them |
| [Welcome page presets](onboarding-presets.md) | What each "Where are you coming from?" choice sets, and where that comes from |
| [Benchmarks](benchmarks.md) | How the README's performance numbers were measured |
