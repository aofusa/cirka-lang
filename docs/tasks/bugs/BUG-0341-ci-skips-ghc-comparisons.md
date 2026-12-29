# BUG-0341: CI のテストは GHC と比べない (`CIRKA_GHC` がコンテナに渡らず、比べないことがどこにも出ない)

- 状態: in-progress
- 重大度: major
- 発見箇所: BUG-0339 の a55 (実行 52568637263) の確かめ (achc diff の新しい試験の GHC の側を見ようとした)
- 関連: FEAT-1036, FEAT-0003, FEAT-0105, BUG-0339

## 現象

GitHub CI のどの実行でも、GHC との突き合わせが動いていない。

- `tests/achc.rs` の `achc_diff`: GHC が期待の出力と同じものを出すかを見ていない。
- `tests/bench.rs` の `plain.hs`: GHC で動かしていない。
- `tests/bindgen.rs` の `Main.hs`: GHC で動かしていない。

ログには、比べなかったことを示す行がない。そのため、成功・失敗・スキップの件数は、GHC と比べるローカルの Docker の実行と一致する。CI へ切り替えたとき (FEAT-1036) の件数の突き合わせでは見つからなかった。

a55 の `strict_bang_constructor_error` (BUG-0339) の失敗は「-O2 の出力が違う」だった。これだけでは、GHC が期待と同じ出力を出すかは分からない。

## 再現手順

- `scripts/ci-docker.sh` の `run` は、決まった変数 (`CIRKA_TEST_NOCAPTURE`・`CIRKA_BLESS`・`ACHC_BLESS`・`CIRKA_ALLOC`・`CIRKA_VALGRIND`・`CIRKA_TEST_CASE_TIMEOUT`・`CIRKA_TEST_FILTER`) だけをコンテナに渡す。
- イメージ (Dockerfile) と `scripts/ci.sh` は、`CIRKA_GHC` を決めない。
- `cirka_testkit::ghc_reference_with` は、`CIRKA_GHC` が無いか空なら `None` を返す。その場合、呼ぶ側は何も出さずに GHC との比較を飛ばす。

ローカルの Docker は、`compose.yaml` が `.env` を読む。`.env.sample` は `CIRKA_GHC=ghc` なので、ローカルでは比べる。

## 期待される動作

- GHC があるイメージの中では、GHC と比べる。
- 比べないときは、スイートごとに、その理由を `skipped` の行で 1 度出す。
- CI はその行を許さない (`ThreadSanitizer` や `CIRKA_Z3` などの行と同じ)。

## 原因

FEAT-1036 で検証を GitHub CI に移したとき、`.env` の値はコンテナに渡さず、必要な変数だけを `ci-docker.sh` で渡すことにした。そのとき `CIRKA_GHC` を落とした。

`CIRKA_Z3` は、無いときに `z3` を探す (cirka-smt)。そのため Z3 は CI でも動き、見つからなければ `skipped` の行が出る。`CIRKA_GHC` には、どちらの仕組みもなかった。

## 修正

- [ ] 回帰テストを追加
- [ ] 修正

作業内容:

- `cirka-testkit`: `CIRKA_GHC` が無いときは `ghc` を使う (`CIRKA_Z3` と同じ: 空なら使わない)。その決まりを純粋な関数にして、単体テストを付ける。
- GHC を使う 3 つのスイート (`achc_diff`・bench の `plain.hs`・bindgen の `Main.hs`): 始める前に 1 度だけ GHC を確かめる (`ghc --numeric-version`)。
  - 使えるときは `[<suite>] GHC comparisons with ghc <版>` を出す。
  - 使えないとき (空の `CIRKA_GHC`、または動かない) は、`[<suite>] skipped the GHC comparisons: <理由>` を出す。
  - どちらも 1 回の書き込みで出す。
- `.github/workflows/ci.yml` の `Counts` の `forbid` に `GHC comparisons` を足す。
- 10-testing.md: CI でも GHC と比べること、比べないときの行、CI がその行を許さないことを書く。
- `bench/run.sh` の GHC -O2 の計時は、性能の比較なので、この票の範囲外とする。

受け入れ条件:

- [ ] この変更の最初の CI の実行 (`lint,unit,misc,achc-diff`) で、3 つのスイートが `GHC comparisons with ghc 9.4.` の行を出す。`skipped the GHC comparisons` の行はない。
- [ ] 偽のログで、`skipped the GHC comparisons` の行がある `Counts` の判定 (`scripts/test-counts.py --forbid-skip`) が落ちることを、1 度示す。
- [ ] 既存の achc diff・bench・bindgen の期待が GHC と違うものが出たら、それぞれ別の票にする (この票では期待を変えない)。

## メモ

- 2026-12-29: a55 の確かめで見つけた。コンテナの `docker run` は、ホストの環境を引き継がない。そのため、渡す変数の一覧に無い値は、コンテナの中では決まらない。
- 2026-12-29: 偽のログで確かめた。`[achc-diff] skipped the GHC comparisons: CIRKA_GHC is empty` の行を含むログは、`python3 -I scripts/test-counts.py --forbid-skip '...|CIRKA_Z3|GHC comparisons|memcheck skipped'` が終了コード 1 (`forbidden skip`) で落とし、`[achc-diff] GHC comparisons with ghc 9.4.7` の行だけのログは終了コード 0 で通す (`skipped` の語を含まないので、スキップの行に数えない)。
- 2026-12-29: 実装は `achc_diff` に加え、同じ `run_programs` を使う `achc_run` も (GHC と比べるので) 行を出す。bench の行のスイート名は `bench` (`bench_programs` は `run_suite` を使わないので決めた名前)。
