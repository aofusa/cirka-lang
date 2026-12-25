# FEAT-0052: 遠隔検証スクリプト (scripts/remote.sh)

- 状態: done
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P2
- 依存: FEAT-0002
- 設計: [15-gpu-and-remote.md](../../design/15-gpu-and-remote.md)

## 概要

`.env` の接続先 (`CIRKA_REMOTE_*`) を読み、遠隔ホストの作業ディレクトリへの同期・ビルド・実行・結果回収を行う。接続先の実際の値は git に入れない。

## 作業内容

- [x] check / sync / build / run / fetch (`scripts/remote.sh`、`--dry-run` つき)
- [x] macOS は rsync、Windows は scp + tar
- [x] 変数が空ならスキップ
- [x] 作業ディレクトリ外を変更しない安全策 (WORKDIR の規則・固定名の削除だけ。ADR-240)
- [x] 偽の ssh / rsync / scp を使うテスト (`tests/remote_script.rs`、`misc` の区画。ADR-241)
- [x] `scripts/env.sh` に `CIRKA_ENV_FILE` の上書きを追加し、`.env.sample` と 15 §3.3 に書いた

## 受け入れ条件

- [x] 両ホストで check と sync が動く (利用者の環境で確認。2026-12-24)
- [x] リポジトリ内に実際のホスト名・パスが含まれないことを確認 (`repository_files_name_no_host_or_path` は変数名以外の形を検査する。本物の値との照合は、コミット前の走査で行った)
- [x] テストを追加し `scripts/ci.sh` が通る (CI 51688146816、999c4ac: cargo 1373 成功・0 失敗・9 無視、ハーネス 2615・0・20)

## メモ

- 実装: `scripts/remote.sh`。`source` すると関数だけを定義する (ガードを直接テストできる)。コマンドの形と規則は [15-gpu-and-remote.md](../../design/15-gpu-and-remote.md) §3.3、判断は ADR-240・241。
- 同期は追加と上書きだけ (ADR-240)。git から消したファイルが遠隔に残って困るときは、遠隔の作業ディレクトリを手で消してから `sync` し直す。(ラウンド 6 で、前の同期のうち消えたファイルを消すように変えた。BUG-0178、ADR-272)
- 遠隔のコマンドの形 (特に Windows の `cmd /c "..."` の引用と、`tar`・`scp` の相対パス) は、実際のホストでしか確かめられない。
  利用者の環境で `scripts/remote.sh <mac|win> check` → `sync` の順に実行し、その結果をここに記録する (状態は `done` にしない)。
- 実機の結果 (2026-12-24、主セッション): `check` は両方で成功した。macOS は uname・cargo/rustc 1.99.1・Apple clang 17・git が出て、同期の前は "workdir: absent"。
  Windows は `ver`・cargo/rustc 1.99.1・git・bsdtar 3.8.9 が出て、clang は入っていない。`sync` は両方で成功した (追跡 3902 ファイル。macOS 24 秒、Windows 59 秒)。同期のあとの `check` は "workdir: present"。
  macOS のディスクは 95% 使用済みで、空きは約 10 GB。
- 実機で分かったこと (ラウンド 2 で直した): 日本語の Windows では `dir` の要約に "bytes free" が出ず空きの行が消えた (PowerShell に変更)、
  cmd.exe のメッセージは CP932 で返る (`chcp` は ssh 越しには効かないと分かり、ラウンド 3 で外した)。
- レビューの指摘 (ラウンド 2 で直した): Windows の `run`・`build` の引数が外側の cmd.exe で引用の外に出る問題 (`& | < > ( )` を拒否)、終了コードの説明、`ServerAliveInterval`、
  macOS の `fetch` が遠隔のシンボリックリンクを持ち込む問題 (`rsync -rt`)、一時ディレクトリを INT・TERM でも消す。
- `put <ファイル...>` を追加した (クロスビルドしたバイナリを `_remote/in/` へ送る。P2C-4 の遠隔の動作確認用)。
- ラウンド 2 の実機の結果 (2026-12-24、主セッション): macOS は `run`・`fetch` (リンクなし)・`put` と `run cat` が動いた。Windows も `run`・`fetch`・`put` と `run type` が動いた。
  **Windows の sshd の既定のシェルは PowerShell 7 だった** (`check` のレジストリの行)。ラウンド 2 までは、PowerShell が解釈する文字を含むコマンドがなかったので動いていただけで、
  `$(...)` を含む引数は cmd.exe の前に PowerShell のコードとして動き、空白を含む引数は引用が壊れる。空きの行と `free bytes:` が出なかったのは、ロケールではなく cmd.exe の文法 (`if ... else (...) & ...` は `else` の後ろがすべて else の枝に入る) が原因だった。
  `chcp 65001` は ssh 越しには効かず (cmd.exe のメッセージは CP932 のまま)、`&&` で後続の門にもなっていた。
