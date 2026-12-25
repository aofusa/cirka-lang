# FEAT-1041: 双方向 FFI のサンプル (`examples/ffi/`) と自動テスト、C との呼び出しの費用の計測

- 状態: done
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P1
- 依存: FEAT-1040, FEAT-0313
- 設計: [08-ffi.md](../../design/08-ffi.md)

## 概要

Cirka と C・Rust・Python の間の呼び出しを、動くサンプルとして `examples/ffi/` に置く。CI で自動的にビルドと実行をし、出力の照合とリーク検査をする。
C と Cirka の間の呼び出しの費用を計測し、不要なヒープの確保がないことを確かめる。Phase 2B の 3 番目の単位 (P2B-3) である。

## 作業内容

- [x] `examples/ffi/cirka_to_c/`: Cirka から C を呼ぶ (構造体の値渡し・コールバック・`cirka bindgen`)
- [x] `examples/ffi/c_to_cirka/`: C から Cirka を呼ぶ (`.so`・`.a` と生成したヘッダをリンクして実行)
- [x] `examples/ffi/rust_to_cirka/`: Rust から `extern "C"` で Cirka のライブラリを呼ぶ
- [x] `examples/ffi/python_to_cirka/`: Python (`ctypes`) から `.so` を呼ぶ (文字列・構造体・コールバック)
- [x] C と Cirka の間の呼び出しのマイクロベンチ

## 受け入れ条件

- [x] 4 つのサンプルが CI で自動的にビルド・実行・出力の照合を通り、リーク検査で 0 件
- [x] マイクロベンチで呼び出しごとのヒープの確保がないことを確かめ、数値をこのチケットに記録する
- [x] テストを追加し `scripts/ci.sh` が通る

## メモ

- 実装 (2026-12-25): サンプルは `examples/ffi/`、テストは `tests/ffi_examples.rs` (`misc` のシャードの `test ffi_examples`。ジョブは増やさない)、計測は `bench/ffi/`。
  設計は `08-ffi.md` §10.4、テストは `10-testing.md` §1 の表。
- 受け入れ条件は CI の結果を見て確かめる。`expected/main.stdout` (4 つのサンプル) と `cirka_to_c/Geom.cirka` (`cirka bindgen` の出力) は bless の実行で作る。
- 計測の数値 (1 呼び出しあたりのナノ秒と確保の回数) は、CI で `bench/ffi/run.sh` 相当を動かした結果をここに記録する (下の「計測」)。
  確保の検査は、N = 1000 と N = 2000 の確保の回数が等しいことを `ffi_examples` が確かめ、回数を `[ffi-examples] bench/ffi …` に出す。

- 2 回目 (2026-12-25、主セッション): bless の実行 51724155280・51728057442 で直したこと。`cirka_to_c` の変数名 `total` は予約語 (全域性の修飾子) だった。`rust_to_cirka` は nightly だけの `-as-needed` の修飾子を使っていた。さらに、静的なアーカイブのランタイムの記号が Rust の std とぶつかるので、共有ライブラリをリンクするように変えた (BUG-0195 を起票)。`python_to_cirka` と `ffi_bench_allocations` はケースの一覧から漏れていて動いていなかった。確保の検査は、C のドライバが N = 1000 と 2000 でどちらも 0 回、CirkaLang のプログラムがどちらも 60 回で、呼び出しごとの確保はない。

- 3 回目 (2026-12-25、独立レビューの指摘): 直したこと。(1) 各 `build.sh` は、自分のディレクトリへ移る前に `CIRKA`・`CC`・`AR`・`CARGO` (`/` を含む相対パスだけ) と `CIRKA_INCLUDE` を絶対パスにする。valgrind のケースが `/` から相対パスでビルドして確かめる。(2) `checksum` の行を N から計算した値と比べる (`driver.c` の集計は `^=` から `+=` に変えた。`^=` では C 側と CirkaLang 側が打ち消し合って常に 0 だった)。(3) `RUNTIME` をテストが明示する (例は debug、bench と valgrind は release)。(4) `clean_cargo_env` に `RUSTFLAGS`・`CARGO_BUILD_*`・`CARGO_TARGET_*` などを足し、`vars_os` を使う。`rust_to_cirka` は `--locked`。(5) valgrind のケースはリリース用のランタイムで動かす (リーク検査はデバッグ用だけ)。(6) 既定の N (10000000) でも 1 回動かす。(7) README の細かい直し。期待出力のファイルは変えていない。

- 計測 (2026-12-25、CI の実行 51738828665 の `misc`、33491eb2、既定の N = 10000000、5 回のうち最良。CI の実行機は共有なので目安):
  - C → Cirka (書き出した関数): noop 3.70 ns・add 3.70 ns・pair_sum (構造体へのポインタ) 5.81 ns。同じ形の C → C は 0.26・0.33・0.38 ns。
    差の約 3.4 ns は C の入口の `cirka_export_enter`・`cirka_export_leave` (ランタイムが動けるかの確認と、走っている書き出しの記録) による。
  - Cirka → C (`extern`): noop 0.34 ns・add 0.34 ns・pair_sum 0.33 ns。呼び出しのない Cirka の繰り返しは LLVM が畳み、ほぼ 0 ns になる。
  - 確保の回数: C の駆動は N = 1000・2000 とも 0、Cirka のプログラムは 60・60 (起動と出力の分)。呼び出しごとの確保はない。
  - 6 つの場合 (4 つのサンプル・valgrind・計測) はすべて通った (リーク検査 0 件、valgrind の誤り 0 件)。

- 完了 (2026-12-25): 2 回目のレビューの追いの確認で指摘は残らず、統合の前の全体の実行で確かめる。残りは BUG-0195 (Cirka の静的なライブラリを Rust のプログラムにリンクするときの重複) だけ。

- 2026-12-24 に Phase 2B の指示 (P2B-3) で起票した。
