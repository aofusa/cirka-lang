# BUG-0176: remote.sh の初回のインストールで利用者自身の rustup が動く

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0052 の実機の確認 (2026-12-25、`scripts/remote.sh` の 999c4ac)
- 関連: FEAT-0052, BUG-0177, BUG-0178

## 現象

`_remote/rustup` にツールチェーンがない状態で `scripts/remote.sh mac run cargo --version` を実行すると、`rustup toolchain install` が動いた。
`PATH` が `rustup` を利用者自身の `~/.cargo/bin/rustup` に解決した (`RUSTUP_HOME`・`CARGO_HOME` は `_remote` の中)。

- 固定された版は `_remote/rustup` に入った。そのあと終了コード 1 で `error: rustup is not installed at '<WORKDIR>/_remote/cargo'` が出て、`set -e` で行が止まった。2 回目は、インストールが飛ばされるので動いた。
- インストールの間に、利用者の `~/.cargo/bin` のディレクトリの更新時刻が、インストールの時刻に変わった。中の各項目の作成・更新・変更の時刻は古いままなので、そこで何かのファイルが作られて消えた可能性が高い (作業ディレクトリの外への書き込み)。
- Windows でもラウンド 5 で同じ経路のインストールが動いた。一覧は変わらなかったが、ディレクトリの時刻は比べていない。
- `check` も、利用者の `cargo`・`rustc` (rustup のプロキシ) を実行していた。

## 再現手順

```sh
# 遠隔の作業ディレクトリの _remote/rustup と _remote/cargo を消してから
scripts/remote.sh mac run cargo --version
```

## 期待される動作

利用者の rustup とプロキシは、どのコマンドの行でも名前を出さず、`PATH` からも解決されない。インストールは作業ディレクトリの中の rustup だけで行う。

## 原因

`build`・`run` のインストールが `rustup` を名前で呼び、`PATH` の先頭に利用者の `$HOME/.cargo/bin` (Windows は `%USERPROFILE%\.cargo\bin`) を置いていた。
利用者のシェルの起動ファイルや Windows の利用者の `PATH` も、`.cargo/bin` を `PATH` に入れる。rustup は `CARGO_HOME` が自分のインストール先と違うと拒否するが、その前に自分のディレクトリに触れた。

## 修正

- [x] 回帰テストを追加 (`tests/remote_script.rs`: `the_private_rustup_is_downloaded_and_checked`・`no_cargo_bin_of_the_owner_in_path`・`check_changes_nothing`・`rust_state_stays_in_the_work_directory`)
- [x] 修正 (`scripts/remote.sh`)
  - インストールが要るときだけ、ホストの triple の `rustup-init` (Windows は `rustup-init.exe`) を `https://static.rust-lang.org/rustup/dist/<triple>/` から `_remote/` に取り、公開された `.sha256` と比べる (違えば実行せずに消して終了コード 1)。
    macOS は `curl` と `shasum -a 256`、Windows は `curl.exe` と PowerShell の `Get-FileHash` (2 回目で certutil に変えた)。
  - 合えば `_remote/cargo/bin/rustup` (`rustup.exe`) に移し、`rustup set auto-self-update disable` と `rustup toolchain install` をその絶対パスで実行する。インストールのあとにそのツールチェーンの `cargo` があるかを確かめる。
  - `PATH` から `.cargo/bin` で終わる項目を除く (macOS はスクリプトで、Windows は `%PATH:\.cargo\bin=\.cargo\bin\cirka-remote-unused%` で存在しないディレクトリに向ける)。ツールチェーンの `bin` と `_remote/cargo/bin` を先頭に置く。
  - すでに `_remote/rustup` にツールチェーンがあれば、`_remote/cargo/bin/rustup` がなくてもそのまま使う (両方のホストの現状)。
  - `check` はプロキシを実行しない。`_remote` のツールチェーンがあればその `cargo`・`rustc` の版を出し、なければ "no toolchain under _remote yet" と出す。
  - Windows のインストールは引用符が要るので、`sync` が `_remote\cirka-toolchain.cmd` に書き、`build`・`run` の行はそれを `call` する。

- [x] 2 回目 (独立したレビューの指摘、ADR-272)
  - Windows の SHA-256 は `certutil -hashfile <ファイル> SHA256` で求める。PowerShell は起動のたびに `%LOCALAPPDATA%` にキャッシュを書くので使わない。
    出力はファイルに書いて 2 行目を取り (1 行目は言語に依存する)、空白 (古い Windows はバイトの間に入れる) を除いて、大文字小文字を区別せずに比べる。
  - `rustup-init` は両方のホストで `_remote/tmp/` に取る (`fetch` は `tmp/` を戻さない)。
  - 非公開の rustup で `rustup set profile minimal` を実行してから `rustup toolchain install` する (設定は `_remote/rustup` の中。`rust-toolchain.toml` の `components` は加えて入る)。
  - テスト: `the_private_rustup_is_downloaded_and_checked` (新しい手順)・`the_certutil_hash_is_read_in_any_language_and_spacing`・`windows_batch_files_are_written_byte_for_byte`。

- [x] 3 回目 (後続のレビューの指摘、ADR-272)
  - Windows の `curl.exe` は `--ssl-no-revoke` で動かす。Schannel が失効の確認でユーザーのプロファイルの `AppData\LocalLow\Microsoft\CryptnetUrlCache` に書くのを避けるため。
    Windows の `build`・`run` は cargo の crates.io からのダウンロードのために `CARGO_HTTP_CHECK_REVOKE=false` を設定する。
    得失: 失効は確認しなくなる。完全性は `rustup-init` の公開された SHA-256 の照合と、`Cargo.lock` の crate のチェックサムで守る。rustup 自身のダウンロードは止める設定がなく、実機で確かめる。
  - テスト: `windows_batch_files_are_written_byte_for_byte` (`curl.exe` の 2 行に `--ssl-no-revoke`)・`rust_state_stays_in_the_work_directory` (`build`・`run` の行に `CARGO_HTTP_CHECK_REVOKE=false`、`check` にはない)。

## メモ

- 主セッションの設計 (§2) では `rustup-init -y --no-modify-path --default-toolchain none --profile minimal` を実行する案だった。実装では **インストーラを実行せず、検証した `rustup-init` を `rustup` の名前でコピーする** ことにした。
  Windows の rustup-init のインストーラは、`--no-modify-path` でもレジストリ (`HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Rustup`) にアンインストールの項目を書く。これは作業ディレクトリの外で、利用者自身の rustup の項目を上書きする。
  rustup は実行ファイルの名前で動作を決める (名前が `rustup` なら rustup の CLI) ので、コピーで足りる。macOS も同じ手順にそろえた。
- `check` の Windows の空きは PowerShell で出していたが、3 回目で cmd.exe の `dir /-c /a:d` の出力をそのまま出すことにした (PowerShell を起動しない)。
- CI: `misc` の区画が 25a2c35e で成功した (テスト `remote_script` は 44 件すべて成功)。
- 2026-12-25 (実機の確認、主セッション): 15 §3.3 の「実機での確認」のとおり。 macOS と Windows で、強制した初回のインストール (`_remote/rustup` と `_remote/cargo` を消してから) の前後で、利用者の `~/.rustup`・`~/.cargo`・`~/.cargo/bin` の中身は変わらなかった。
