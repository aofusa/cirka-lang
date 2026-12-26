# FEAT-0318: ブートストラップ (`bootstrap/build.sh`)・Stage 2 と Stage 3 の固定点・Stage 0 と Stage 1 の性能比較 (Phase 3A-3)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0317
- 設計: [17-selfhost.md](../../design/17-selfhost.md) §10 (ADR-349〜352)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3A の 5 番目 (Wave 3)。`bootstrap/build.sh` で Stage 0 → Stage 1 → Stage 2 → Stage 3 を作り、Stage 2 と Stage 3 の生成する LLVM IR (またはバイナリ) が完全に一致すること (固定点) を CI で確かめる。
Stage 0 と Stage 1 のコンパイル時間と、`bench/` の代表の題材の実行時間を計測して記録する。

## 作業内容

- [x] `bootstrap/build.sh`: 各段のビルドと固定点の比較
- [x] 共通のテストを Stage 0 と Stage 1 で回し、出力・終了コード・リーク 0 が一致することを確かめる
- [x] CI のジョブ (または既存のシャード) での実行
- [x] Stage 0 / Stage 1 のコンパイル時間と生成コードの実行時間の計測 (スクリプトと CI の制御行はできた。CI での実行が残る)

## 受け入れ条件

- [x] CI で Stage 2 と Stage 3 の出力が完全に一致する
- [x] 計測の結果をこのチケットに記録する
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

### 作ったもの

- `bootstrap/build.sh` (ADR-349、17-selfhost.md §10.2): Stage 0 → Stage 1 (`CIRKA_STAGE1_OPT`、既定 `-O2`) → Stage 2 → Stage 3 → Stage 3 の
  `emit-ll`。固定点は、Stage 2 と Stage 3 の出す IR (`ir/stage2.ll`・`ir/stage3.ll`) と、実行ファイル `stage2/cirkas`・`stage3/cirkas` の
  バイト単位の一致。Stage 1 の IR (`ir/stage1.ll`) の一致も求める。違えば最初に違う行かバイトを出して終了コード 1。
  - 各段は自分のディレクトリで相対の `-o cirkas` でビルドする。clang は IR のファイルの名前 (`source_filename` がないので入力のパス) を実行ファイルの
    記号表に書くので、`stage2/cirkas.ll` と `stage3/cirkas.ll` を絶対パスで渡すと、同じ IR からでも実行ファイルが違ってしまう。
  - 新しい変数 (`CIRKA_STAGE0`・`CIRKA_STAGE1_OPT`・`CIRKA_BOOTSTRAP_STAGE1`・`CIRKA_BOOTSTRAP_OUT`、計測の `CIRKA_MEASURE_*`) は `.env.sample` に書いた。
- `tests/selfhost.rs`:
  - `bootstrap_reaches_a_fixed_point` (ADR-350): テストの Stage 0・共有の Stage 1・ランタイム・clang で `bootstrap/build.sh` を動かし、終了コード 0 と
    要約の `result: fixed point` を求め、Stage 2 で共通のテストを動かす。段ごとの時間をテストの出力に書く。30 分で打ち切る。
    FEAT-0317 の `stage1_compiles_the_selfhost` はこれに畳んだ (段を 2 回ビルドしない)。
  - `stage1_runs_the_common_tests` (ADR-352): Stage 1 の出力を期待する出力と比べたうえで、Stage 0 のネイティブのビルド (`cirka run --runtime=debug`、
    リーク 0、テストごとの `--build-dir`) の標準出力・終了コードが Stage 1 と同じことを求める。
  - 共有の Stage 1 (`build_selfhost`) は `CIRKA_STAGE1_OPT` (既定 `-O2`) でビルドする。BUG-0255 の第 4 回の修正が CI で確かめられなければ、
    `CIRKA_STAGE1_OPT=-O0` で戻せる。
- 計測の題材を共通のテストに足した (`selfhost/tests/run/bench_trees`・`bench_loop`・`bench_strings`)。引数で大きさを決め、共通のテストでは小さい引数で
  どの段でも動く。期待する出力は Python で同じ計算をして書いた。
