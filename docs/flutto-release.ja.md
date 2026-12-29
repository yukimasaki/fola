# Flutto の非公開ビルドと更新

## 現在の状態

対象は Windows です。配布用ビルドは Labs を含みません。開発用の通常ビルドは従来どおり利用できます。手元のインストーラーを起動すると、既存の Flutto と同じアプリとして扱われます。本番利用中の PC でインストール試験を兼ねないでください。

- release.toml の配布先は `shibukawa-pc/Flutto` です。現在は `updates = true` です。開発版では更新先を埋め込みません。`updates = false` の間はビルドに更新先を埋め込みません。アプリは更新先に問い合わせません。旧環境変数 ARKE_RELEASES_REPO の指定は更新先として使いません。
- crates/app/src/flutto_keys.rs の KEYS に Flutto の本番公開鍵を登録しています。本家の更新署名を信用する設定はありません。
- tools/xtask/src/main.rs の PUBLICATION_ENABLED は false です。公開コマンドは、認証情報の読み出しや通信に進む前に停止します。
- GitHub の release ワークフローはタグの push で起動しません。手動実行時も公開ジョブは無効です。Nightly と VirusTotal への送信も停止しています。手動の GitHub ビルドを起動すると Actions の成果物がアップロードされるため、PC 内での検証には次の手順を使います。
- NAS 上の Gitea から GitHub へ送信する設定は追加していません。ソース内の本家への帰属表示や開発上の crate 名は残しています。

## ローカルでの作成

Windows の RC では `docs/flutto-rc.md` を配布ノートの本文に使います。ビルド時にバージョンと対応ソースのファイル名が付きます。候補版ごとに機能と制約を点検してください。正式版では引き続き `CHANGELOG.md` の該当バージョンを使います。

Rust と MSVC、Python 3.10 以上、cargo-about、Inno Setup 6.7.4 以降を使用します。配布ビルドは変更をすべてコミットしてから、旧版のない dist で実行します。コンパイル後にライセンス、依存一覧、個人パス、Labs の混入、ファイル一覧、対応ソースとチェックサムを自動検査します。PDB は target/private-symbols に保存します。再検査は `python tools/audit-isark-release.py 0.9.0` です。配布時はソース ZIP、チェックサム、LICENSE、NOTICE、第三者文書も同じリリースに添付します。次はこの作業環境の PowerShell 例です。リポジトリのルートで実行します。cargo xtask はビルド時に Cargo の依存を取得し、THIRD_PARTY_LICENSES.md を再生成します。

```powershell
$env:Path = "$(Resolve-Path target/flutto-release-tools/bin);$env:Path"
$env:ISCC = (Resolve-Path target/inno674/ISCC.exe).Path
$env:ARKE_REQUIRE_SETUP = '1'
cargo xtask build stable --arch x64
if ($LASTEXITCODE) { throw 'Packaging failed' }
$version = cargo xtask release-version stable
if ($LASTEXITCODE) { throw 'Version check failed' }
./tools/test-isark-release.ps1 -Version $version -Arch x64
```

新しい環境では cargo-about を用意し、ISCC を実際の ISCC.exe に合わせます。ARM64 は Rust の aarch64-pc-windows-msvc と Visual Studio の ARM64 向けツールが必要です。ビルドと検査の両方で arm64 を指定します。ホストの x64 アプリを包んだだけの ARM64 定義のコンパイルは ARM64 版の試験に含めません。

dist 内のバージョン付き exe とセットアップ、各 .sha256、PDB、更新ノート、ライセンス一覧を確認します。検査スクリプトはファイルを起動せず、製品名、バージョン、PE の対象 CPU、ハッシュ、開発用の特徴的な文字列、Windows 署名を確認します。Windowsの発行元署名は任意です。未署名で配布する場合は、発行元をWindowsで確認できないことをダウンロードページに明示します。ハッシュ単独では発行元を確認できません。

## 署名の分担

