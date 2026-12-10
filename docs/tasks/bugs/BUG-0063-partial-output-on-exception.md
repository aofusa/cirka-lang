# BUG-0063: 文字列の途中で例外が起きた `putStr` の出力が GHC と違う

- 状態: done
- 重大度: minor
- 発見箇所: BUG-0061 (GHC 9.4 で `getContents >>= putStr` が復号の失敗の前の文字を出さないことを確かめていて)
- 関連: BUG-0061, BUG-0062, FEAT-0145, FEAT-0148

## 現象

aCHC の `putStr` (`prims.core` の `prim$put_str`) は文字を評価した順に 1 文字ずつ出力のバッファに書くので、文字列の評価が途中で
例外を投げると、それまでの文字が出力される。GHC は `hPutStr` で文字を予備のバッファに詰め、いっぱいになったとき・行の終わり
(行単位のバッファのとき)・文字列の終わりにだけハンドルへ渡す (`writeBlocks`・`commitBuffer`)。例外が起きると、渡していない
文字は捨てられる。標準出力がパイプやファイル (ブロック単位のバッファ) なら、最大で文字のバッファ (2048 文字) の分が出ない。

```haskell
main = getContents >>= putStr   -- 標準入力が "abc\n\x80def\n"
```

GHC (Docker、パイプへ出力) の標準出力は空、aCHC は `abc` を出す。`print [1, 2, error "x"]` も同じで、GHC は何も出さない。
標準エラーとファイルへの書き込みは逆に文字列の全体を評価してから書くので、GHC が書く分 (バッファなしの標準エラーは 1 文字ずつ) も
書かない。`hSetBuffering` は様式を捨て、`hGetBuffering` はない。

## 期待される動作

GHC 9.4 (Docker の `ghc`、2026-12-09 に確かめた) の `hPutStr` (`GHC.IO.Handle.Text`) と同じにする。

| 様式 | GHC が文字をハンドルへ渡すとき |
|------|------|
| ブロック (`BlockBuffering`、大きさの指定によらない) | 文字のバッファ (2048) に 2047 文字が詰まったとき (リストの次のセルを評価した後、その文字を評価する前)、文字列の終わり |
| 行 (`LineBuffering`) | ブロックと同じに加えて、改行の後 (フラッシュする) |
| なし (`NoBuffering`) | 文字を評価するごと (`hPutChars`) |

`hPutStrLn` は改行も同じ文字列として詰める (`hPutStr' True`)。`hPutChar` は文字をすぐバッファへ書く。既定の様式は、標準入出力が端末なら
行、ほかはブロック (`BlockBuffering Nothing`)、標準エラーはなし、ファイルはブロック。`hSetBuffering h (BlockBuffering (Just 0))` は
`<stdout>: hSetBuffering: invalid argument (illegal buffer size 0)` (負の大きさは `(-1)`)、閉じたハンドルの `hSetBuffering`・
`hGetBuffering` は `handle is closed`。

## 原因

`prim$put_str` が評価した文字をすぐランタイムのバッファに書き、標準エラー (`prim$put_err_str`) とファイル (`primFdWrite`) は文字列の
全体を評価してから 1 回で書いていた。`hSetBuffering` は様式を捨てていた。

## 修正

- [x] 回帰テストを追加 (`tests/achc/diff/output_partial` (GHC と比べる): ブロック・行・なしの様式と大きさを指定したブロック、
      2047 文字の境目の前後、`putStrLn`・`print`、`hGetBuffering` の既定と設定、`hSetBuffering` の大きさの誤りと閉じたハンドル、
      ファイルの各様式と `writeFile`・`appendFile`・`withFile`、標準エラー。ランタイムの `io.rs` の `standard_buffering_modes`)
- [x] 修正

`hPutStr` を GHC の `writeBlocks`・`hPutChars` と同じ単位で確定する Core のプリミティブ `prim$put_text` にした (05-runtime.md §5、ADR-149)。
文字は呼び出しごとのバイト列に積み、2047 文字 (セルを評価した後、文字を評価する前)・行の様式の改行の後・文字列の終わりで
ランタイムの `cirka_put_commit` が書く。例外で抜けると積んだバイト列は書かれずに捨てられる。様式なしは文字ごとに `cirka_put_char` で
書く。`putStr`・`putStrLn`・`print`・`hPutStr`・`hPutStrLn`・`hPrint`・`hPutChar`・`writeFile`・`appendFile`・`die` はどれもこれを通る。
標準の記述子の様式はランタイム (`cirka_std_mode`。既定は GHC と同じ)、ファイルの様式はハンドル (`cirkaFileBuffering`) が持ち、
`hSetBuffering`・`hGetBuffering` が読み書きする。行の様式の改行の後となしの様式の文字の後は標準出力をフラッシュする (端末で行ごとに
見える)。確定した分はファイルへすぐ書く (GHC はさらに 8 KiB のバイトのバッファに溜めるが、見える違いはない)。