- `bootstrap/measure.sh` と CI の制御行 `ci-bootstrap-measure: 1` (ADR-351、17-selfhost.md §10.3、10-testing.md §6.4)。

### 計測の方法を CI のジョブ `bench` の制御行にした理由

- 計測にはリリースビルドの Stage 0 と hyperfine が要る。テストのジョブのビルドはデバッグで、そこに足すとリリースビルドと計測の時間 (1 時間ほど) が
  どの実行にもかかる。
- `bench` のジョブは、イメージ・リリースビルド (`bench-compare.sh` がこの木の `target/release/cirka` を作る)・hyperfine をすでに持つ。制御行 1 つと
  手順 1 つで足せ、`ci-bench` と同じ規則 (bless なし・`ci-cross` と並べない・`ci-shards` の扱い・テストの並列を 1 つ減らす) がそのまま使える。
  `ci-bench` なしでも動くように、基準のコミットの取得と比較の手順は `BENCH_BASE` が空なら飛ばす。
- 計測だけを求めるときは、先頭のコミットに `ci-bootstrap-measure: 1` と `ci-shards: none` を書く。

### CI の計測の結果

実行: run 51873878534 (2026-12-26) / コミット: 2d5c5f8f (候補 5 の 34fcf34f と同じ木) / ランナー: ubuntu-24.04、4 コア /
hyperfine の中央値 (秒)。セルフホストのコンパイルは 3 回、共通のテストは 5 回、実行は 10 回以上。

| 計測 | Stage 0 (`cirka`、リリース) | Stage 1 (`cirkas`) | Stage 2 | Stage 1 / Stage 0 |
|------|---------------------------:|-------------------:|--------:|------------------:|
| セルフホストのコンパイル (実行ファイルまで、Stage 0 は `-O2`) | 503.703 | 6.029 | 6.935 | 0.012 |
| 共通のテスト (24 本) のコンパイル (Stage 0 は `-O2`) | 6.982 | 3.322 | – | 0.48 |
| `bench_trees 18` の実行 | 0.097 | 0.897 | (Stage 1 と同じ IR) | 9.26 |
| `bench_loop 1000000` の実行 | 0.131 | 8.701 | (Stage 1 と同じ IR) | 66.23 |
| `bench_strings 100000` の実行 | 0.169 | 0.295 | (Stage 1 と同じ IR) | 1.75 |

`bootstrap/build.sh` の段ごとの時間 (1 回):

| 段 | 秒 |
|----|---:|
| stage0-builds-stage1 | 494.0 |
| stage1-builds-stage2 | 6.0 |
| stage2-builds-stage3 | 7.1 |
| stage3-emits-ll | 1.4 |
| 合計 | 508.4 |

- 固定点: Stage 2 と Stage 3 の IR (4,455,251 バイト) と実行ファイル (1,891,296 バイト) が一致し、Stage 1 の IR も同じ。
- 読み方:
  - Stage 1 の生成するコードは最適化をしない (17-selfhost.md §4・§7: `Int` も箱に入れ、ループは末尾呼び出しで、そのたびに箱を作る)。
    数の計算だけのループ (`bench_loop`) で Stage 0 の `-O2` の 66 倍、木を作って畳む `bench_trees` で 9 倍、文字列の連結が主の
    `bench_strings` で 1.75 倍遅い。
  - Stage 2 は Stage 1 より 15% 遅くコンパイルする。Stage 1 は Stage 0 の `-O2` が作ったもの、Stage 2 は最適化のない Stage 1 が作ったもの
    で、時間の多くは同じ clang の処理だからである。
  - Stage 0 がセルフホストを `-O2` でビルドするのに約 500 秒かかるのは、大きいプログラムで遅い段があるためで、BUG-0281 に起票した
    (共通のテストは 24 本で 7 秒)。判定役の 1 つのコマンドの上限 (600 秒) に近い。
- CI: 固定点は run 51868715241 と計測の run 51873878534 で確かめ、候補 5 の全体の実行 (run 51879224758、2026-12-26) で `bootstrap_reaches_a_fixed_point` を含む全体が通った。
