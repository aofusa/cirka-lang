# FEAT-0305: v0.1.0 構文: 名前解決・推敲・契約・文法の確定 (Phase 1-2)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2 第二段階 (CirkaLang v0.1.0 以降)
- 優先度: P1
- 依存: FEAT-0303, FEAT-0304
- 設計: [12-cirkalang.md](../../design/12-cirkalang.md) §9.1, [13-verification.md](../../design/13-verification.md), ADR-151

## 概要

v0.1.0 の AI-First 構文 (FEAT-0303) の 2 段目。Phase 1-1 (FEAT-0304) の v2 のパーサの上で、v2 のプログラムの意味に関わる
部分を決めて実装する: 型変数の自動の暗黙束縛をやめる、同じモジュールの後ろの定義を型から参照できるようにする、`requires` を
関数全体の事前条件にする、多引数の `match` の停止性の判定と一時的な組の確保をなくす、§9.1 の未決事項を確定する。
Phase 1-1 のレビュー (Antigravity) の観察事項も扱う。

## 作業内容

- [ ] v2 のモジュールでは、型の中の束縛されていない小文字の名前を暗黙引数にせず E1101 にし、`[implicit a : Type]` を案内する
      (`cirkalang-resolve`)。legacy は従来どおり自動で束縛する。v2 の既存のテスト・題材に `[implicit …]` を明示する
- [ ] 型シグネチャ・洗練型・契約から、同じモジュールの後ろで定義した関数を参照できるようにする (E1121 の緩和、`cirkalang-elab`)。
      本当の循環はエラーにする
- [ ] v2 の `requires (p)` を、すべての仮引数を参照できる関数全体の事前条件にする (仮引数の順序・最後の仮引数を含まない条件・
      仮引数のない関数)。`--contracts=verify` と `--contracts=check` の両方で働き、`off` と証明済みでは実行時のコストがない
- [ ] 多引数の `match` (`match (xs, ys) { … }`) の関数が `total` の停止性の判定を通り、最適化後に一時的な組の確保が残らない
- [ ] §9.1 の未決事項を確定する: `fn … do { … }`、`borrow x as a in r { … }` / `borrowIO`、`effect` の操作の名前付きの仮引数、
      宣言のブロックの最後の `;` の省略、`ensures` の書き方。導入しないもの (`f(x, y)` の呼び出し・単一の式の関数・複数の名前の
      束縛子・ブロックコメント) を仕様として書く
- [ ] FEAT-0303 の本文を Phase 1-2 の変更 (名前解決・推敲・契約) に合わせる

## 受け入れ条件

- [ ] `Nat` を `nat` と誤記した v2 のプログラムが暗黙引数にならず、E1101 と `implicit` の案内でエラーになる回帰テスト
- [ ] 型シグネチャ・洗練型・契約から同じモジュールの後ろの関数を参照する v2 のプログラムが E1121 にならず通る回帰テストと、
      本当の循環のエラーのテスト
- [ ] 複数の仮引数にまたがる `requires (lo <= hi)` が `--contracts=verify` (Z3) と `--contracts=check` の両方で期待どおりに働き、
      証明済み・`off` で実行時のコストがない (最適化後の MIR / LLVM IR が契約のない関数と同じ) ことを確かめるテスト
- [ ] `vzip` (`match (xs, ys)`) を含む多引数の依存型の関数が `total` を通り、一時的な組の確保が残らないことを確かめるテスト
- [ ] 新しく確定した構文 (`fn … do { … }`・`borrow x as a in r { … }`・名前付きの `effect` の操作の仮引数・宣言のブロックの最後の
      `;` の省略) の単体・スナップショット・実行のテスト
- [ ] Docker の中で `cargo fmt --all -- --check`・`cargo clippy --workspace --all-targets -- -D warnings`・
      `cargo test -p cirkalang-syntax -p cirkalang-resolve -p cirkalang-elab -p cirkalang-check -p cirkalang-lower -p cirka`・
      `cargo test -p cirka-integration --test workspace --test cirkalang` が通る
- [ ] `AGENTS.md` に変更がない
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 指示とレビューの結果は `docs/artifacts/agy-handoff/phase1-2-instructions.md` (git 管理外)。