- ラウンド 3 で直した: Windows の行をどちらのシェルでも同じ意味にした (引数は英数字と `. _ / : = , + @ \ -` だけ・内側の `"` と `$` とバッククォートなし。全 Windows コマンドの行で検査)、`if` 全体を括弧で囲み空きの行を必ず出す、`chcp` を外した、
  Windows の `fetch` は `in/` を除いた tar を作って受ける、`put` が Windows のデバイス名を拒否する、`fetch` の失敗の終了コードの説明を直した。
- ラウンド 3 の実機の結果 (2026-12-24、主セッション): `win check` の空きの行は動いた (`free bytes:` と数字)。DefaultShell の行も出た。cmd.exe のメッセージは CP932 のまま。
  `$x` と空白を含む引数は、ローカルで終了コード 1 で拒否され、何も送られなかった。`win put` のあとの `win fetch` で `in/` は戻らなかった。
  ただし **fetch の tar が自分自身を含んでいた** (`_remote/` の中に作ったため。bsdtar は終了コード 0 で、`cirka-fetch.tar` が回収先に入った)。
- **事故 (作業ディレクトリの外への書き込み)**: `win run cargo --version` が、作業ディレクトリの `rust-toolchain.toml` が固定した版を、利用者の rustup のホームに自動インストールした
  (ホストの既定の名前は `stable` で版は同じだが、名前が違うため)。AGENTS.md の「作業ディレクトリの外を変更しない」に反する。主セッションが取り除き、`dir` で元の状態に戻ったことを確かめた。
  以後の rustup・cargo の呼び出しも同じことを起こし、`rustup toolchain list` のような rustup の副コマンドでも起きる。
- ラウンド 4 で直した: `build`・`run` は `RUSTUP_HOME`・`CARGO_HOME` を `<WORKDIR>/_remote/` の中に設定し、固定された版を明示的にそこへ入れる (cargo などを実行するときだけ)。`check` は `RUSTUP_AUTO_INSTALL=0`。
  `fetch` の tar は作業ディレクトリの直下に作り、`./in`・`./rustup`・`./cargo` を先頭から照合して除き、展開の前に `tar -tvf` で調べる。`del` の失敗は警告にする。ヘッダに両方の tar の削除を書いた。
  初回のビルドは固定された版を `_remote/rustup` にダウンロードする (数百 MB)。
- ラウンド 4 の実機の結果 (2026-12-24、主セッション): 隔離は効いた。ホスト自身の `.rustup`・`.rustup\toolchains`・`.rustup\update-hashes`・`.cargo` の一覧と `settings.toml` の時刻は、`win run cargo --version` の前後で同じだった。
  引数なしの `rustup toolchain install` は動き (rustup 1.28 以降)、固定された版が `<WORKDIR>\_remote\rustup` に入った (ダウンロードを含めて 54 秒)。
  ただしコマンドは終了コード 1 で失敗した: `error: rustup is not installed at '<WORKDIR>\_remote\cargo'`。ユーザーの `.cargo\bin` の `cargo.exe` (rustup のプロキシ) は、`CARGO_HOME` が自分のインストール先以外を指すと動かない。
  fetch の tar の `--exclude=./in --exclude=./rustup --exclude=./cargo` は、実機の bsdtar 3.8.9 で先頭から照合されることを確かめた (`in/`・`rustup/`・`cargo/` のメンバーは出ない)。
- ラウンド 5 で直した: `build`・`run` はプロキシを使わず、ツールチェーン自身の `bin` (`_remote/rustup/toolchains/<channel>-<triple>/bin`) を `PATH` の先頭に置く。チャンネルは `rust-toolchain.toml` から読んで `[0-9A-Za-z._-]+` に限る。
  インストールはそのツールチェーンの cargo が無いときだけ。`build`・`run` は `RUSTUP_AUTO_INSTALL=0` も設定する。macOS のインストールの出力もログに入る。
  `fetch` は、tar の作成か転送が失敗したときも、作業ディレクトリの部分的な `cirka-fetch.tar` を消す。
- ラウンド 5 の実機の結果 (2026-12-24、主セッション): `win run cargo --version` と `win run rustc --version` は、ツールチェーン自身の `bin` から 1.99.1 を出し、終了コード 0 だった (ダウンロードなし、各 7〜8 秒)。
  ホスト自身の `.rustup`・`.rustup\toolchains`・`.rustup\update-hashes`・`.cargo` の一覧と `settings.toml` の時刻は、実行の前後とラウンド 4 の前とで同じだった。
  `win put` のあとの `win fetch` は `in/`・`rustup/`・`cargo/`・`cirka-fetch.tar` を持ち帰らず、ホストにも tar は残らなかった。`win check` (空き約 192 GB) と `mac run uname -srm` (Darwin 24.5.0 arm64) も動いた。
