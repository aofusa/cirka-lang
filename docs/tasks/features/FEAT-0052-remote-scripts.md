# FEAT-0052: 遠隔検証スクリプト (scripts/remote.sh)

- 状態: in-progress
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
- [ ] テストを追加し `scripts/ci.sh` が通る (テストは追加した。CI の結果待ち)

## メモ

- 実装: `scripts/remote.sh`。`source` すると関数だけを定義する (ガードを直接テストできる)。コマンドの形と規則は [15-gpu-and-remote.md](../../design/15-gpu-and-remote.md) §3.3、判断は ADR-240・241。
- 同期は追加と上書きだけ (ADR-240)。git から消したファイルが遠隔に残って困るときは、遠隔の作業ディレクトリを手で消してから `sync` し直す。
- 遠隔のコマンドの形 (特に Windows の `cmd /c "..."` の引用と、`tar`・`scp` の相対パス) は、実際のホストでしか確かめられない。
  利用者の環境で `scripts/remote.sh <mac|win> check` → `sync` の順に実行し、その結果をここに記録する (状態は `done` にしない)。
- 実機の結果 (2026-12-24、主セッション): `check` は両方で成功した。macOS は uname・cargo/rustc 1.99.1・Apple clang 17・git が出て、同期の前は "workdir: absent"。
  Windows は `ver`・cargo/rustc 1.99.1・git・bsdtar 3.8.9 が出て、clang は入っていない。`sync` は両方で成功した (追跡 3902 ファイル。macOS 24 秒、Windows 59 秒)。同期のあとの `check` は "workdir: present"。
  macOS のディスクは 95% 使用済みで、空きは約 10 GB。
- 実機で分かったこと (ラウンド 2 で直した): 日本語の Windows では `dir` の要約に "bytes free" が出ず空きの行が消えた (PowerShell に変更)、
  cmd.exe のメッセージは CP932 で返る (`chcp 65001` を試す。効くかは実機で確かめる)。
- レビューの指摘 (ラウンド 2 で直した): Windows の `run`・`build` の引数が外側の cmd.exe で引用の外に出る問題 (`& | < > ( )` を拒否)、終了コードの説明、`ServerAliveInterval`、
  macOS の `fetch` が遠隔のシンボリックリンクを持ち込む問題 (`rsync -rt`)、一時ディレクトリを INT・TERM でも消す。
- `put <ファイル...>` を追加した (クロスビルドしたバイナリを `_remote/in/` へ送る。P2C-4 の遠隔の動作確認用)。
- ラウンド 2 の実機の結果 (2026-12-24、主セッション): macOS は `run`・`fetch` (リンクなし)・`put` と `run cat` が動いた。Windows も `run`・`fetch`・`put` と `run type` が動いた。
  **Windows の sshd の既定のシェルは PowerShell 7 だった** (`check` のレジストリの行)。ラウンド 2 までは、PowerShell が解釈する文字を含むコマンドがなかったので動いていただけで、
  `$(...)` を含む引数は cmd.exe の前に PowerShell のコードとして動き、空白を含む引数は引用が壊れる。空きの行と `free bytes:` が出なかったのは、ロケールではなく cmd.exe の文法 (`if ... else (...) & ...` は `else` の後ろがすべて else の枝に入る) が原因だった。
  `chcp 65001` は ssh 越しには効かず (cmd.exe のメッセージは CP932 のまま)、`&&` で後続の門にもなっていた。
- ラウンド 3 で直した: Windows の行をどちらのシェルでも同じ意味にした (引数は英数字と `. _ / : = , + @ \ -` だけ・内側の `"` と `$` とバッククォートなし。全 Windows コマンドの行で検査)、`if` 全体を括弧で囲み空きの行を必ず出す、`chcp` を外した、
  Windows の `fetch` は `in/` を除いた tar を作って受ける、`put` が Windows のデバイス名を拒否する、`fetch` の失敗の終了コードの説明を直した。
- 状態は、主セッションが CI のあと `win check` を再実行して閉じるまで `in-progress` のまま。残りの受け入れ条件はまだ付けない。

