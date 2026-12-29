# BUG-0341: CI のテストは GHC と比べない (`CIRKA_GHC` がコンテナに渡らず、比べないことがどこにも出ない)

- 状態: done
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

- [x] 回帰テストを追加
- [x] 修正

作業内容:

- `cirka-testkit`: `CIRKA_GHC` が無いときは `ghc` を使う (`CIRKA_Z3` と同じ: 空なら使わない)。その決まりを純粋な関数にして、単体テストを付ける。
- GHC を使う 4 つのスイート (`achc-run`・`achc-diff` (どちらも `run_programs`)・bench の `plain.hs`・bindgen の `Main.hs`): 始める前に 1 度だけ GHC を確かめる (`ghc --numeric-version`)。
  - 使えるときは `[<suite>] GHC comparisons with ghc <版>` を出す。
  - 使えないとき (空の `CIRKA_GHC`、または動かない) は、`[<suite>] skipped the GHC comparisons: <理由>` を出す。
  - どちらも 1 回の書き込みで出す。
- 4 つのスイートの終わりに、GHC と比べた数の行 `[<スイート>] compared <n> with GHC` を出す。aCHC の 2 つは続けて `, <m> marked ghc: skip, <k> .chs`。`skipped` の語は使わない。1 回の書き込みで、ケースが落ちたときも出す (`run_suite` の panic を捕まえて出し、投げ直す)。`n` は GHC が結果を出して比べたケースの数 (一致しても違っても数える)。GHC が使えて、`CIRKA_TEST_FILTER` がなく、`n == 0` ならスイートを落とす (「GHC can be used but no case was compared with it」)。
- `ci.yml` の `Counts`: dense-simd の確かめの隣に、4 つのスイート (`achc-run:achc_run`・`achc-diff:achc_diff`・`bench:bench_programs`・`bindgen-run:bindgen_run`) のループを足す。スイートが走ったとき (ログに `test <fn> ... ` の行) は `[<スイート>] GHC comparisons with ghc ` と `[<スイート>] compared ` の行を必須にし、無ければ `::error::` で `rc=1`。`$CASES` が空のとき `compared 0 with GHC` もエラー。`forbid` の `GHC comparisons` は残す。
- GHC が使えると確かめた後 (`ghc_probe()` が `Ok`) は、ケースで GHC が動かない (`cannot run`) ことを失敗にする (`tests/achc.rs`・`tests/bench.rs`・`tests/bindgen.rs`)。黙って抜けるのは、確かめで GHC が見つからず、その行が出たときだけ (レビューの追加)。
- `bench/run.sh`: GHC -O2 の計時も同じ決まり (`ghc=${CIRKA_GHC-ghc}`、空なら使わない)。使わないときは実行ごとに 1 度 `bench: skipped the GHC -O2 runs: <理由>` を出す。CI の性能の確かめ (`scripts/bench-compare.sh`) は `bench/run.sh` を呼ばないので、変わるのはローカルの実行だけ (確認した)。
- `.github/workflows/ci.yml` の `Counts` の `forbid` に `GHC comparisons` を足す。
- 10-testing.md: CI でも GHC と比べること、比べないときの行、CI がその行を許さないことを書く。

受け入れ条件:

- [x] この変更の最初の CI の実行 (`lint,unit,misc,achc-diff,achc-run`) で、走ったスイートが `GHC comparisons with ghc 9.4.` の行と `compared <n> with GHC` の行 (n > 0) を出す。`skipped the GHC comparisons` の行はない。
- [x] 偽のログで、`skipped the GHC comparisons` の行がある `Counts` の判定 (`scripts/test-counts.py --forbid-skip`) が落ちることを、1 度示す。
- [x] 既存の achc diff・bench・bindgen の期待が GHC と違うものが出たら、それぞれ別の票にする (この票では期待を変えない)。a57yb2 で `GHC disagrees` は 0 件だったので、別の票は要らなかった。

## メモ