### 性能

文字ごとにランタイムを呼んで書いていた前の `putStr` より、確定の単位で書くのは呼び出しごとの費用 (バイト列の確保・ゼロ埋め・解放、
確定) が増える。最初の実装では短い文字列の繰り返しが遅くなった (ホスト、n = 2,000,000 の `tiny` で 0.93 秒から 1.18 秒)。

- 文字列の初めの ASCII の 8 バイトまでを整数の語に積み (`prim$put_word`)、確定はランタイムの `cirka_put_word` が標準出力のバッファへ
  語を 1 回で書く。収まらなくなれば `cirka_bytes_of_word` が語を先頭に持つバイト列を作り、以後はバイト列に積む。短い文字列は確保しない。
- `putStrLn` の改行はリストのセルを作らずに積む (`prim$put_nl`)。`putChar` は点を取り除いた定義 (`putChar = …`) が CAF とクロージャに
  なり、呼び出しごとに `force` と確保をしていたので、引数を書く。
- 標準の記述子への `hPutChar` は様式をランタイムが読む (`cirka_std_put_char`。外部関数の呼び出しが 1 つ)。文字は標準出力の
  バッファへその場で符号化する (1 バイトの `memcpy` をしない)。
- 失敗を調べる分岐で `IO` の動作の世界の箱が再利用されなくなったのは、再利用解析をトークンが合流ブロックへ進めるようにした (FEAT-1034)。
- 出力を何回かに 1 回だけするループ (`h3/when_loop`。`mod` で調べる) で、反復ごとに `mod` の結果の箱を作るようになった (確保が
  100 から 10 万に)。インライン化した出力が大きくなり、case-of-case が残りを写さなくなったため。`mod` は正の定数で割ると
  `case (r > 0) of 0 -> r; _ -> r` (もう一方の検査は畳まれる) を残し、結果が既知の構築子の箱 `r` であることを隠していた。
  Core の単純化に 2 つの規則を加えた (06-ir.md §1.3)。評価済みの unboxed のアトムの `case` で、選択肢がすべて同じ式 (構築子の
  フィールドと case の束縛を使わない) ならその式にする。箱を返す `case` の `case` で case-of-case をしないときは、`let!` の形と
  同じく (FEAT-0079) 返却を箱の中身にする (残りは複製しない)。あわせて、標準のハンドルの失敗の文言をランタイムが作るようにし
  (`cirka_std_put_message`)、失敗の経路を小さくした (BUG-0062)。
  - case-of-case の「内側の結果が既知の形」に既知の構築子に束縛された変数を加える案は採らない。残りを返却ごとに複製するうえ、
    `known_copies` が変数の返却の複製を数えないので BUG-0048 の上限が効かず、`h2/ffi` のコンパイルが終わらなかった。数えても、
    残りが大きければ上限で行われない。
- `put_staged` と `put_stage` を 1 つの自己再帰の関数にまとめる案は採らない。満ちた塊を確定した後にセルごと入り直すとセルが分岐の先まで
  生き、フィールドの `dup` と離れて特殊化した解放にならない (`free_walk` が増え、`print` の繰り返しで命令が 1 割増えた)。

計測 (ホスト、`-O2`、n = 2,000,000、5 回の最小。`before` は修正の前の `putStr`。出力は同じ。確保の数は `tiny`・`chars`・`lines` で前と同じ):

| ベンチ | 内容 | 前 | 後 |
|--------|------|----|----|
| tiny | `mapM_` で 1〜2 文字の `putStr` | 0.94 秒 | 0.91 秒 |
| chars | `mapM_ putChar` と ASCII でない文字の長い `putStr` | 0.75 秒 | 0.77 秒 |
| lines | `mapM_ print [1..n]` | 2.36 秒 | 2.13 秒 |
| block | `putStr (unlines (map show [1..n]))` | 5.26 秒 | 5.41 秒 |
| files | `writeFile` の長い文字列と `hPrint` の繰り返し | 10.63 秒・最大 RSS 1,063,984 KB | 8.06 秒・2,944 KB |

`block` は長い文字列の 1 文字ごとの費用 (バイト列への `bytes_set` と相互の末尾呼び出し) が前の文字ごとの書き込みより少し多い
(callgrind で命令が 1.1% 増)。`files` は前の `writeFile` が文字列の全体を評価してから書いていたので、文字列を丸ごと持っていた。

## メモ

- aCHC には `unsafePerformIO` がないので、文字列の評価の中の出力 (入れ子の `hPutStr`) は起きない。GHC は入れ子の出力を先に確定する
  (`putStr ("a" ++ unsafePerformIO (putStr "X" >> return "b") ++ "c\n")` は `Xabc`) が、呼び出しごとのバイト列なら同じ順になる。
- 標準入力の `NoBuffering` は覚えるだけで、GHC のように端末を raw にしない (02-language-extensions.md §10)。
