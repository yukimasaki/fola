# ADR-0001: 上流（Flutto）の取り込み方式・ライセンス遵守・ブランディング方針

- ステータス: 提案中（Proposed）
- 日付: 2026-12-29

## 背景

[Flutto](https://github.com/shibukawa-pc/Flutto)（原作：[Arke](https://github.com/Koimsurai/Arke)）をベースに、個人向けの Windows x64 ファイルマネージャをパブリックリポジトリ `yukimasaki/fola` で継続的に改変・公開したい。

上流の制約と配布形態は以下の通り。

1. ライセンスは `AGPL-3.0-only` であり、`NOTICE` に原作 Arke の第7条追加条項（帰属表示、改変版であることの明示、`Koimsurai` の宣伝利用禁止、`Arke` の名称・ロゴ使用禁止）が含まれている。
2. `shibukawa-pc/Flutto` の Git リポジトリには本体のソースコードが含まれておらず、リリース資産の `flutto-<version>-source.zip` でのみソースが配布されている（`.sha256`、`.minisig`、`flutto.pub` が同梱）。
3. 通常の GitHub Fork や `git pull upstream main` では本体ソースの更新を追従できない。
4. リリース ZIP の `third_party/` には、パッチ済みの GPUI（Apache-2.0）と改変済みの `nucleo-matcher`（MPL-2.0）が含まれている。
5. 上流の Minisign 秘密鍵は公開されていないため、改変版ではアプリ内自動更新の署名検証をそのまま流用できない。

## 決定

### 1. 製品名とブランディング

- 製品名・リポジトリ名を **FOLA**（**F**OLA **O**rganizes **L**ocal **A**ssets、再帰的頭字語）とする。
- デザイン・アイコン・UI のブランドイメージは、上流の Flutto / Arke と混同されないよう独自の統一感あるものへ段階的に差し替える。
- 製品名やロゴに `Arke` の名前・ロゴを使用しない（「based on Flutto / Arke」のような事実の説明は残す）。

### 2. ライセンス・帰属表示の維持

- 本リポジトリのライセンスは `AGPL-3.0-only` を維持する。
- 初回ソース取り込み時に `LICENSE`・`NOTICE`・`THIRD_PARTY_NOTICES.md`・`THIRD_PARTY_LICENSES.md` を保持する。
- 原作 Arke の著作権表示（`Copyright (C) 2026 Koimsurai`）をソースコードおよび UI の法的表示に残す。
- 改変版であることと変更日を `NOTICE` と README に明記する（AGPL 第5条）。
- `third_party/` 配下の依存ライブラリ（GPUI / `nucleo-matcher`）について、それぞれのライセンス条件（Apache-2.0 / MPL-2.0）を維持する。
- アプリ内自動更新は既定で無効のまま運用する。

### 3. 上流ソースの取り込み方式（ベンダーブランチ）

- `upstream` ブランチを Flutto の `flutto-<version>-source.zip` の無改変スナップショット専用ブランチとして運用する。独自の改変は `upstream` ブランチにコミットしない。
- 新リリースを取り込む際は、`.git` を除く既存ファイルをすべて削除してから ZIP を展開し、コミットして `upstream/v<version>` タグを打つ。これにより上流で削除されたファイルが残り続けないようにする。
- 独自の改変を積む `main` ブランチへは、`upstream` → `main` の Pull Request で取り込み、Git の 3-way merge を活用する。

### 4. 自動取り込み CI（後続タスク）

- GitHub Actions（`ubuntu-latest`）に定期実行（`schedule`）と手動実行（`workflow_dispatch`）のワークフローを追加する。
- 処理の流れ:
  1. `shibukawa-pc/Flutto` の最新リリースを取得し、`upstream/v<version>` タグが既存なら終了する。
  2. `flutto-<version>-source.zip` と `.sha256`（必要に応じて `.minisig` と `flutto.pub`）をダウンロードし、整合性・署名を検証する。
  3. `upstream` ブランチを差し替えてコミット・タグ付け・push する。
  4. `upstream` → `main` の Pull Request を自動作成する。自動マージは行わず、コンフリクトの有無を確認してから人間がマージする。
- Windows ビルド確認が必要な場合は、別ジョブまたは別ワークフローで `windows-latest` を使用する。

## 検討した代替案

- **GitHub Fork のまま `Sync fork` する案**: `shibukawa-pc/Flutto` の Git 履歴に本体ソースコードが含まれていないため却下。
- **原作 `Koimsurai/Arke` のみを直接追従する案**: Flutto で追加された機能（多段タブ、ホバープレビュー、転送フィードバック等）を維持したいため、主たる上流は `shibukawa-pc/Flutto` とする。必要に応じて個別の修正を参照することは妨げない。

## 影響・トレードオフ

- リリースごとの個別コミット履歴は ZIP から復元できないが、`upstream/v<version>` タグ単位での差分確認と 3-way merge による追従が可能になる。
- パブリックリポジトリでソースコードを常時公開する構成になるため、`AGPL-3.0-only` の対応するソースコード提供義務を満たしやすい。
- 公開リポジトリのため、コミット・ドキュメント・PR・Issue に個人情報やローカル環境の情報を混入させない運用（公開前検査 hook）を継続する。
