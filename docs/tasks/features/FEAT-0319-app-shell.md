# FEAT-0319: `sh` ベースのシェル `cirka-sh` (`apps/shell/`) (Phase 3B-1)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0326
- 設計: [18-apps.md](../../design/18-apps.md)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3B のアプリ。GUI を待たずに、`Std.Os`・`Std.Fs`・`Std.Process`・`extern "C"` と v2 構文だけで書く、POSIX `sh` に倣ったシェル。

## 作業内容

- [x] 構文解析: 単純なコマンド・引用・パイプライン (`|`)・リダイレクト (`<` `>` `>>` `2>&1`)
- [x] 環境変数の展開 (`$VAR`・`$?`) と `export`
- [x] 組込みのコマンド: `cd` `pwd` `exit` `echo` `env`
- [x] 外部のコマンドの実行と終了コード
- [x] 非対話の `-c` 実行・スクリプトの実行・対話のプロンプト

## 受け入れ条件

- [x] 自動の統合テスト (`-c` とスクリプト) が CI で通り、リーク 0
- [x] `cirka fmt --check` と `cirka lint` が通る
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 実装: `apps/shell/` (設計は 18-apps.md §2、ADR-300・301)。字句・構文解析 (`Shell.Parse`)・展開と状態 (`Shell.State`)・組込み (`Shell.Builtin`)・実行 (`Shell.Exec`)・FFI (`Shell.Sys`)。
- ケースは `apps/shell/tests/cases/` (75 件)。`env_builtin` と `env_prefix_builtin` は環境の全体を出すので、`.stdout` がまだない (bless で作る。`memcheck: skip`)。
- 書いたときは、この環境でビルドしていない (GitHub CI がビルドと検査をする)。CI の結果を受けて直す。受け入れ条件のチェックは、CI が通ってからつける。
- 限界は 18-apps.md §2.6 (バックグラウンド・サブシェル・コマンド置換・制御構文・ジョブ制御はない)。


- 修正の 1 回目 (レビューと CI): `|`・`&&`・`||` の後の改行、126/127 の区別、`#!` のない実行ファイル、値のない `export`、大きな組込みの出力 (`O_TMPFILE`)、`n>&m` の検査。
- 2026-12-25: Phase 3 の統合の候補 (BUG-0213・0214・0220 の修正と、エディタ・チェスとソリティア・シェルと電卓) の GitHub CI の全体の実行で CI の項目を確かめ、feat/phase3 に統合した。
