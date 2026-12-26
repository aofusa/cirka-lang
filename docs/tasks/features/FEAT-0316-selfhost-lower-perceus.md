# FEAT-0316: セルフホストコンパイラの Core・MIR への降下と Perceus (Phase 3A-2b)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0315
- 設計: [17-selfhost.md](../../design/17-selfhost.md)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3A の 3 番目。型付きの木を、17-selfhost.md の Core と MIR に降ろし、Perceus で dup / drop を入れる。
MIR には検証器を用意し、各パスの後に走らせる (AGENTS.md §8)。

## 作業内容

- [x] `lower.cirka`: Core・MIR への降下 (パターン照合のコンパイルを含む) — `ToMir.cirka` ほか 4 つのモジュール (別の Core は作らない、ADR-297)
- [x] Perceus: dup / drop の挿入。リークがないことの根拠を設計書に書く
- [x] MIR の検証器と `emit-mir` (ソースと `--mir` の入力、`--perceus`)

## 受け入れ条件

- [x] MIR の出力と検証器のテストが CI で通り、リーク 0
- [x] `cirka fmt --check` と `cirka lint` が通る
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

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
- レビューの 2 巡目で直したこと:
  - `MirCheck` は、まだ所有のブロックの仮引数を `jump` が定義し直すことを誤りにする (`perceus_err_loop`)。Rust の検証器の同じ穴は BUG-0271。
  - Perceus は、所有の結果を捨てる `let _` に新しい名前 `_<k>` を付けて直後に `drop` する (`perceus_{run,dump}_discard`)。
    Rust の Perceus は同じ所で解放しない (BUG-0272)。判定役は、その入力の Rust の側だけリークを数えない。
  - 変数の表現をブロックの順によらずに決める (コード生成と同じ。コード生成の関数は private なので、同じ作りを `Perceus` に書いた)。
  - `--perceus` の入力を Perceus の前に調べ (`MirCheck.checkInput`)、その誤りを関数の位置の診断 (終了コード 1) にする
    (`perceus_err_input_rc`・`perceus_err_input_undefined`)。`Build.cirka` は呼ぶ所だけを変えた (`MirCheck.perceusChecked`)。
  - 費用: `MirCheck` は定義の有無を支配木で決め、ブロックを逆後順に 1 回だけ調べる (状態は 0 を除く)。深さ優先のたどりは末尾再帰。
    `switch` の辺の分け方は、行き先ごとの腕の数を先に数える。
  - テスト: `perceus_run_edges` (`<label>.e<k>` の辺のブロック、文字列だけを受けるブロックの仮引数、別のブロックで使う借用の `proj`)。
    判定役は `panic` で終わる実行もリークを数える (Rust のインタプリタは `panic` の後も生きているオブジェクトを数える)。
  - `perceus_dump_discard`・`perceus_dump_edges` の期待する出力は bless で作る。
- CI: 候補 5 の全体の実行 (run 51879224758、2026-12-26) で、apps の段 (selfhost の項目すべて、`cirka fmt --check`・`cirka lint` を含む) とセルフホストの判定役のテストが通った。セルフホスト全体を `-O2` でビルドした実行 (run 51868715241) で、Stage 1 が共通のテストをStage 0 と同じ出力・終了コードで動かし (リーク 0)、ブートストラップが固定点に達した。