1. **Windows の発行元署名（Authenticode、任意）**

   現在の実装は Windows SDK の SignTool と CurrentUser の My ストアを利用します。FLUTTO_CERT_SHA1 は証明書の拇印で、署名のダイジェストは SHA-256 です。FLUTTO_SIGNTOOL は signtool.exe の絶対パス、FLUTTO_TIMESTAMP_URL は利用する認証局の HTTPS タイムスタンプ URL を指定します。FLUTTO_REQUIRE_SIGNING=1 を設定すると証明書の未指定時にビルドが止まります。

   アプリ本体を署名、検証してから Inno Setup へ渡します。Inno Setup の SignTool と SignedUninstaller でセットアップとアンインストーラーを処理します。署名後にハッシュを作成します。検査時には -RequireSignature を指定し、署名の有効性、証明書の拇印、タイムスタンプを照合します。クラウド署名サービス専用の接続はまだありません。
2. **Flutto の更新署名（Minisign、必須）**

   更新先はFlutto 専用 GitHub Releases です。非公開期間中は未認証のアプリから更新を取得できません。インストール版はセットアップ、単体版は exe を取得します。x64 と ARM64、安定版とプレリリースを区別し、ダウンロードした内容、ファイル名、バージョンを検証します。保存済み更新の再利用時も検証します。更新ノートと翻訳版の変更履歴にも署名を要求します。

   専用の公開鍵だけを KEYS に登録します。秘密鍵はリポジトリ、アプリ、配布フォルダには入れません。署名時にだけ FLUTTO_MINISIGN_SECRET_KEY を渡す設計です。cargo xtask sign-check は鍵の対応だけを確認し、配布しません。鍵を交代するときは先に旧鍵と新鍵を両方認識する版を用意します。

## ローカルでの署名検査

`cargo test --locked -p xtask` と `cargo test --locked -p arke-app --lib update_sig::tests` で、使い捨ての鍵による署名と検証を行います。テスト鍵はメモリ内だけで使用します。テストに本番の秘密鍵や GitHub の認証情報は不要です。

## 公開リポジトリと窓口の確認

- 公開先の候補は [shibukawa-pc/Flutto](https://github.com/shibukawa-pc/Flutto) です。開発用リポジトリの履歴、ブランチ、タグは一括転送せず、公開を承認したコミットのファイル一覧と内容を確認します。LICENSE、NOTICE、第三者ライセンス、ビルドに必要なファイルを維持します。
- 公開前に Issues と脆弱性の非公開報告を有効にします。利用者権限で [4種類のフォーム](https://github.com/shibukawa-pc/Flutto/issues/new/choose) と [非公開窓口](../SECURITY.md) が開けることを確認します。実データは送信しません。非公開報告が使えない場合は別の非公開窓口を決めてから案内を更新します。
- 公開候補版から不具合と提案のフォームを開き、入力済みの内容と遷移先を確認します。Arke 用の自動応答・支援先設定は .github/disabled に隔離しています。

## 公開前に残る検証

- GitHub の公開先と管理権限を確認し、専用の本番鍵を作成します。秘密鍵の別保管と復元を確認し、公開鍵のみを KEYS に登録します。対象環境で `cargo xtask sign-check` が成功したら `updates = true` に切り替えます。更新の有効化だけでは公開停止は解除されません。初回の公開版には更新先と公開鍵を組み込んでください。今回の非公開ビルドは公開版を自動取得しません。
- 発行元署名を使う場合は実際の証明書で署名し、本体、セットアップ、インストール後のアンインストーラーを確認します。補助実行ファイルについても、実際に展開されるものを洗い出し、署名の対象を確認します。SmartScreen の警告は署名だけでなくファイルや発行元の評価にも左右されます。
- この段階のワークフローには実運用の証明書や署名サービスを設定していません。署名済み成果物を作成する環境を限定し、公開先とリリースノートを再確認します。配布ツールの公開停止とワークフローの公開停止は明示的な公開判断まで維持します。
- 隔離した Windows 環境で初回導入、上書き更新、署名エラー、更新中断、起動失敗時の復旧、設定の維持、削除までを試験します。ARM64 は対応する実バイナリでも確認します。

参考資料は [Microsoft の SmartScreen 解説](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation)、[SignTool](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool)、[Inno Setup の SignTool](https://jrsoftware.org/ishelp/topic_setup_signtool.htm) です。
