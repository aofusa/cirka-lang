# FEAT-1042: LLVM IR の同一性のゲート (実行ファイルの IR のハッシュを出す `ir_hashes`)

- 状態: done
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P1
- 依存: FEAT-1040
- 設計: [10-testing.md](../../design/10-testing.md) §6.2、ADR-257

## 概要

Phase 2B/2C はコード生成器とドライバを変える (ライブラリの出力 P2B-1、ターゲットの三つ組 P2C-2)。
どちらも、通常の実行ファイル (`--emit=exe`) の LLVM IR はバイト単位で変わらないことを受け入れ条件にしている。
レビューとテストでは全プログラムについて確かめられないので、実行テスト・GHC との差分テスト・パッケージ・ベンチのプログラムの IR のハッシュを出すテストを作り、統合の前のブランチと統合の結果で比べる。

## 作業内容

- [x] `tests/ir_hashes.rs` の `ir_hashes` (`#[ignore]`): CirkaLang と aCHC の実行テストの全プログラムの IR のハッシュを、1 行ずつ `IRHASH <パス> <バイト数> <ハッシュ>` で出す
- [x] コンパイルできないプログラムは `IRHASH-SKIP <パス> <理由>`、最後に `IRHASH-TOTAL <プログラム数> <スキップ数> <全行のハッシュ>`
- [x] 全バリアントを 2 回コンパイルして (2 回目は逆順)、IR の決定性を確かめる (第 1 ラウンドは先頭 20 プログラムだけだった)
- [x] `tests/Cargo.toml` と `scripts/ci-plan.py` の `misc` に登録する
- [x] 10-testing.md §6.2 に、ゲートの説明と CI の制御行と比べ方を書く。ADR-257 を 00-overview.md に足す
- [x] 第 2 ラウンド: 1 行目が libtest の接頭辞に続く問題 (先頭に改行を出す。比べ方は `grep -a -o 'IRHASH.*'`)、全バリアントの 2 回のコンパイル (2 回目は逆順)、差のあるラベルをすべて挙げる
- [x] 第 2 ラウンド: `tests/achc/diff/**`・`tests/cirkalang/packages/**`・`bench/` の CirkaLang と aCHC のプログラムを加える
- [x] CI で動かして、行数と `IRHASH-SKIP` の内訳を記録する (本流のセッション)

## 受け入れ条件

- [x] 実行テストと同じ構文・フラグ・最適化レベル・ランタイムで、全プログラムの IR を出す (CirkaLang の全版の実行テスト、`tests/achc/run/**`・`tests/achc/diff/**`・`tests/cirkalang/packages/**`、`bench/run.sh` が作る版と `bench/http-server/server.cirka`)
- [x] `ci-shards: misc` と `ci-filter: --release -- --ignored --test-threads=1 ir_hashes` で CI が動かし、`IRHASH-TOTAL` が出る
- [x] 同じコミットの 2 回の実行で、`IRHASH` の全行が一致する
- [x] テストを追加し `scripts/ci.sh` が通る (lint を含む全体の実行が通るまで、チェックを入れない。通常の実行では `ir_hashes` は無視され、単体テストが動く)

## メモ

- 2026-12-24 に Phase 2B/2C の指示 (P2BC-G) で起票した。
- IR は `compile_core` の出力 (`Output::llvm`) で、`build_mir` と `cirka build` が `clang` に渡すものと同じ関数 (`cirka_codegen_llvm::emit`) が作る。
  `clang` とリンクは動かさないので、ランタイムのビルドは要らない。
- 範囲外: 手書きの MIR・Core のテスト (`tests/mir/`・`tests/core/`)、診断のテスト、`-O0`・`-O1` のネイティブビルド、`--unwind` と `--emit=lib`。
  ライブラリの出力 (P2B-1) の IR は、別のオプションなので、このゲートの対象外 (実行ファイルの IR だけが変わらないことを確かめる)。
- 第 1 ラウンドの基準 (CI 51684781838、`ci-shards: misc`、`ci-filter: --release -- --ignored --test-threads=1 ir_hashes`): `IRHASH-TOTAL 243 0 0f2464c886ce8de5`、`IRHASH-SKIP` なし。
  fmt と clippy は動かさなかった。独立のレビューで、範囲が実行テストと一致する (243 プログラム、494 バリアント)・ハッシュするのは実行ファイルの経路の `emit` の出力そのもの・CI の配線が正しい、と確かめた。
  第 1 ラウンドのコードのハッシュは第 2 ラウンドのものと比べられない (行が増え、ラベルの集合が変わる)。第 2 ラウンドのコードで、基準を同じ SHA で 2 回取る。
- 範囲 (10-testing.md §6.2): `clang` のコマンドライン・リンク・ランタイムは見えない。手書きの MIR (`bench/*/mir*`) は入れていない。
- 大域の状態: IR に届きうるのは `cirka-core` の `NEXT_TYVAR` (`TyVar::fresh`。`TyVar` の順序は名前の次に番号で、`cpr.rs`・`opt.rs`・`ty.rs` の置換が使う) と、`HashMap` の反復の順序。
  `cirka-codegen-llvm` の `strings`・`panics`・`statics`・`funcs` は引くだけで、番号は挿入順 (`@str.<個数>`) なので、コード生成そのものには見つからなかった。Core と MIR の最適化のパスは全部は調べていない。確認は 2 回目の逆順のコンパイルに任せる。
- 第 2 ラウンドの基準 (5ef7ce5、CI 51694087919 と 51694593349、`ci-shards: misc`・`ci-filter: --release -- --ignored --test-threads=1 ir_hashes`): 2 回の実行の 795 行がすべて一致し、`IRHASH-TOTAL 407 6 d864b2c0422c356a`。
  `IRHASH` の行 788 (`tests/cirkalang/` 300、`tests/achc/` 464、`bench/` 24)、`IRHASH-SKIP` 6、`IRHASH-TOTAL` 1。
  `IRHASH-SKIP` の 6 件はどれも、コンパイルできないことが期待どおりのもの: `bench/array-sort/plain.hs` (`Control.Monad.ST` がない、E0201、GHC との比べ用の版) と、`tests/cirkalang/packages/` の失敗を確かめる 5 件 (`cycle`・`outside`・`undeclared`・`wrong_name`・`wrong_syntax`)。
- 同じ 5ef7ce5 の通常の実行 (CI 51696863137、lint を含む全体) が通った: cargo 1378/0/10、harness 2615/0/20。
- P2B-1 (FEAT-1040、0330467) のゲートの実行 (CI 51699870636) は基準と全行が一致した (違うラベル 0)。以後、P2B/P2C の各単位を統合する前に同じ比べ方をする。
