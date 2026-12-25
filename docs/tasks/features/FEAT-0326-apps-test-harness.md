# FEAT-0326: `apps/` と `selfhost/` のテストの仕組み (ビルド・整形と Linter の検査・リークの検査) と CI

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P0
- 依存: FEAT-1036, FEAT-0310, FEAT-0307
- 設計: [18-apps.md](../../design/18-apps.md)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の共通の土台。`apps/` と `selfhost/` の CirkaLang のプロジェクトを、CI でビルドし、`cirka fmt --check` と `cirka lint` を通し、決めた入力で動かして出力・終了コード・書いたファイルを期待と比べる。実行は `CIRKA_LEAK_CHECK=1` でリーク 0 を求める。
アプリとセルフホストの各単位は、この仕組みにテストを足すだけにする。

## 作業内容

- [x] テストの形式 (引数・標準入力・期待する標準出力と終了コード・作業ディレクトリに書くファイル) と置き場所を決め、18-apps.md の共通の節に書く
- [x] ハーネス (Rust の統合テスト): プロジェクトを見つけてビルドし、整形・Linter を検査し、各テストを実行する
- [x] CI のシャードへの割り当て (同時のジョブは全レーンの合計で 6 まで)
- [x] 見本のプロジェクト 1 つで、成功・失敗 (出力の違い・リーク・整形の違反) を確かめる

## 受け入れ条件

- [x] ハーネスのテスト (成功と、各種の失敗の検出) が CI で通る
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 実装 (2026-12-25、コミットは `feat/p3-harness`): ハーネスは `tests/apps.rs` (テスト `apps`・`apps_harness_units`・`apps_harness_selftest`・`apps_harness_machinery`)、見本は `tests/apps-harness/{ok,bad_format,bad_lint,bad_stdout,leak}/`。CI のシャード `apps` (60 分、`env-checks` と `test apps`) を `scripts/ci-plan.py` に足し、`tests/cross_build.rs` のシャード数 (8 → 9)・`ci.yml` の見出し・`ci-plan.py` の説明・10-testing.md §6.1 を合わせた。形式は 18-apps.md §1.2、設計判断は ADR-291 (形式)・ADR-292 (項目の名前・シャード・自己テスト)。
- **CI は未実行** (この環境ではビルドしない)。受け入れ条件の 2 つ目 (CI で通る) は、`ci-shards: apps` と `misc` (`cross_build.rs`)・`unit` の結果を見て確かめる。CirkaLang の見本は、手元で整形・Linter を通せず、`cirka fmt` の出力に合わせて手で書いた。整形の差や Linter の警告が出たら、`ok#fmt`・`ok#lint` などの失敗の差分から直す。
- 契約 (harness-format.md) からの変更:
  - プロジェクトの探索で、プロジェクトの `tests/` の中は探さない (入力用のパッケージの `cirka.toml` がプロジェクトとして検査されないように)。契約の「`_build`・`target`・隠しディレクトリを飛ばす」への追加で、`tests/` の外の入れ子のプロジェクトは契約どおり見つかる。
  - `.stdout`・`.stderr` は UTF-8 の文字列として読んで比べる (`run_with_stdin_timeout` が文字列で返す)。`.files/` はバイト列のまま比べる。
  - valgrind の実行は、エラー 0 に加えて、終了コードと標準出力が debug の実行と同じことを求める。
  - 項目の名前: `<プロジェクト>#fmt|#lint|#test|#build|#cases` と `<プロジェクト>/<ケース>`。`#cases` は、持ち主のないケースのファイルとライブラリの `tests/cases/` を検出する (契約にない追加)。
