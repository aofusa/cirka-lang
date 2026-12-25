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
- [x] `build` / `run` / `emit-ll` (`Build.cirka`。ソースの入力と、テスト用の `--mir` の入力。ADR-343)
- [x] Stage 1 (Stage 0 がビルドしたセルフホスト) で `selfhost/` をコンパイルする (テスト `stage1_compiles_the_selfhost`。CI で確かめる)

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
- 残り: ソースの入力 (FEAT-0316 の `ToMir`・`Perceus`・`MirCheck` の後に `emit-ll`・`build`・`run` へつなぐ)、`emit-mir`、
  Stage 1 での `selfhost/` のコンパイルと Stage 2 の比較、共通のテストでの Stage 0 との比較。

### 2026-12-25 レビューの指摘の修正 (同じ単位の 2 回目)

- `let r = call/apply …; ret r` を `musttail` にした (ADR-347)。場合 `codegen_tailapply` (クロージャを通る 100 万回の末尾の `apply`) と、
  その LLVM IR の `codegen_emit_tail`。
- 変数の表現をブロックの順に依らずに決める。`switch` の同じ値の腕は最初を取る。制限を破る MIR は内部の誤り (終了コード 3、ADR-348)。
- 読み込みは `Int` の範囲の外の整数を誤りにする。構築子は `Map` で引く (`Mir.ctorTable`)。
- `run` が拡張子のない入力を上書きしない (`prog.out`)、`build -o` が入力に書かない (ADR-348)。
- 足した場合: `codegen_closures2` (共有の PAP が育つ道、N が 3 と 4 の過剰な適用と PAP の過剰な適用)、`codegen_divzero`
  (最小の `Int` を -1 で割ると最小の `Int`、余りは 0、Stage 0 と同じ。0 で割ると `divide by zero`・終了コード 1)、`codegen_oob`、
  `codegen_signal` (128 + 15)、`codegen_release`、`codegen_build`、`codegen_build_self`、`codegen_no_clang`、`codegen_noext`。
- bless で確かめるもの: `codegen_emit_tail` の標準出力、`codegen_no_clang` の標準エラー。

### 2026-12-25 2 番目の単位 (Phase 3A-2e、ソースからの道と Stage 1・Stage 2)

- feat/p3a-lower (FEAT-0315 の 2 回目・FEAT-0316 の 1 番目の単位とその 2 回目) を 2 回マージした。`emit-mir` のソースの入力は `Main.cirka` から
  `Build.cirka` に移し、`--perceus` をソースと `--mir` の両方に付けられるようにした。
- `emit-ll`・`build`・`run` がソースを受け付ける (ADR-343): 名前解決・型検査・`requireMain`、`ToMir`・Perceus・`MirCheck`、LLVM IR・リンク。
  「まだ作っていない段」の誤りとその場合 `usage_not_built` は消した。`ToMir.cirka`・`MatchTree.cirka` は変えていない。
- 場合: `src_run`・`src_build` (小さいプログラム)、`src_build_type_error`・`src_build_no_main`・`src_build_no_lib`。`mir_perceus`
  (ソースの `emit-mir --perceus`) は bless で期待する出力を作る。
- `tests/selfhost.rs` (ADR-344): `stage1_runs_the_common_tests` (Stage 1 の `cirkas run`、デバッグのランタイム・リークの検査)、
  `stage1_build_of_a_type_error_writes_nothing`、`stage1_compiles_the_selfhost` (Stage 2 のビルド、Stage 2 での共通のテスト、
  Stage 1 と Stage 2 の `emit-ll` の一致、各段の時間)。セルフホストのビルドはテストのバイナリごとに 1 回 (並行のテストが同じ実行ファイルを上書きしていた)。
- この単位でも、ビルドとテストは CI だけで行った。
- CI で測った時間 (Stage 0 による Stage 1 のビルド、Stage 1 による Stage 2 のビルド、Stage 2 の共通のテスト、Stage 1・Stage 2 の `emit-ll`): まだない。CI の結果を受けて書く。
- 残り: CI での確認と、自分自身のコンパイルで見つかる誤りの修正。受け入れ条件の確認。
