# FEAT-0317: セルフホストコンパイラの LLVM IR の生成・リンク・自分自身のコンパイル (Phase 3A-2c)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0316, FEAT-1040
- 設計: `docs/design/17-selfhost.md` (FEAT-0314 で作る)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3A の 4 番目。MIR から LLVM IR のテキストを出し、clang でランタイムとリンクする。`selfhost/` 自身をコンパイルできる最小のコアを完成させる。

## 作業内容

- [x] `codegen.cirka`: LLVM IR (`.ll`) の生成とリンクの呼び出し (`Codegen.cirka`・`Link.cirka`。MIR とその出力 `Mir.cirka`、テスト用の読み込み `MirRead.cirka` もこの単位で作った)
- [x] `build` / `run` / `emit-ll` (`Build.cirka`。今は `--mir` の MIR の入力だけ。ソースの入力は FEAT-0316 の降ろす段の後)
- [ ] Stage 1 (Stage 0 がビルドしたセルフホスト) で `selfhost/` をコンパイルする

## 受け入れ条件

- [ ] 共通のテスト (`tests/cirkalang/run/` のうちセルフホストの範囲) で、Stage 0 と Stage 1 の出力・終了コードが一致し、リーク 0
- [ ] Stage 1 が `selfhost/` をコンパイルでき、できた Stage 2 が同じテストを通る
- [ ] `cirka fmt --check` と `cirka lint` が通る
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

### 2026-12-25 最初の単位 (Phase 3A-2c、MIR と LLVM IR の生成)

- 作ったモジュール (テストを含む行数): `Mir.cirka` 約 380 (MIR のデータと 06-ir.md §2.1 の形の出力)、`MirRead.cirka` 約 990 (テスト用の読み込み、ADR-329)、
  `Codegen.cirka` 約 1,100 (LLVM IR、ADR-331)、`Link.cirka` 約 60 (clang、ADR-332)、`Build.cirka` 約 230 (`emit-ll`・`build`・`run`)。
- MIR の形は ADR-330 (値は `ptr` と `i64`、箱の `Int` は普通の構築子)。手で書いた MIR (`selfhost/tests/inputs/mir/`) を `--mir` で渡す。
- テスト: 場合 `codegen_*` (箱の `Int` の算術・比較・構築子の `switch`・文字列・100 万回の末尾呼び出しのループ・相互の末尾呼び出し・
  クロージャの部分適用と過剰な適用・`panic` の終了コード・読み込みの誤り・使い方の誤り)。`tests/selfhost.rs` の
  `codegen_cases_agree_with_the_rust_mir_tools` が、場合の MIR を `cirka-mir` の検証器とインタプリタに通し、期待する出力と終了コードを確かめる。
- 手で書けなかった期待する出力 (bless で確かめる): `codegen_emit_ll` の標準出力 (LLVM IR の全文)。
- 残り: ソースの入力 (FEAT-0316 の `ToMir`・`Perceus`・`MirCheck` の後に `emit-ll`・`build`・`run` へつなぐ)、`emit-mir`、
  Stage 1 での `selfhost/` のコンパイルと Stage 2 の比較、共通のテストでの Stage 0 との比較。