- 整形・Linter の解決: `cirka fmt` も `cirka lint` も、各ファイルについて最も近い `cirka.toml` を探して依存を解く (`fmt::workspace_of`、`lint_file`)。`src/` を渡せば path の依存がある app でも解ける。プロジェクトのディレクトリを渡す必要はない。
- リークを故意に起こす方法: `tests/cirkalang/test/v2/leak.cirka` と同じく、`extern "C"` の `"wrapper"` で作ったコールバックを解放しない。見本 `leak` が使い、debug ランタイムが `cirka: 1 objects leaked` を出す。ケースの規則 (リークは `.stderr` に書いても失敗、bless でも失敗) は、偽のプログラムの shell スクリプトでも確かめる。
- bless が要る期待のファイル: なし (見本の期待はすべて手で書いた。`bad_stdout` は bless の動きを確かめるために、自己テストが作業ディレクトリの写しを bless する)。
- Windows・macOS: テストの一覧 (`ci-cross: windows-tests`、Mac の一覧) は CirkaLang のプログラムで、cargo のテストバイナリを作らないので、新しいテストバイナリで変わらない。テスト自体は Linux 以外でスキップの行を出して通る (`[apps] skipped …`)。
- 後続の単位へ: `selfhost/` の入口は、契約どおり `src/Main.cirka` (`module Main`) でなければ app と見なされない (ファイル名の大文字・小文字で、`src/main.cirka` はライブラリ扱い)。
- 修正の回 (CI 実行 51813668231 とレビューの後):
  - `apps_harness_machinery` に `src/Main.cirka` (空) を足した (app でないとケースの検査が早く返っていた)。
  - リークの注記を直した: `exit`・panic も終了時にリークを数える (`exit` は `main` の最後に 1 回、ほかをすべて解放して呼ぶ)。`cirka: leak check skipped` もリークと同じく失敗 (bless しない)。
  - シグナルで終わったプログラム (終了コード 128 以上) は、`.opts` の `signal: ok` がなければ失敗で bless しない。valgrind は終了コードに関わらず `==PID==` の行 (`Warning:` を除く) があれば失敗。`VALGRIND_LIB` は valgrind の実行にだけ渡す。
  - プレースホルダ `${RUNTIME_DIR}` (`CIRKA_RUNTIME_DIR` の形のディレクトリ) と `${CLANG}`。戻すのはパス全体と一致するものだけ (`/work` で `/workspace` を壊さない)。
  - `lib/` があれば `cirka fmt --check` (bless では整形)。`#cases` はファイルとディレクトリの種類の違いを拒否する。
  - CI の禁止スキップに `memcheck skipped` を足した。ドキュメントは `ci-shards: lint,apps`。
  - bless の実行では、自己テストが見本 (`bad_format` 以外) の `src/` を整形する。
- 修正の回 2 (2 回目のレビュー):
  - 異常終了の判定を直した: シグナルで死んだ (`ExitStatus::signal()`) か、ランタイムの致命的なメッセージ (`stack overflow` (終了コード 2)・`segmentation fault`・`out of memory`・`internal error: …` など。`io::fatal`) が標準エラーにあれば失敗で、bless しない。128 以上の終了コードはただのコード。許すのは `.opts` の `signal: ok`。
  - `${CLANG}` はハーネスの `PATH` から探した絶対パス。見つからなければ、使うケースだけが明確なメッセージで失敗する。
  - valgrind は `-q` なしで動かし、`ERROR SUMMARY: N errors` を読む (警告の続きの行で失敗しない)。
  - bless の実行で、`ok` の見本の期待のファイルも書く。
- 完了 (2026-12-25): GitHub CI の全シャードの実行 51818932415 (修正の回 1 の a685c37b) と、修正の回 2 (bdd40ad9。`tests/apps.rs`・文書・チケットだけを変える) の lint・apps・misc の実行 51819901603 がともに成功。自己テスト (`apps_harness_units`・`apps_harness_selftest`・`apps_harness_machinery`) は成功と各種の失敗 (出力の違い・リーク・整形・Linter・異常終了・valgrind) の判定を確かめた。`feat/phase3` へ統合した。
