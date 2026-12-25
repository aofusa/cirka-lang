# BUG-0177: remote.sh の build・run が作業ディレクトリの外に一時ファイルを作る

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0052 の実機の確認 (2026-12-25、`scripts/remote.sh` の 999c4ac)
- 関連: FEAT-0052, BUG-0176, BUG-0178

## 現象

`build` と `run` は `TMPDIR` (Windows は `TEMP` と `TMP`) を OS の既定のままにしていた。cargo・rustc・リンカ・clang・xcrun は、そこ (作業ディレクトリの外) に一時ファイルを書く。
また macOS の前置きは、利用者の `$HOME/.cargo/bin` を `PATH` の先頭に置いていた。ツールチェーンの `bin` が覆わないプロキシは、利用者のものが使われた。

## 再現手順

```sh
scripts/remote.sh --dry-run mac build    # TMPDIR を設定していない。PATH の先頭が $HOME/.cargo/bin
scripts/remote.sh --dry-run win build    # TEMP・TMP を設定していない
```

## 期待される動作

`build` と `run` の一時ファイルは `<WORKDIR>/_remote/tmp` に入る。`fetch` はそれを持ち帰らない。

## 原因

一時ファイルの場所を設定していなかった。

## 修正

- [x] 回帰テストを追加 (`tests/remote_script.rs`: `temporary_files_stay_in_the_work_directory`・`no_cargo_bin_of_the_owner_in_path`・`fetch_writes_only_under_the_artifacts_directory`)
- [x] 修正 (`scripts/remote.sh`)
  - macOS: `mkdir -p _remote/tmp` と `TMPDIR="$PWD/_remote/tmp"`。Windows: `set TEMP=...\_remote\tmp&& set TMP=...\_remote\tmp&&` と `(if not exist _remote\tmp mkdir _remote\tmp)`。
  - `fetch` は `tmp/` も除く (macOS `--exclude=/tmp/`、Windows `--exclude=./tmp`)。
  - `PATH` の `.cargo/bin` は BUG-0176 で除いた。Homebrew の `bin` (`/opt/homebrew/bin`・`/usr/local/bin`) は、Homebrew にしかない道具 (macOS の移植の実行テストで使う LLVM の clang、Vulkan SDK の道具) のために残し、システムの項目の後ろに置いた。
  - `remote.sh` の使い方と 15 §3.3 に、`run` で起動したプログラムは今もどこにでも書けると書いた。`/tmp` などに書く実行テストはホストで実行しない。

- [x] 2 回目 (独立したレビューの指摘、ADR-272)
  - macOS の `/bin/sh` (bash 3.2) は、ヒアドキュメントを必ず `$TMPDIR` か `/tmp` の一時ファイルに書く。`sync` は約 165 KB の新しい一覧をヒアドキュメントで送っていたので、作業ディレクトリの外にファイルを作っていた。
  - 作業ディレクトリに入る macOS のスクリプトは、すべて `cd` の直後に `_remote/tmp` を作り、`TMPDIR` をそこに向ける。それより前にヒアドキュメントを置かない。
  - 新しい一覧は、ほかのファイルと同じ `rsync` で `_remote/synced.new` に送る。`check` にはヒアドキュメントを置かない (何も作らない)。
  - テスト: `mac_scripts_write_no_temporary_file_outside_the_work_directory` (すべてのサブコマンドの macOS のスクリプトを調べ、`TMPDIR` の行より前の `<<` と、`check` の `<<` を失敗にする)。

- [x] 3 回目 (後続のレビューの指摘、ADR-272)
  - macOS の `check` は `/usr/bin/clang`・`/usr/bin/git` を呼ばない。これらは xcrun のシムで、`xcrun_db` を `getconf DARWIN_USER_CACHE_DIR` や `getconf DARWIN_USER_TEMP_DIR` (`$TMPDIR` ではない) に書きうる。
    `xcode-select -p` (リンクを読むだけ) で開発者ディレクトリを求め、`<dir>/usr/bin/clang` か `<dir>/Toolchains/XcodeDefault.xctoolchain/usr/bin/clang`、`<dir>/usr/bin/git` の実体を、パスで直接呼ぶ。どちらも無ければそう出し、シムには落とさない。
  - Windows の `check` は PowerShell を起動しない (`dir /-c /a:d` をそのまま出す)。PowerShell の最初の起動は `%LOCALAPPDATA%` にキャッシュを書きうるため。
  - `build`・`run` の macOS のシムは、今回は変えない。実機で `build` の前後に `getconf DARWIN_USER_CACHE_DIR` と `getconf DARWIN_USER_TEMP_DIR` の一覧を取り、書くと分かれば次のラウンドで直す。
  - テスト: `check_changes_nothing` (macOS は `xcode-select -p` とパスの呼び出しだけで、`clang`・`git`・`cc`・`xcrun` を名前で呼ばない。Windows の行に `powershell`・`pwsh`・`for /f` がない)・`windows_lines_mean_the_same_under_cmd_and_powershell` (すべての Windows の行と 2 つのバッチファイルを走査)。

## メモ

- 利用者が `run` で起動するプログラム自身の書き込みは、この修正では防げない (`TMPDIR` を使わずに `/tmp` に直接書くものなど)。
- CI: `misc` の区画が 25a2c35e で成功した。
- 2026-12-25 (実機の確認、主セッション): 15 §3.3 の「実機での確認」のとおり。 macOS の `build` (リンクを含む) の後、`_remote/tmp` の外の利用者の一時・キャッシュのディレクトリに、`remote.sh` による変化はなかった (OS の常駐プロセスの変化だけ)。
