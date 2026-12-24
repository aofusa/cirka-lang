# FEAT-1036: GitHub Actions の CI (`ci/**` ブランチ、Docker、ビルド 1 回・テスト分割)

- 状態: done
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P0
- 依存: FEAT-0004
- 設計: [10-testing.md](../../design/10-testing.md) §6

## 概要

`scripts/ci.sh` (ローカルの Docker での実行) は全体で 1 時間を超える。これを GitHub Actions で、Dockerfile のイメージの中で、ビルドを 1 回にして
テストを分割して動かす。ローカルの Docker での実行が基準で、CI は件数が一致すると確かめられるまで補助とする。公開リポジトリなので、権限・
アクション・シークレットの扱いを絞る。

## 作業内容

- [x] `.github/workflows/ci.yml`: `plan` / `image` / `build` / `test` (行列) / `report`
- [x] `scripts/ci.sh` に段階の引数 (`lint`、`env-checks`、`runtime`、`unit`、`test <バイナリ>` ほか。引数なしは今までどおり全部)
- [x] `scripts/test-counts.py`: ログからテストバイナリごとの件数とハーネスの `skipped` の行数を正規化して出す
- [x] `scripts/ci-plan.py`・`ci-docker.sh`・`ci-host.sh`・`ci-mtime.py`: モードの選択・イメージとコンテナ・ランナーの準備・更新時刻の復元
- [x] `docs/design/10-testing.md` §6 に GitHub の CI を書く
- [x] ブランチ `ci/**` に push して実行し、失敗を直す
- [x] ローカルのログと CI の件数が一致することを確かめる

## 受け入れ条件

- [x] **起動と権限**: ワークフローは `ci/**` ブランチへの `push` だけで動き、ほかのトリガーはない (main は変更も実行もしない)。トップレベルの `permissions: contents: read`、シークレットなし、リポジトリにもレジストリにも書き込まない。使うアクションは公式 (`actions/*`、`docker/*`) だけで、完全なコミット SHA に固定してバージョンをコメントに書く。`concurrency` を ref ごとに設定し、実行中の古いものを取り消す。
- [x] **イメージ**: 既存の Dockerfile からランナー上でイメージを作り、ランナーの uid・gid を USER_UID・USER_GID に渡してマウントしたチェックアウトを書けるようにする。イメージは Dockerfile のハッシュをキーにキャッシュして次回に使い回す。先にランナーのディスクを空ける。コンテナは compose.yaml と同じく `--security-opt seccomp=docker/seccomp.json`・スタック無制限・チェックアウトを `/work` に置いて動かす。TSan がランナーのカーネルで動かなければ、CI の中で `sudo sysctl vm.mmap_rnd_bits=28` してよい。
- [x] **ビルドは 1 回**: `build` ジョブがテストに要るものをすべてコンパイルする (ランタイム 3 種・`cargo test --workspace --no-run`・`--release -p cirka-runtime --lib --no-run`・テストが呼ぶ `achc` / `cirka`)。`target/` と cargo のレジストリをキャッシュし、テストのジョブは復元するだけで再コンパイルしない (`CARGO_INCREMENTAL=0`、全ファイルの更新時刻を最後のコミットの時刻に戻す。履歴はすべて取得する)。設計で再コンパイルしないことを確かめ、各テストのジョブで `scripts/ci.sh fresh` により確認する。
- [x] **テストのジョブ (同時に 6 つまで、`max-parallel` はレーンのブランチ `ci/lane-*` で 3、ほかで 6。`ci-parallel` で変えられる)**: `lint` (fmt・clippy)、`unit` (各クレートの単体テストとドキュメントテスト)、`runtime` (TSan・Vulkan・BLAS の確認と、`cirka-runtime` の単体テストを debug と最適化で)、統合テストの分割。ローカルで 39 分かかる 1 つのバイナリ (`tests/achc.rs`) と 19 分かかる `tests/cirkalang.rs` は、テスト関数の名前で、どのジョブも 25 分をあまり超えないように分ける。すべてのテスト関数がちょうど 1 つのジョブで動く (分割した最後のジョブが `--skip` で残り全部を動かす。`--list` との照合で、どのジョブにも入らないテストがあれば失敗にする)。統合テストのジョブは先頭で TSan・Vulkan・BLAS の確認を行い、ハーネスが黙ってスキップする構成を CI で許さない。各ジョブにタイムアウトを置く。
- [x] **スクリプト**: `scripts/ci.sh` は段階の引数を取り (`lint`、`env-checks`、`runtime`、`unit`、`test <バイナリ> [cargo の引数]` ほか)、引数なしは今までとまったく同じに全部を動かす。ログからテストバイナリごとの passed・failed・ignored・filtered とハーネスの `skipped` の行数を正規化して出す小さなスクリプト (`scripts/test-counts.py`) があり、CI はこれを `$GITHUB_STEP_SUMMARY` に書き、各ジョブのログと件数を 7 日間の成果物にする。ローカルのログに同じスクリプトを使って、ローカルと CI の件数が一致することを確かめられる。1 つのバイナリの分割を合わせると、ローカルの実行と同じバイナリごとの合計になる。
- [x] **モード** (push の先頭コミットのメッセージ。親が空のコミットを積む): `ci-mode: bless` は `CIRKA_BLESS=1`・`ACHC_BLESS=1` でテストを動かし、各ジョブの `git diff --binary` をパッチの成果物にする (期待出力はパッチを当てて更新する)。`ci-shards: a,b` は指定したテストのジョブだけ、`ci-filter: <引数>` は選んだジョブに追加の `cargo test` の引数を渡す (失敗した 1 つのテストの再実行用)。既定は全テストの実行。ワークフローの先頭に書く。
- [x] **文書**: `10-testing.md` §6 に GitHub の CI (起動・ジョブと分割・モード・キャッシュ・件数が一致するまでローカルの Docker が基準であること) を書く。本チケットを `tasks.md` に載せる。
- [x] ブランチ `ci/**` への push で全ジョブが成功する
- [x] ローカルの全テストのログと CI の `report` ジョブの件数が一致する (`scripts/test-counts.py` の出力が同じ)

