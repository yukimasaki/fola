# FOLA

**F**OLA **O**rganizes **L**ocal **A**ssets

[Flutto](https://github.com/shibukawa-pc/Flutto)（原作：[Arke](https://github.com/Koimsurai/Arke)）をベースにした、Windows x64 向けファイルマネージャの改変プロジェクトです。

> **Status**: 初期設計フェーズ（上流取り込み・ブランディングの ADR 整備中）

## 名前の由来

**F**OLA **O**rganizes **L**ocal **A**ssets（再帰的頭字語）。ローカルのファイル・画像・アーカイブを軽快に整理するためのツールであることを表しています。

## 上流との関係

- ベースとなる上流リポジトリは `shibukawa-pc/Flutto` です。
- Flutto の Git リポジトリには本体のソースコードが含まれておらず、各リリースの `flutto-<version>-source.zip` で配布されています。
- 本リポジトリでは、`upstream` ブランチに上流のリリース ZIP のスナップショットを取り込み、Pull Request 経由で `main` ブランチへマージして追従する方針です。

## ライセンスと帰属

- 本プロジェクトは **GNU Affero General Public License v3.0 only (`AGPL-3.0-only`)** の下で配布されます。全文は [LICENSE](LICENSE) を参照してください。
- 原作 Arke の著作権表示：`Copyright (C) 2026 Koimsurai`
- 上流ソースコードの初回取り込み後は、`NOTICE`・`THIRD_PARTY_NOTICES.md`・`THIRD_PARTY_LICENSES.md` をそのまま保持します。
- 改変版は独自の名前・アイコン・ブランドで公開し、製品名やロゴに `Arke` の名前・ロゴは使用しません（`NOTICE` の AGPL 第7条追加条項）。
- ビルド済みのローカル改変版には発行元署名・Minisign 秘密鍵が含まれないため、アプリ内自動更新は無効にしたまま運用します。

## 構成

| パス | 役割 |
| --- | --- |
| `docs/adr/` | 設計・運用方針の意思決定記録（ADR）。[ADR-0001](docs/adr/0001-upstream-and-branding.md)・[ADR-0002](docs/adr/0002-plugin-architecture.md)・[ADR-0004](docs/adr/0004-flexible-layout-model.md) |
| `LICENSE` | AGPL-3.0-only ライセンス本文 |
| `AGENTS.md` | 本リポジトリで開発する人・AI エージェント向けの規約 |
