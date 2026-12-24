# FEAT-1042: LLVM IR の同一性のゲート (全実行テストの IR のハッシュを出す `ir_hashes`)

- 状態: in-progress
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P1
- 依存: FEAT-1040
- 設計: [10-testing.md](../../design/10-testing.md) §6.2、ADR-257

## 概要

Phase 2B/2C はコード生成器とドライバを変える (ライブラリの出力 P2B-1、ターゲットの三つ組 P2C-2)。
どちらも、通常の実行ファイル (`--emit=exe`) の LLVM IR はバイト単位で変わらないことを受け入れ条件にしている。
レビューとテストでは全プログラムについて確かめられないので、全実行テストの IR のハッシュを出すテストを作り、統合の前のブランチと統合の結果で比べる。

## 作業内容

- [x] `tests/ir_hashes.rs` の `ir_hashes` (`#[ignore]`): CirkaLang と aCHC の実行テストの全プログラムの IR のハッシュを、1 行ずつ `IRHASH <パス> <バイト数> <ハッシュ>` で出す
- [x] コンパイルできないプログラムは `IRHASH-SKIP <パス> <理由>`、最後に `IRHASH-TOTAL <プログラム数> <スキップ数> <全行のハッシュ>`
- [x] 先頭 20 プログラム (スイートごと) を 2 回コンパイルして、IR の決定性を確かめる
- [x] `tests/Cargo.toml` と `scripts/ci-plan.py` の `misc` に登録する
- [x] 10-testing.md §6.2 に、ゲートの説明と CI の制御行と比べ方を書く。ADR-257 を 00-overview.md に足す
- [ ] CI で動かして、行数と `IRHASH-SKIP` の内訳を記録する (本流のセッション)

## 受け入れ条件

- [x] 実行テストと同じ構文・フラグ・最適化レベル・ランタイムで、全プログラムの IR を出す (CirkaLang の全版と `tests/achc/run/**`)
- [ ] `ci-shards: misc` と `ci-filter: --release -- --ignored --test-threads=1 ir_hashes` で CI が動かし、`IRHASH-TOTAL` が出る
- [ ] 同じコミットの 2 回の実行で、`IRHASH` の全行が一致する
- [x] テストを追加し `scripts/ci.sh` が通る (通常の実行では `ir_hashes` は無視され、単体テスト 3 件が動く)

## メモ

- 2026-12-24 に Phase 2B/2C の指示 (P2BC-G) で起票した。
- IR は `compile_core` の出力 (`Output::llvm`) で、`build_mir` と `cirka build` が `clang` に渡すものと同じ関数 (`cirka_codegen_llvm::emit`) が作る。
  `clang` とリンクは動かさないので、ランタイムのビルドは要らない。
- 範囲外: 手書きの MIR・Core のテスト (`tests/mir/`・`tests/core/`)、診断のテスト、`-O0`・`-O1` のネイティブビルド、`--unwind` と `--emit=lib`。
  ライブラリの出力 (P2B-1) の IR は、別のオプションなので、このゲートの対象外 (実行ファイルの IR だけが変わらないことを確かめる)。
