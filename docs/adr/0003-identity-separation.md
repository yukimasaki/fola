# ADR-0003: Flutto との実行時識別子の分離（Issue #25・1 PR 目）

- ステータス: 採用（Accepted）
- 日付: 2026-12-29

## 背景

PR #22 で `fola.exe`・UI 表示・シングルインスタンス用パイプ接頭辞は FOLA 化したが、設定・データ保存先、ウィンドウクラス名、プロファイル補助ツールの Mutex、COM クラス、インデックスサービス、AutoPlay ハンドラ、ショートカット名、AppUserModelID は Flutto と同一の値のままだった。同一 PC で `fola.exe` と `flutto.exe` を同時起動・併用すると、設定の上書きやレジストリ・サービスの取り合いが起きる。

`upstream` ブランチは Flutto の無改変スナップショットであり、`main` への取り込みは 3-way merge で行う（`ADR-0001`）。したがって上流のファイル構造を崩さず、衝突面を小さく保つ必要がある。

## 決定

### 1. 識別子の集約と値

`crates/core/src/identity.rs` を単一の定義元とし、次の値へ差し替える。Cargo クレート名と `settings.json` のキーは上流互換を維持する。

| 定数 | 値 |
|---|---|
| `PRODUCT_NAME` | `FOLA`（維持） |
| `NAME` / `STEM` / `EXE` | `FOLA` / `fola` / `fola.exe` |
| `APP_ID` | `FOLA.FileManager` |
| `WINDOW_CLASS` | `FolaWindow` |
| `INDEX_SERVICE` / `INDEX_EXE` / `INDEX_PIPE` | `FolaIndex` / `fola-indexd.exe` / `\\.\pipe\fola-indexd` |
| `LOG` | `fola.log` |
| `FOLDER_CLASS` | `{BE3DEED0-FD64-434B-A3A1-408666EFED13}`（新規 UUID v4） |
| `DEVICE_CLASS` | `{BE4752B0-FB2D-44D7-991B-FD93EADFAED4}`（新規 UUID v4） |

`paths::APP_DIR` は `identity::NAME` を参照するため、roaming / local / cache / temp の各フォルダとログ・プロファイルツリーが自動的に `%APPDATA%\FOLA` / `%LOCALAPPDATA%\FOLA` へ移る。

### 2. 定数化されていない文字列

定数を経由しない箇所のみ、行の形を保ったまま値を揃える。

- GPUI Windows のウィンドウクラス：`third_party/patches/gpui-pre-windows/8002-isark-window-classes.patch` の 2 行（`FolaWindow` / `FolaWindow.Popup`）とベンダーコピー `third_party/gpui-pre-windows/src/window.rs`。上流由来の `0015` 等は変更しない。
- C# プロファイル補助ツール：`Local\FOLA.*` Mutex、ゲスト用 `%LOCALAPPDATA%\FOLA\Profiles\guest` と `.fola-guest`、補助 exe 名 `FOLA.Profiles-*.exe`、ショートカット既定名 `FOLA - ...`。
- 自身の exe 判定と残設定判定：`is_arke_exe`、`running_copies`、`machine::MARK`、AutoPlay の `FOLA.DriveAutoPlay` / `FOLA.PhoneAutoPlay` / `Software\FOLA\DeviceAutoPlay`、ショートカット `FOLA.lnk`、`%TEMP%\FOLA drops`、`fola.old.log`、診断マスク語。
- ビルド時のロケール置換は `crates/app/build.rs` で `"Arke"` → `"FOLA"` とする（ロケール YAML 自体は変更しない）。

### 3. 対象外（2 PR 目以降）

- `installer/arke.iss`（Inno Setup `AppId`、インストール先、`AppUserModelID`、HKLM COM 登録、15 言語メッセージ）
- `WM_COPYDATA` の `COPYDATA_ID`（上流の連携仕様との互換維持）
- リリース／更新アセット名、ロケールの残存旧ブランド表示、ドキュメント類

## 上流追従への影響

`identity.rs` は定数だけの小さなファイルで、変更は値の 1 行置換に留まる。GPUI のクラス名変更は Flutto が `0015` から切り出した `8002` パッチに閉じており、`cargo xtask gpui-patches apply` の 3-way 適用と `check` で整合性を検証できる。C#・Rust のその他の変更も既存行の値差し替えであり、上流の制御構造は変えない。

## 影響・トレードオフ

- 新規 GUID により、FOLA のフォルダ連携と AutoPlay は Flutto の HKLM／HKCU 登録を上書きしない。逆に、両方で統合を有効にしたときは「最後に有効化した側」がシェルのフォルダ起動を担当する（`docs/flutto-coexistence-0.14.1.ja.md` の Arke／Flutto 間と同じ挙動）。
- `is_arke_exe` は `fola*` のみを自アプリとみなすため、Flutto の登録値は「他アプリの値」として扱う。アンインストール時の `put_back` が消えた他アプリのコマンドを復元し得る既存の弱点は引き続き検証対象である。
- 1 PR 目ではインストーラを変更しないため、「インストール済み Flutto とインストール済み FOLA」の併用は 2 PR 目の完了条件とする。
