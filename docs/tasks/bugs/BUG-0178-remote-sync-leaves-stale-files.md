# BUG-0178: remote.sh の sync が git から消えたファイルを遠隔に残す

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0052 の実機の確認 (2026-12-25、macOS のランタイムのビルド)
- 関連: FEAT-0052, BUG-0176, BUG-0177

## 現象

`sync` は追跡されたファイルをコピーするだけで、前の `sync` がコピーして今は追跡されていないファイルを消さない (ADR-240 の旧方針)。
`sys/mod.rs` に移る前の `crates/cirka-runtime/src/sys.rs` が macOS に残り、ランタイムのビルドが E0761 (同じモジュールのファイルが 2 つ) で失敗した。

## 再現手順

```sh
scripts/remote.sh mac sync
git mv a.rs b.rs && git commit -m x
scripts/remote.sh mac sync    # 遠隔に a.rs が残る
```

## 期待される動作

`sync` は、前の `sync` がコピーして今回は送らないファイルを消す。それ以外は消さない。

## 原因

同期した一覧を残していなかったので、消してよいファイルが分からなかった。

## 修正

- [x] 回帰テストを追加 (`tests/remote_script.rs`: `sync_removes_what_the_previous_sync_copied`・`sync_keeps_a_bad_old_path_and_goes_on`・`remove_path_guard`・`a_tracked_path_with_a_line_break_stops_the_sync`・`mac_sync_sends_tracked_files_only`・`win_sync_builds_a_tar_of_the_tracked_files`)
- [x] 修正 (`scripts/remote.sh`)
  - 毎回の `sync` は送ったパスの一覧を遠隔の `_remote/synced.lst` に残す。
  - 次の `sync` は、作業ディレクトリを作るのと同じ遠隔のコマンドで古い一覧を読み、こちらで「古い一覧にあって今回は送らないパス」を求める。送るパスと大文字小文字だけが違うパスは消さない (両方のホストのファイルシステムは既定で大文字小文字を区別しない)。
  - 消すパスはすべて検査する: 相対パス、空・`.`・`..` の要素がない、`-` で始まらない、バックスラッシュと制御文字がない、`_remote/`・`target/`・`_build/`・`docs/artifacts/`・`.git/` の下でない (大文字小文字を区別しない)。
    Windows はさらに `: * ? " < > |` と非 ASCII がなく、要素が `.` か空白で終わらない。1 つでも外れたら、何もコピーせず何も消さずに終了コード 1 で止まる (3 回目で変えた。下)。
  - 初回 (一覧がない) は何も消さず、そう出力する。
  - 消すのはコピーのあと。ファイルだけを消し、ディレクトリになったパスと、親がシンボリックリンクのパス (macOS) は残す。
  - macOS は、消すパスと新しい一覧を 1 つの `ssh <host> sh -s` のスクリプトで送る。Windows は、消すパス (`_remote/sync-remove.lst`、`\` 区切り・CR LF) と新しい一覧と 2 つのバッチファイルを同期の tar に入れ、展開のコマンドの最後で `_remote\cirka-sync.cmd` を `call` する。
  - 一覧は 1 行 1 パスなので、改行を含むパスが追跡されていれば `sync` を拒否する。

- [x] 2 回目 (独立したレビューの指摘、ADR-272)
  - 2 つのバッチファイルは `setlocal EnableExtensions DisableDelayedExpansion` で始める。Windows の行はすべて `cmd /d /v:off /c` (AutoRun なし、遅延展開なし)。
    レジストリが遅延展開を有効にしていると、一覧の `!USERPROFILE!\notes.txt` が作業ディレクトリの外のパスに展開されうるため。Windows の検査は `! % ^` も拒否する (`&` と括弧は FOR 変数の中ではただの文字なので許す)。
  - Windows も親のディレクトリのリンクを調べる。`sync` が消すパスのすべての親 (`_remote\sync-parents.lst`、検査済み・重複なし・短い順) を書き、バッチファイルは何かを消す前に、その属性に再解析ポイントの `l` があるかを調べる。
    1 つでもあれば (リンクかジャンクション) その名前を出し、何も消さず、古い一覧を残して終了コード 1。
  - Windows で消せなかったファイル (`del` のあとに残っているもの) があれば、`_remote\tmp` の印のファイルに書き、古い一覧を残してパスを出し、終了コード 1 (macOS と同じ)。
  - 古いパスのうち、ASCII 以外のバイトを含むもの (大文字小文字の比較は ASCII だけ) と、`~` と数字を含むもの (8.3 形式の短い名前かもしれない) は消さず、`kept` と出して手で消すように促す。
  - 検査: `_remote/`・`target/`・`_build/`・`.git/`・`docs/artifacts/` はすべて大文字小文字を区別せずに比べる (3 回目で `docs/artifacts/` も区別しないようにした)。両方の側で、要素に Windows のデバイス名があれば拒否する。
    `rr_is_generated` は、`/` の付かない `_remote`・`target`・`_build`・`docs/artifacts` (その名前の追跡されたシンボリックリンク) にも当たる。
  - テスト: `mac_rr_rm_removes_files_and_links_only` (Linux の `sh` で一時的な木に対して実際に動かす)・`windows_batch_files_are_written_byte_for_byte`・`ancestors_are_unique_and_shortest_first`・
    `sync_keeps_non_ascii_names_and_short_names`・`a_failed_transfer_keeps_the_old_list` (偽の rsync・scp を失敗させる)・`remove_path_guard`・`file_list_filter` に追加。

- [x] 3 回目 (後続のレビューの指摘、ADR-272)
  - 検査に外れた古いパスは、何もコピーせずに止まるのをやめた。`aux.rs`・`a!b`・`p%q` のように、Mac 側では普通の名前が Windows の検査に外れて、一覧を手で直すまで以後の `sync` を止めたため。
    外れたパスは `kept` と理由を出し、消す一覧から外し、新しい一覧に残す (次の `sync` がもう一度報告する)。新しく送るパスの検査は変えない。親のディレクトリの検査は、検査に通ったパスの一部なので同じ (失敗すれば内部の誤りで、止まる)。
  - `docs/artifacts/` を大文字小文字を区別せずに比べる (大文字小文字を区別しないホストでは、追跡された `Docs/Artifacts/x` は生成された `docs/artifacts/x` と同じファイル)。`remove_path_guard` で `Docs/Artifacts/x` は生成物の扱いになった。
  - テスト: `sync_keeps_a_bad_old_path_and_goes_on` (`sync_refuses_a_bad_old_list` を置き換えた)・`names_that_the_other_side_made_do_not_stop_the_sync` (`aux.rs`・`a!b`・`p%q` と普通の消えたファイル。Windows は 3 つを報告し、新しい一覧にも残る)・`sync_keeps_non_ascii_names_and_short_names` (新しい一覧にも残る)。

## メモ

- ADR-240 の「同期は追加と上書きだけ」を、この修正で変えた。決定は ADR-272 に記録した (1 回目に書き換えた ADR-240 の行は元に戻した)。
- ファイルを消したあとに空になったディレクトリは残る。
- この修正の前に同期したホストには、それまでの古いファイルが残る (最初の `sync` は一覧がないので何も消さない)。見つけるには、遠隔の作業ディレクトリの `find . -type f` (Windows は `dir /s /b /a-d`) から生成物 (`_remote/`・`target/` など) を除いたものと、こちらの `git ls-files` を比べ、
  追跡されていないものを作業ディレクトリの中で手で消す (15 §3.3)。macOS の `crates/cirka-runtime/src/sys.rs` は、主セッションが 2026-12-25 に手で消した。
- CI: `misc` の区画が 25a2c35e で成功した。
- 2026-12-25 (実機の確認、主セッション): 15 §3.3 の「実機での確認」のとおり。 macOS と Windows で、追加・名前の変更・削除を挟んだ 3 回の `sync` が、それぞれ前の `sync` が写したファイルだけを消した (`sync: removed scratch-a.txt`、`sync: removed scratch-b.txt`)。
- 2026-12-25 (第 4 回、レビューの指摘): 送らないパスの判定 (`rr_is_generated`) も大文字小文字を区別しないようにした。第 3 回で消す側の検査だけを変えたので、`Docs/Artifacts/x` は送るのに消せず、大文字小文字を区別しないホストでは追跡された `_REMOTE/synced.lst` が同期の状態を上書きしえた。残したパスは、手で消した後も一覧に残る (15 §3.3 に書いた)。