- 残した指摘 (ラウンド 5 の後続レビューの minor): 単一引用符の `channel = '...'` は読めない (チャンネルの行がないという診断になる)。tar を作る前に失敗すると `del` が余計な警告を出す。インストールのあとに、そのツールチェーンの cargo があるかを確かめない (ARM64 の Windows などで名前が合わないと、毎回インストールしてプロキシに落ちる)。
- 2026-12-25: CI と実機の再確認のあとに閉じた。
- ラウンド 6 (2026-12-25、BUG-0176・BUG-0177・BUG-0178): 実機で、利用者の rustup が初回のインストールを行い `~/.cargo/bin` の時刻を変えたこと、一時ファイルが作業ディレクトリの外に出ること、`sync` が古い `sys.rs` を残して macOS のビルドを壊したことが分かった。
  直したこと: 非公開の rustup (SHA-256 を照合した `rustup-init` を `_remote/cargo/bin/rustup` に置く。インストーラは実行しない)、`PATH` から `.cargo/bin` を除く、`check` はプロキシを実行しない、`TMPDIR`・`TEMP`・`TMP` を `_remote/tmp` に、`fetch` は `tmp/` を除く、
  `sync` は `_remote/synced.lst` で前の同期のうち消えたファイルを消す (検査つき)。Windows の引用符が要る手順は、`sync` が書く `_remote\cirka-sync.cmd`・`_remote\cirka-toolchain.cmd` に入れた。詳細は 15 §3.3 と各 BUG。
  ラウンド 6 の 2 回目 (独立したレビューの指摘、ADR-272): macOS の `sync` がヒアドキュメント (bash 3.2 は `$TMPDIR` か `/tmp` に書く) で一覧を送っていたので、一覧は rsync で送り、作業ディレクトリに入る macOS のスクリプトはすべて `cd` の直後に `TMPDIR` を設定する。
  Windows は 2 つのバッチファイルで遅延展開を無効にし、行は `cmd /d /v:off /c`、検査は `! % ^` を拒否する。Windows も親のディレクトリのリンク (ジャンクション) を調べ、消せなかったファイルがあれば古い一覧を残す。
  SHA-256 は PowerShell ではなく certutil で求め、`rustup-init` は `_remote/tmp` に取り、`minimal` の profile で入れる。ASCII 以外や `~` と数字を含む古いパスは消さずに報告し、Windows のデバイス名の要素は拒否する。
  この修正の前に同期したホストに残る古いファイルは、15 §3.3 の手順で手で消す。macOS の `crates/cirka-runtime/src/sys.rs` は主セッションが 2026-12-25 に手で消した。
  (`check` の Windows の空きを PowerShell で出していた件は、ラウンド 7 で直した。)
  実機の確認 (主セッション) は未了: 強制した初回のインストールの前後での利用者の `~/.rustup`・`~/.cargo`・`~/.cargo/bin` の時刻、macOS の `$TMPDIR` の一覧、レジストリの遅延展開と AutoRun、`TMPDIR` を設定したビルド、名前を変えたファイルを挟んだ 2 回の `sync`。
- ラウンド 7 (2026-12-25、後続のレビューの指摘、ADR-272、BUG-0176・BUG-0177・BUG-0178): ラウンド 6 の 2 回目の 8 項目は直っていた。残りを直した。
  - Windows の `check` は PowerShell を起動しない。空きは cmd.exe の `dir /-c /a:d` の出力をそのまま出す (最後の行。言語に依存するので解析しない)。すべての Windows の行とバッチファイルに `powershell`・`pwsh` がないことをテストで調べる。
  - macOS の `check` は `/usr/bin/clang`・`/usr/bin/git` (xcrun のシム) を呼ばず、`xcode-select -p` の開発者ディレクトリの実体をパスで呼ぶ。`build`・`run` のシムは変えない (実機の測定のあとで判断する)。
  - 検査に外れた古いパス (`aux.rs`・`a!b`・`p%q` など) は `sync` を止めず、報告して新しい一覧に残す。`docs/artifacts/` は大文字小文字を区別せずに比べる。
  - Windows の `curl.exe` は `--ssl-no-revoke`、`build`・`run` は `CARGO_HTTP_CHECK_REVOKE=false` (CryptnetUrlCache を避ける。完全性は SHA-256 と `Cargo.lock` が守る)。
  - スクリプトでは防げない副作用 (ログインシェルの起動・trustd・ウイルス対策・xcrun のキャッシュ) を 15 §3.3 に書いた。確かめる前後のコマンドもそこにある。
  - 実機の確認 (2026-12-25、主セッション): 15 §3.3 の「実機での確認」のとおり。BUG-0176〜0178 を done にした。
