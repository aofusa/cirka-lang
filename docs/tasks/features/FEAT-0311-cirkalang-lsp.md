# FEAT-0311: CirkaLang の Language Server (`cirkalang-lsp` と `cirka lsp`)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2 第二段階 (CirkaLang v0.1.0 以降)
- 優先度: P1
- 依存: FEAT-0307, FEAT-0310
- 設計: [01-architecture.md](../../design/01-architecture.md), [12-cirkalang.md](../../design/12-cirkalang.md)

## 概要

エディタから CirkaLang の診断・型の表示・定義へのジャンプ・整形・修正を使えるように、Language Server Protocol のサーバを用意する。
リント (FEAT-0310) の修正案は、コードアクションとして出す。

追加の要求 (Antigravity、2026-12-20) による。Phase 2A の Lane C。

## 作業内容

- [ ] クレート `crates/cirkalang-lsp` を作る
  - 使ってよいのはフロントエンドのクレートと `cirkalang-fmt`・`cirkalang-lint`。共通基盤のクレートは LSP に依存しない
  - `tests/workspace.rs` の `dependency_direction` に `LSP_DEPS` を追加し、`01-architecture.md` を更新する
  - JSON-RPC 2.0 を stdio 上で、`cirka-diagnostics` の JSON の基盤を使って自前で実装する。外部クレートは使わない
- [ ] 基盤と診断 (P2A-S1)
  - `initialize` / `initialized` / `shutdown` / `exit`
  - `textDocument/didOpen` / `didChange` / `didSave` / `didClose`
  - `textDocument/publishDiagnostics` (構文・名前解決・型・検証・リントの診断をまとめる)
- [ ] エディタ支援 (P2A-S2)
  - `textDocument/hover` (型・多重度・洗練述語・契約)
  - `textDocument/definition`
  - `textDocument/documentSymbol`
  - `textDocument/formatting` (`cirkalang-fmt`)
  - `textDocument/codeAction` (診断の `suggestions` から)
- [ ] CLI: `cirka lsp`

## 受け入れ条件

- [ ] 不完全な入力・不正な UTF-8・切り詰められたソースでパニックしない
- [ ] stdio 経由の JSON-RPC の自動の統合テストが通る
- [ ] テストを追加し `scripts/ci.sh` が通る (CI で確認する)

## メモ

Phase 2A Lane C。FEAT-0310 のリントが入ってから、診断とコードアクションに接続する。