## メモ

- ワークフローの設計: `plan` (コミットメッセージの制御行から行列を作る) → `image` (イメージのキャッシュ。ヒットならダウンロードもしない) → `build` (コンパイルして `target/` を保存) → `test` (行列) → `report` (合計・`--list` との照合)。
- 再コンパイルしない理由: cargo は更新時刻で再ビルドを決める。チェックアウトの直後は全ファイルが現在時刻で、復元した `target/` より新しいので、`scripts/ci-mtime.py` が各ファイルを最後のコミットの時刻に戻す。キャッシュを前のコミットから復元したときは、そのコミットからの差分のファイルだけを現在時刻にする (コミット時刻がキャッシュより古くても、変えたファイルを必ず再ビルドする)。テストのジョブには同じコミットの `target/` が渡るので、差分はない。cargo の絶対パスはコンテナ内の `/work` で一定。
- USER_GID にはランナーの uid を使う。ランナーのグループ (`docker` など) の ID がイメージに入る `ssl-cert` などと衝突すると `groupadd` が失敗する。チェックアウトの書き込みは所有者の uid だけで足りる。
- キャッシュはブランチごと・リポジトリ全体で 10 GB まで。
- 件数の照合 (切り替えの条件): 同じコミット dcfd889 をローカルの Docker (`scripts/ci.sh`) と CI (run 51000106986) で動かし、
  `scripts/test-counts.py` の 61 行 (テストバイナリごとの件数、ハーネスの 2154 件成功・0 失敗・15 スキップ、`skipped` の 15 行) が一致した。
  最初の照合 (d6a65b3) の差は dcfd889 で直した: CI が各クレートの統合テスト (`crates/*/tests`、`fmt_cli` の 11 件) を動かしていなかった。
  ランナーの Docker は nofile が 65536 で、記述子の上限を確かめるテストがスキップした (`--ulimit nofile=1024:524288` で compose.yaml と
  合わせた)。ローカルのログで cargo の stderr が行の途中に入った (コンテナの中で 2>&1 にまとめる)。`cirka-bigint` のドキュメント
  テストは `doctest = false` でも `--doc` では動く (除いた)。照合の後、検証は CI に移し、ローカルの Docker は性能の計測と CI でできない
  確認だけにした (2026-12-22)。
- レーン (b8d69fb): 並行する作業は `ci/lane-<名前>` に push する。`concurrency` は ref ごとなので、push が取り消すのは同じレーンの古い
  実行だけ。テストのジョブはレーンで同時に 3 つ (リポジトリの枠は全体で 6)。
- テストのジョブの再コンパイル (dd970ef): achc の build script がコミットを埋め込み、`.git/HEAD` と `.git/refs` を見るので、チェックアウトの
  たびにテストのジョブで achc と統合テストが再コンパイルされていた。キャッシュが同じコミットのとき、`ci-mtime.py` がそれらの時刻を HEAD の
  時刻にする。run 51018074833 (ci/lane-s) と 51018910273 (ci/lane-d) では、すべてのテストのジョブが「nothing is recompiled」。
- bless の実行では `lint` が `cargo fmt` で整形し、その差分をパッチで返す (8f05f9c)。
