# Flutto 評価ストレージの比較

Windows x64 用の独立した Rust 計測ツールです。アプリ、ユーザープロファイル、NAS にはアクセスしません。C ドライブ上の一時ディレクトリで、同名のファイル、拡張子のない項目、日本語を含むローカル・ドライブ割り当て・UNC 形式の文字列を使います。SQLite は Windows の winsqlite3.dll を利用します。SQL はこのツール内の固定書式向けです。実データの入力や本体への流用には対応しません。

## 再計測

リポジトリ直下の PowerShell で実行します。アプリ本体はビルドされません。

```powershell
cargo build --offline --locked --release --manifest-path tools/bench-ratings/Cargo.toml --target-dir target/bench-ratings
python tools/bench-ratings/run.py
python tools/bench-ratings/run.py 10
python tools/bench-ratings/run.py 1
# 各回の先頭に表示される出力先を指定
python tools/bench-ratings/summary.py target/bench-ratings/rating-YYYYMMDD-HHMMSS
```

- 各条件3回、順番を固定シードで混ぜ、毎回新しいプロセス・DBのコピーを使用。OS のキャッシュは消去しません。結果は results.jsonl、sizes.jsonl、summary.csv に保存します。
- 標準は1フォルダ1,000件、全体1,000～100,000件。引数10と1では全体50,000件の分散配置を測定します。
- json は 593c7f7e の Labs と同じ PathBuf の BTreeMap、Arc の複製、全件シリアライズ、同期、ファイル置換、サイズ再計算を再現。評価以外のレコードは空です。8 MiB 超の入力は現行の上限に従い除外します。
- normal はディレクトリ文字列と名前の複合主キー、small は同じ構成でキャッシュ設定を 2,048 KiB から 256 KiB に変更。compact は 256 KiB でディレクトリを別表で管理し、整数IDと名前を主キーにします。全方式で SQLite は WAL、synchronous=FULL、mmap 無効、星の索引あり。キャッシュ設定はプロセスのメモリ上限を意味しません。
- 個別保存または10件一括保存で新規20件、変更20件、解除20件を順番に実行。再オープンして60件すべてを照合。compact では登録済みの親フォルダを使用。新規親の作成コストは含みません。

## CSV の読み方

時間は ms、容量とメモリは MiB。各試行の代表値の中央値を掲載。save_p50 と save_p95 は3試行分を合わせたトランザクション単位の値です。

- open はデータストアの初期化。folder は対象フォルダの評価をマップに展開。lookup と sort は展開後の共通マップを使う1万件の照合とインデックスの安定ソート。各20回。実際の一覧描画やファイル情報の複製は含みません。
- first256 と search は星4以上を先頭256件または全件、パスとして取得する時間。各5回。並び順は指定しません。ファイル実在確認、ネットワーク、表示処理は含みません。
- save60 は60操作の保存時間合計。write_MiB は保存中のプロセス書き込み要求量。終了時のチェックポイントや物理ディスク書き込み量は含みません。close は接続終了、file_MiB は終了後の本体ファイル、wal_MiB は終了直前の WAL サイズです。
- private は Windows PrivateUsage、ws はワーキングセット。初期化直前からの増分です。loaded は初期化後、viewed は一覧テスト後、paged は256件取得後、idle は全件取得・保存から250ms後の接続維持中です。peak はプロセス開始から保存後までの PeakPagefileUsage または PeakWorkingSetSize から初期化前の現在値を引いた概算で、起動時の一時使用を含む場合があります。プロセス共通の DLL 読み込みや Flutto の画面表示コストは評価できません。

## 付属の測定結果

measurements.csv は Ryzen 9 5900X、Windows、winsqlite3.dll 3.53.4、Rust 1.100.0、ローカル C ドライブでの実測。per_dir はフォルダごとの登録件数です。38条件を各3回、計114プロセスで測定しました。

5万件・各フォルダ1,000件では、json / small / compact の個別保存はそれぞれ 28.74 / 0.34 / 0.35 ms、処理後のプライベートメモリ増分は 18.03 / 0.68 / 1.00 MiB でした。compact は親フォルダの重複が多ければ小さくなりますが、各フォルダ1件では5万件の保存容量が small の10.64 MiB から11.64 MiB に増え、星4以上の全件取得も6.70 ms から13.92 ms に増えました。10万件の合成JSONは10,763,247バイトで上限超過です。

この計測は保存と検索の試作比較です。実際のアプリでのメモリ増加量、画面応答、同時更新、障害復旧、NASの通信性能は別途検証が必要です。


## 独自追記と単一テーブルSQLiteの追加比較

同じビルド手順の後、以下を実行。run.py の各出力に対し上記の summary.py を使います。append-results.csv は先頭に per_dir を付けて連結した30条件×3回の結果です。fault-results.jsonl は faults.py の結果です。

```powershell
python tools/bench-ratings/run.py 1000 --logs
python tools/bench-ratings/run.py 10 --logs
python tools/bench-ratings/run.py 1 --logs
python tools/bench-ratings/faults.py
```

text はタブ区切りUTF-8行、bin は長さ付きUTF-8で同一フレーム内の直前と同じ親パスを省略します。初期データと整理時は128件単位。両者は1トランザクションを長さとCRC32付きフレームにして同期後に反映し、起動時に全件を親パスと名前の二段の BTreeMap に復元します。0は削除です。メモリ差はこの索引構造に依存します。small は前回と同じ256 KiB設定の SQLite 単一表です。入力のSQL文は合成データ専用で、本番ではバインドとエラー処理が必要です。

### 障害試験と負荷試験

専用一時フォルダに毎回5万件を複製し、先行1件を確定後、指定点で待機する計測専用子プロセスのみを親から強制終了します。各方式・各条件を3回実行し、復旧できた場合は5万件の値と追加書き込み後の再読込を照合。SQLiteでは integrity_check も確認します。

- partial は追記フレームの半分だけ同期した時点、SQLite は大量更新トランザクションのコミット前。どちらも先行確定分を維持。
- committed は10件一括保存完了直後。全件復元。
- maintenance は別ファイルへの整理途中または VACUUM 進行中の終了。既存値を維持。VACUUM は比較のための全体再構築で、日常的な更新ごとには不要です。
- truncate と flip は上記 committed 終了後に独自ログまたはSQLite WALの最終1バイトを削除または1ビット反転。いずれも最後の10件は復元されません。独自方式は不完全な末尾を切り詰め、完全長のCRC不一致では読込を拒否。SQLiteは直前の有効なコミットまで復元しました。実際の電源断、DB本体の破損や中間位置の破損まで保証するものではありません。
- stress は10件ずつ1,000回、既存1,000件に計1万回の変更を加え、再整理と再起動後に1,000件を照合。total は変更生成を含み、接続終了や再整理を含みません。

各方式の実装は単一ライターの比較用です。独自形式は破損時のユーザー向け復旧、並行書込制御、バージョン移行、未使用スナップショットの掃除、任意のWindowsパスへの対応が未実装です。SQLiteも移行・バックアップ、ビジー時の再試行、Windowsのパス同一性の扱いが必要です。計測の時間はms、stressのbytesとafterはバイトです。
