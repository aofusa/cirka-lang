# FEAT-0316: セルフホストコンパイラの Core・MIR への降下と Perceus (Phase 3A-2b)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0315
- 設計: `docs/design/17-selfhost.md` (FEAT-0314 で作る)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3A の 3 番目。型付きの木を、17-selfhost.md の Core と MIR に降ろし、Perceus で dup / drop を入れる。
MIR には検証器を用意し、各パスの後に走らせる (AGENTS.md §8)。

## 作業内容

- [x] `lower.cirka`: Core・MIR への降下 (パターン照合のコンパイルを含む) — `ToMir.cirka` ほか 4 つのモジュール (別の Core は作らない、ADR-297)
- [x] Perceus: dup / drop の挿入。リークがないことの根拠を設計書に書く
- [x] MIR の検証器と `emit-mir` (ソースと `--mir` の入力、`--perceus`)

## 受け入れ条件

- [ ] MIR の出力と検証器のテストが CI で通り、リーク 0
- [ ] `cirka fmt --check` と `cirka lint` が通る
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

### 第 1 の単位 (2026-12-25、`feat/p3a-lower`)

- 降ろす段 (17-selfhost.md §5.1、ADR-333〜336): `MirBuild.cirka` 190 行 (状態)、`MatchTree.cirka` 596 行 (パターンの `switch` の木と網羅性)、
  `MirSupport.cirka` 257 行 (文字列・整数の表示などの補助の MIR 関数)、`ToMir.cirka` 1752 行 (式・クロージャ・`IO`・プリミティブ・`main`)。
  `Main.cirka` に `emit-mir` (+90 行)。
- テスト: 共通のテスト `selfhost/tests/run/` 21 本 (再帰・末尾呼び出し・リスト・文字列・クロージャと部分適用・入れ子のパターン・
  `Maybe`/`Result`・木・`IO`・引数・標準入力・終了コード・`&&`/`||` の短絡)。判定役 `tests/selfhost.rs` の `selfhost_mir_runs_the_common_tests_as_stage0`
  (セルフホストを `-O0` でビルド (BUG-0255)、各プログラムを Stage 0 と、`cirkas emit-mir` → Rust の Perceus・検証器・インタプリタで動かして比べる)。
  ケース `selfhost/tests/cases/mir_*` (MIR の出力 4 本は CI の bless で期待する出力を作る、降ろす段の誤り 5 本、`main` のない入力、使い方の誤り 2 本)。
  セルフホスト自身の MIR は、ケースではなく判定役が Rust の Perceus と検証器に通す (第 2 回のレビューの指摘 6)。
- 第 2 回 (レビューの指摘): `&&`・`||` を Stage 0 と同じく `if` に降ろす (共通のテスト `short_circuit`)、届かない腕の本体も検査する、
  `emit-mir` で `requireMain`、トップレベルの関数ごとの最初の誤り、入れ子の覆われない値の表示、`exit` の後のリークの検査。
- この単位では、ビルドとテストを CI だけで行う (コンパイラを手元で動かしていない)。
- 残り: Perceus (`--perceus`)、MIR の検証器 (`MirCheck`)、リークのない理由の設計書への記述。

### 2 番目の単位: Perceus と検証器 (feat/p3a-perceus)

- `selfhost/src/Perceus.cirka` (約 920 行) と `selfhost/src/MirCheck.cirka` (約 440 行)。決めたことは 17-selfhost.md §6・§9 と ADR-337〜ADR-340。
- 既存のファイルの変更は小さく、別のコミットにした: `Build.cirka` (`emit-mir`・`--perceus`・`--mir` の入力への `MirCheck`)、`Main.cirka` (`emit-mir` を
  `Build` に渡し、使わなくなった `notBuilt` を消す。使い方の文)。`Mir.cirka`・`MirRead.cirka`・`Codegen.cirka` は変えていない。
- テスト: `perceus_dump_*` (7。`emit-mir --mir --perceus` の出力。bless で作り、§6 と照らして見直す)、`perceus_run_*` (7。期待する出力は手で書いた)、
  `perceus_err_*` (5。`MirCheck` の誤り)、`help`・`usage_not_built` の期待する出力の更新、`Perceus`・`MirCheck` の単体テスト、
  `tests/selfhost.rs` の判定役 `perceus_cases_agree_with_the_rust_mir_tools`。
- 残り: ソースの入力 (`emit-mir` と `emit-ll`・`build`・`run` のソース) は `ToMir` (1 番目の単位) の後でつなぐ。
- 確かでないこと: `rewriteBlock` などの CirkaLang のコードは、ここではコンパイルしていない (CI で確かめる)。書式は bless の差分で直す。
  手で書いた `perceus_run_panic.stderr` (`panic: stopped`) は、`codegen_stop` と同じ形と考えた。
