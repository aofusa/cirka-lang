# FEAT-0310: CirkaLang の Linter (`cirkalang-lint` と `cirka lint`)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2 第二段階 (CirkaLang v0.1.0 以降)
- 優先度: P1
- 依存: FEAT-0307
- 設計: [01-architecture.md](../../design/01-architecture.md), [12-cirkalang.md](../../design/12-cirkalang.md)

## 概要

CirkaLang のソースを静的に調べ、未使用の定義や冗長な書き方を警告する Linter を用意する。AI エージェントが 1 ターンで直せるように、
各警告に適用できる修正案 (`suggestions`) を付ける。安全な修正は `cirka lint --fix` で自動に適用する。

追加の要求 (Antigravity、2026-12-20) による。Phase 2A の Lane B。

## 作業内容

- [ ] クレート `crates/cirkalang-lint` を作る
  - 依存してよいのは `cirka-diagnostics`・`cirkalang-syntax`・`cirkalang-resolve`・`cirkalang-elab`・`cirkalang-check` だけ。外部クレートは使わない
  - `tests/workspace.rs` の `dependency_direction` に `LINT_DEPS` を追加し、`01-architecture.md` を更新する
- [ ] 基盤 (P2A-L1)
  - ルール・コード・修正案 (`suggestions`)・修正の適用 (fix engine)・警告の抑止の仕組み
- [ ] 初期のルール (P2A-L1)
  - 未使用の import
  - 未使用のローカル束縛
  - 未使用の非公開定義
  - 変数のシャドウイング
- [ ] 追加のルール (P2A-L1b)
  - 到達できない分岐と冗長なパターン
  - 自明な、または重複した `refined` / `requires`
  - 不要な括弧
  - 冗長な `do`
- [ ] CLI (P2A-L2)
  - `cirka lint [--fix] [--error-format=human|json] <file|pkg>`
  - `lib/cirkalang/` と `bench/` のソースに適用して確かめる

## 受け入れ条件

- [ ] `lib/cirkalang/` と `bench/` のソースに対して、偽陽性 0・パニック 0 である
- [ ] JSON の出力の修正案を、1 回の操作で適用できる
- [ ] テストを追加し `scripts/ci.sh` が通る (CI で確認する)

## メモ

Phase 2A Lane B。外部クレートは使わない。