- 2026-12-29: a55 の確かめで見つけた。コンテナの `docker run` は、ホストの環境を引き継がない。そのため、渡す変数の一覧に無い値は、コンテナの中では決まらない。
- 2026-12-29: 偽のログで確かめた。`[achc-diff] skipped the GHC comparisons: CIRKA_GHC is empty` の行を含むログは、`python3 -I scripts/test-counts.py --forbid-skip '...|CIRKA_Z3|GHC comparisons|memcheck skipped'` が終了コード 1 (`forbidden skip`) で落とし、`[achc-diff] GHC comparisons with ghc 9.4.7` の行だけのログは終了コード 0 で通す (`skipped` の語を含まないので、スキップの行に数えない)。
- 2026-12-29: 実装は `achc_diff` に加え、同じ `run_programs` を使う `achc_run` も (GHC と比べるので) 行を出す。bench の行のスイート名は `bench` (`bench_programs` は `run_suite` を使わないので決めた名前)。
- 2026-12-29: `Counts` の必須の行の確かめを、使い捨ての脚本に写して偽のログで走らせた。行が足りないログは rc 1 (`no '[achc-diff] compared ' line`)、`compared 0 with GHC` で `CASES` が空のログは rc 1、よいログは rc 0 (`CASES` があれば `compared 0` は許す)。`test-counts.py --forbid-skip` は、`skipped the GHC comparisons` の行を含むログで終了コード 1、`compared <n> with GHC` と `GHC comparisons with ghc <版>` の行だけのログで 0。
- レビューの決めごと (期待が GHC と違うテストが出たときだけ適用する。今は実装しない): 1 つずつ別の票にする。テストには `-- ghc: known BUG-NNNN` の印を付け、数の行に数える。印の付いたテストが GHC と一致したら赤にする。
- 親が、各シャードの時間を、この変更の前と後で記録する (下の a57yb2 の行)。
- 2026-12-29 a57yb2 (実行 52598817432、eb6d6a91。最初の a57yb (実行 52591925602、ef501a73) は clippy の 1 か所だけで赤): 走った 4 つのスイートがどれも `GHC comparisons with ghc 9.4.7` の行と `compared <n> with GHC` の行を出し、`skipped the GHC comparisons` の行は 0 件だった。GHC と比べた数は achc-diff 131 (印 0、`.chs` 0)・achc-run 64 (`ghc: skip` の印 30、`.chs` 4。合わせて 98 本で全数と合う)・bench 6 (`plain.hs` のある bench の全数)・bindgen-run 3 (`Main.hs` のある 4 本のうち、`counter` は `--extern` で aCHC の extern ブロックを使うので GHC に掛けない) の計 204 本で、`GHC disagrees` は 0 件。組の時間 (ジョブの開始から終了) は achc-run 5 分 9 秒・achc-diff 6 分 11 秒で、変更の前の全体の実行 a57x (実行 52577680467) の 5 分 16 秒・6 分 46 秒と変わらないので、組の分け方は変えない。
- 2026-12-29 a57yb2 の misc は、tests/cross_build.rs の `the_workflow_passes_memcheck_to_the_programs` だけで赤だった。この試験は、apps の仕掛けの決まりが変わらないことを ci.yml の文字列 `CIRKA_Z3|memcheck skipped'` で押さえていて、eb6d6a91 が `GHC comparisons` をその間に入れたため。`GHC comparisons` を `CIRKA_Z3` の前に移した (637916cd。選択肢の集合は同じなので禁止する飛ばしも同じで、試験は変えない)。並べ替えた後の `forbid` で、`[achc-diff] skipped the GHC comparisons: ghc not found` の行を含む偽のログを `scripts/test-counts.py --forbid-skip` が終了コード 1 (`forbidden skip`) で落とし、`GHC comparisons with ghc 9.4.7` の行のログは 0 で通すことを確かめ直した。回帰テストと修正の印は、BUG-0339 の全体の実行 (この票の変更を含む木) が通ったら付ける。
- 2026-12-29 BUG-0339 の全体の実行 (a59e、実行 52613032249、a21f89c4。この票の変更を含む) が通った。4 つのスイートは GHC 9.4.7 と、achc-diff 133 本・achc-run 64 本 (`ghc: skip` の印 30、`.chs` 4)・bench 6 本・bindgen-run 3 本の計 206 本を比べた。食い違いは 0、`skipped the GHC comparisons` の行も 0。achc-diff は、BUG-0339・BUG-0340 の 2 本が足されて 133 本になった。
