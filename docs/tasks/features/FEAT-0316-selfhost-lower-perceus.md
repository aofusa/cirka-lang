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

- [ ] `lower.cirka`: Core・MIR への降下 (パターン照合のコンパイルを含む)
- [x] Perceus: dup / drop の挿入。リークがないことの根拠を設計書に書く
- [x] MIR の検証器と `emit-mir` (`--mir` の入力。ソースの入力は `ToMir` の後)

## 受け入れ条件

- [ ] MIR の出力と検証器のテストが CI で通り、リーク 0
- [ ] `cirka fmt --check` と `cirka lint` が通る
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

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
