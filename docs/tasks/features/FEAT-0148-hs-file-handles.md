# FEAT-0148: System.IO のハンドル (openFile・hClose・hGetLine・withFile)

- 状態: todo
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

- [ ] `Handle` を記述子・パス・モード・読み込みのバッファ (`IORef`)・閉じたかの印を持つ値にする (標準入出力の 3 つは既存の
      バッファ付きの関数を使う)。`IOMode` (`ReadMode`・`WriteMode`・`AppendMode`・`ReadWriteMode`)
- [ ] `openFile`・`hClose`・`withFile`・`hGetLine`・`hGetContents` (正格に読む)・`hGetChar`・`hIsEOF`・`hPutStr`・`hPutStrLn`・`hPrint`・
      `hFlush` (ファイルのハンドル)。閉じたハンドルの操作・EOF・開けない失敗は GHC と同じ `IOError` (位置と `ioe_handle`・
      `ioe_filename`)
- [ ] `show` を GHC と同じ `{handle: <path>}` にする (今の `show stdin` は `<stdin>`)
- [ ] 必要なら記述子の関数を足す (`ReadWriteMode`・`hSeek` は扱うかを決め、扱わなければ 02 §10 に書く)

## 受け入れ条件

- [ ] GHC との差分テスト (行ごとの読み込み・`withFile`・`bracket` での後始末・閉じた後の操作の例外・存在しないファイル)
- [ ] 例外の経路でも記述子を閉じ、リーク 0
- [ ] 互換の計測を更新 (ハンドルを使うプログラム)
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- FEAT-0145 の設計の中で切り出した。GHC の `withFile` は失敗の位置に `withFile` を付けて投げ直す (`writeFile` の失敗の文言の
  `withFile` はこれ)。
