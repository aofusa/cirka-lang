# FEAT-0148: System.IO のハンドル (openFile・hClose・hGetLine・withFile)

- 状態: done
- トラック: aCHC
- マイルストーン: H5 高度な型システム (CirkaLang v0.0.4 の後)
- 優先度: P2
- 依存: FEAT-0145
- 設計: [09-libraries.md](../../design/09-libraries.md) §1.2, [05-runtime.md](../../design/05-runtime.md) §5

## 概要

aCHC のファイルは丸ごとの読み書き (`readFile`・`writeFile`・`appendFile`) だけである。FEAT-0145 でファイルの失敗が `IOError` の例外に
なり、`bracket` で後始末を書けるようになったので、GHC の `System.IO` のハンドルの操作を加える。実装は FEAT-0145 と同じく、
CirkaLang と共有する終了しない記述子の関数 (`cirka_fs_open`・`cirka_fd_read`・`cirka_fd_write`・`cirka_fd_close`・`cirka_errno`・
`cirka_strerror`) の上の Haskell で書く。

## 作業内容

- [x] `Handle` を記述子・パス・モード・読み込みのバッファ (`IORef`)・閉じたかの印を持つ値にする (標準入出力の 3 つは既存の
      バッファ付きの関数を使う)。`IOMode` (`ReadMode`・`WriteMode`・`AppendMode`・`ReadWriteMode`)
- [x] `openFile`・`hClose`・`withFile`・`hGetLine`・`hGetContents` (正格に読む)・`hGetChar`・`hIsEOF`・`hPutStr`・`hPutStrLn`・`hPrint`・
      `hFlush` (ファイルのハンドル)。閉じたハンドルの操作・EOF・開けない失敗は GHC と同じ `IOError` (位置と `ioe_handle`・
      `ioe_filename`)
- [x] `show` を GHC と同じ `{handle: <path>}` にする (今の `show stdin` は `<stdin>`)
- [x] 必要なら記述子の関数を足す (`ReadWriteMode`・`hSeek` は扱うかを決め、扱わなければ 02 §10 に書く)

## 受け入れ条件

- [x] GHC との差分テスト (行ごとの読み込み・`withFile`・`bracket` での後始末・閉じた後の操作の例外・存在しないファイル)
- [x] 例外の経路でも記述子を閉じ、リーク 0
- [x] 互換の計測を更新 (ハンドルを使うプログラム)
- [x] テストを追加し `scripts/ci.sh` が通る

## メモ

- FEAT-0145 の設計の中で切り出した。GHC の `withFile` は失敗の位置に `withFile` を付けて投げ直す (`writeFile` の失敗の文言の
  `withFile` はこれ)。
- 実装 (2026-12-09):
  - ランタイムに `cirka_fd_read_text(fd, max)` (`max` バイトまでを 1 回の `read` で読み、終わりで切れた UTF-8 の文字は足りない
    バイトだけ読み足す。入力がその途中で終わればそのまま返し、復号に任せる (BUG-0061)。判定の `utf8.rs` はインタプリタと共有) と `cirka_fd_kind(fd)` (`fstat` で通常の
    ファイル・ディレクトリ・そのほか) を足した。行や文字が塊の境目をまたぐ場合はテストの 4 万字の行 (2 バイトの文字) と 2 万字の行
    (4 バイトの文字) で確かめる。
  - 切れたかの判定は Unicode の表 3-7 の正しい列の途中かどうか (長さだけで決めると、`C0`・`F5` のような不正な先頭で読み足し、
    塊ごとの復号が丸ごとの復号と変わる)。読み足したバイトで不正な列が終わって次の正しい列がまた切れることがあるので、64 バイト
    (`ROOM`) まで繰り返す (それを超えるのは不正な入力だけで、GHC と同じ復号は最初の不正な列で止まるので、見える違いはない)。ランタイムとインタプリタの両方に、
    4 バイトの塊で境目の場合を確かめる単体テストを置いた。
  - 調べている中で、不正な UTF-8 の入力で復号が落ちる (または不正な `Char` を作る) ことに気づき、BUG-0061 に起票した (ハンドルに
    限らず `readFile`・`getContents` の問題)。
  - `Handle` は `Cirka.Base` で標準の 3 つと `CirkaFileHandle CirkaFile` の和。操作は `System.IO` に Haskell で書いた。`withFile` は
    GHC 9.4 と同じく開く・動作・閉じるのどの `IOError` にも位置 `withFile` とパスを付ける (9.6 からは開く失敗だけ)。
  - `hGetContents` は正格に読み、ハンドルを閉じる。GHC は遅延で読んで終わりで閉じるので、文字列を読み終えた後の振る舞い
    (`hIsClosed` が `True`、`hGetLine` が `handle is closed`) は同じ。semi-closed の状態は作らない。
  - `ReadWriteMode`・`hSeek` は扱わない (02 §10)。読み書きの両方に開いたハンドルは先読みと書き込みの位置を合わせる必要があり、
    使うプログラムが少ない。
  - MIR インタプリタの記述子の番号を open(2) と同じく空いている最小のものにした (それまでは増やすだけ)。記述子が閉じたことを
    `tests/achc/run/h5/io_handle_fds.hs` で、閉じたハンドルと同じ番号の記述子が返ることで確かめる (`Eq Handle` は記述子とパス)。
  - `System.Environment` の `lookupEnv`・`getEnv` も足した (テストが一時ディレクトリを `TMPDIR` から読むため。ランタイムの
    `cirka_getenv` / `cirka_env_has` は CirkaLang 用に既にあった)。
- 完了の確認 (2026-12-10):
  - GHC との差分テストは `tests/achc/diff/io_handles.hs` (書き込み・追記・行と文字の読み込み・状態の問い合わせ・閉じたハンドルと
    違うモードと存在しないファイルとディレクトリの `IOError`・`withFile`・`bracket` での後始末・64 KiB の塊の境目をまたぐ長い行) と
    `io_handles_uncaught.hs` (捕まらない `withFile` の失敗で終了コード 1)。記述子が閉じることは `tests/achc/run/h5/io_handle_fds.hs`。
  - 互換の計測 (2026-12-09、FEAT-0148 のコードを含む main の GHC の testsuite の 321 本): ハンドルの関数を使うのは simplrun002
    (`System.IO.Unsafe` がない) と T4809 (付属のモジュール `T4809_IdentityT` がない) の 2 本で、どちらも module のまま変わらない。
  - `scripts/ci.sh` は Docker で通過した (FEAT-0148 のコードを含む 450da00、BUG-0070 の完了時の全体の CI)。
