# FEAT-0320: 電卓 `cirka-calc` (`apps/calc/`) (Phase 3B-1)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0326
- 設計: [18-apps.md](../../design/18-apps.md)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3B のアプリ。四則・括弧・単項演算・変数・数学関数を扱う電卓。整数の除算のゼロは、契約か洗練型で検知する。

## 作業内容

- [x] 式の字句・構文解析と評価 (優先順位・結合・単項演算)
- [x] 変数への代入と参照・数学関数
- [x] 精度の扱い (多倍長の整数か有理数など、設計書に書く)
- [x] 整数の除算のゼロの検知 (契約・洗練型を使う)
- [x] CLI (引数の式) と REPL

## 受け入れ条件

- [ ] CLI と REPL のテストが CI で通り、リーク 0
- [ ] `cirka fmt --check` と `cirka lint` が通る
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 実装: `apps/calc/` (設計は 18-apps.md §3、ADR-302・303)。多倍長の自然数 (`Calc.Nat`) と有理数 (`Calc.Rat`) を CirkaLang で書いた。
- 0 による除算: 肢の演算は `divNZ`・`modNZ` と `refined` の除数で静的に示し (Z3)、利用者の式の除算は `Maybe` で調べて誤りにする。
- 書いたときは、この環境でビルドしていない (GitHub CI がビルドと検査をする)。Z3 での証明は CI が初めて走らせる。CI の結果を受けて直す。受け入れ条件のチェックは、CI が通ってからつける。


