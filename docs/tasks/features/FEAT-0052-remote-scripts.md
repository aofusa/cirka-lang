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

- [ ] 両ホストで check と sync が動く (利用者の環境で確認)
- [x] リポジトリ内に実際のホスト名・パスが含まれないことを確認 (`repository_files_name_no_host_or_path` は変数名以外の形を検査する。本物の値との照合は、コミット前の走査で行った)
- [ ] テストを追加し `scripts/ci.sh` が通る (テストは追加した。CI の結果待ち)

## メモ

- 実装: `scripts/remote.sh`。`source` すると関数だけを定義する (ガードを直接テストできる)。コマンドの形と規則は [15-gpu-and-remote.md](../../design/15-gpu-and-remote.md) §3.3、判断は ADR-240・241。
- 同期は追加と上書きだけ (ADR-240)。git から消したファイルが遠隔に残って困るときは、遠隔の作業ディレクトリを手で消してから `sync` し直す。
- 遠隔のコマンドの形 (特に Windows の `cmd /c "..."` の引用と、`tar`・`scp` の相対パス) は、実際のホストでしか確かめられない。
  利用者の環境で `scripts/remote.sh <mac|win> check` → `sync` の順に実行し、その結果をここに記録する (状態は `done` にしない)。
- 状態は、利用者の環境での確認が済むまで `in-progress` のまま。

