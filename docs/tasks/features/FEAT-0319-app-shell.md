# FEAT-0319: `sh` ベースのシェル `cirka-sh` (`apps/shell/`) (Phase 3B-1)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0326
- 設計: [18-apps.md](../../design/18-apps.md)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3B のアプリ。GUI を待たずに、`Std.Os`・`Std.Fs`・`Std.Process`・`extern "C"` と v2 構文だけで書く、POSIX `sh` に倣ったシェル。

## 作業内容

- [ ] 構文解析: 単純なコマンド・引用・パイプライン (`|`)・リダイレクト (`<` `>` `>>` `2>&1`)
- [ ] 環境変数の展開 (`$VAR`・`$?`) と `export`
- [ ] 組込みのコマンド: `cd` `pwd` `exit` `echo` `env`
- [ ] 外部のコマンドの実行と終了コード
- [ ] 非対話の `-c` 実行・スクリプトの実行・対話のプロンプト

## 受け入れ条件

- [ ] 自動の統合テスト (`-c` とスクリプト) が CI で通り、リーク 0
- [ ] `cirka fmt --check` と `cirka lint` が通る
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ


