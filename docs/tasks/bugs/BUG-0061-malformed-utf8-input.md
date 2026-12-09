# BUG-0061: 不正な UTF-8 の入力で aCHC のプログラムが落ちるか不正な文字を作る

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0148 (ファイルのハンドルの読み込みで UTF-8 の文字が塊の境目で切れる場合を調べていて)
- 関連: FEAT-0113, FEAT-0145, FEAT-0148, BUG-0062, BUG-0063, BUG-0065

## 現象

aCHC のテキストの入力は UTF-8 の復号が正しいバイト列を前提にしている。

- `readFile` などのバイト列からの復号 (`prims.core` の `prim$unpack_from`) は、終わりで切れた列 (`a\xe3`) や先頭のバイトが
  不正な列 (`a\xffb`) で範囲外を読み、境界の検査で `index out of bounds` (終了コード 1) で落ちる。先頭でない続きのバイト
  (`a\x80b`) は次のバイトを食べて別の文字になる (`[97,34]`)。
- 標準入力の 1 バイトずつの復号 (`Cirka.Base` の `cirkaDecode`・`cirkaUtf8Cont`。`getChar`・`getLine`・`getContents`) は続きの
  バイトを確かめずに `acc * 64 + (b - 128)` を計算するので、終わり (-1) や ASCII が来ると負の値や範囲外の値の `Char` を作る。
  `getContents >>= print` に `a\x80b` を入れると `show` が `Prelude.!!: negative index` で落ち、`a\xe3` は `'\3903'` になる。

境界の検査があるのでメモリ安全性は壊れないが、`Char` の不変条件 (0〜0x10FFFF) が壊れ、プログラムが落ちる。

## 再現手順

```sh
printf 'main :: IO ()\nmain = getContents >>= print\n' > bad.hs
achc build bad.hs -o bad && printf 'a\x80b' | ./bad    # Prelude.!!: negative index
python3 -c "open('t.bin','wb').write(b'a\xe3A')"
# main = readFile "t.bin" >>= print . map fromEnum   # index out of bounds
```

## 期待される動作

GHC 9.4 (Docker の `ghc`、2026-12-09 に確かめた) と同じにする。GHC は入力の種類ごとに違う。

| 入力 | GHC の符号化 | 不正な列 |
|------|--------------|----------|
| ハンドル (ファイル・標準入力) | ロケール (`UTF-8`、失敗はエラー) | `IOError` の `InvalidArgument`、説明は `cannot decode byte sequence starting from 227` (先頭のバイトの 10 進)。位置は読んでいる操作 (`hGetContents`・`hGetLine`・`hGetChar`。`withFile` の中では `withFile`)、ファイル名はハンドルのパス (`<stdin>`)。復号は遅延で、不正な列の前の文字は渡してから投げる (`hGetChar` は `'a'` を返し、`readFile` の文字列は不正な列のところで投げる) |
| `getArgs`・`getEnv`・`getProgName` | ファイルシステム (`//ROUNDTRIP`) | 不正なバイト `b` ごとに U+DC00+`b` (`x\xffy\xe3\x81z` は `[120,56575,121,56547,56449,122]`) |
| `peekCString` | 外部 (`//IGNORE`) | 落とす (`a\xe3\x81Ab\xffc\xc0\x80d\xed\xa0\x80e\xf4\x90\x80\x80f\xe3` は `aAbcdef`) |

列の区切りはどれも Unicode の表 3-7 の「最大の部分列」と同じになる (GHC は不正な位置で 1 バイト進めてやり直すが、
最大の部分列の続きのバイトは先頭になれないので同じ)。

## 原因

3 つの復号 (`prim$unpack_from`・標準入力の `cirkaDecode`・`peekCString` の `cirkaDecodeUtf8`) がどれも、先頭のバイトから長さだけを
決めて続きのバイトを (十分に) 調べない。`cirkaDecodeUtf8` は不正を U+FFFD にするが、長すぎる形・サロゲート・U+10FFFF を
超える値を通し、最後のものは `chr` のエラーで落ちる。

## 修正

- [x] 回帰テストを追加 (`tests/achc/diff/utf8_stdin_errors`・`utf8_stdin_uncaught`・`utf8_file_errors` (GHC と比べる)、
      `tests/achc.rs` の `achc_args_roundtrip`、ランタイムの `io.rs` の単体テスト `stdin_characters`・`stdin_lines`・`utf8_decode`)
- [x] 修正

判定は表 3-7 の一つの実装 (ランタイムの `utf8.rs`、インタプリタと共有) に寄せた。

- ランタイム: `cirka_utf8_decode(s, i, n)` は `i` からの列が正しければ `文字 << 3 | 長さ`、不正 (終わりで切れたものを含む) なら
  -1。標準入力は `cirka_read_char` (次の文字、終わりは -1、不正な列は読まずに `-1 - b`) と `cirka_read_text_line` (改行までの
  バイト列。行の途中に不正な列があれば何も読まずにその先頭の 1 バイトを返す) で読む。行を確かめ終えるまで読んだことにしない
  ので、標準入力のバッファは `malloc` の領域にし、行が収まらなければ倍に伸ばす (64 KiB から)。`read` の `EINTR` はやり直す。
- Core: `prim$unpack_from` (引数・環境変数・プログラム名) は ASCII 以外を `cirka_utf8_decode` で復号し、不正なバイト `b` を
  U+DC00 + `b` にする。`prim$unpack_text` は不正な列でライブラリの関数 `bad b` を呼んで文字列をそこで終える。記述子の
  関数 (`prim$fd_read`・`prim$fd_read_text`) はバイト列を返し、`getContents`・`readFile`・`hGetContents` は `primUnpackText` で
  遅延で復号する (文字列が不正な列に達したとき `IOError` を投げる)。
- ハンドルの先読み (`System.IO`) は不正な列の先頭のバイトを印の文字 (0x110000 + `b`) にし、`hGetLine`・`hGetChar`・
  `hGetContents'` は印に達したら何も読まずに投げる。`hGetContents` の文字列は印のところで投げる。
- `peekCString` の復号 (`Cirka.Foreign.Marshal`) は表 3-7 で判定し、不正な部分を落とす (`//IGNORE`)。

## メモ

- 出力の符号化 (サロゲートの文字を書くと GHC は `commitBuffer: invalid argument (cannot encode character '\55296')`、ファイル名などは
  U+DC80〜DCFF をバイトに戻す) は別のバグ (BUG-0062) にする。
- `prim$unpack` は一般化した UTF-8 のサロゲート (`\xED\xA0\x80` など) も不正な列として U+DC00 + バイトにするので、`prim$pack` と
  往復させる文字列 (例外のメッセージ `prim$exn_message` など) の孤立したサロゲートは変わる。BUG-0062 の `pack` で U+DC80〜DCFF を
  バイトに戻せば往復する。
- GHC の `hPutStr` は文字列の途中で例外が起きると書き込みを確定していない文字を捨てる (BUG-0063) ので、テストは `mapM_ putChar` で書く。
- `utf8_file_errors` の入力ファイルは `tests/` (結合テストの作業ディレクトリ。GHC・インタプリタ・ネイティブのどれもそこで動く) からの
  相対パスで開く。
- この修正で `io_handles` の閉じたハンドルへの `hGetContents` の例外が 8 引数の関数への末尾呼び出しを通るようになり、`-O1`/`-O2` の
  ネイティブ実行がアンワインダの中で落ちた。コード生成の潜在的な不具合で、BUG-0065 で直した (アンワインドの様式で `tailcc` の引数を
  スタックに渡さない)。
- ホストでの確認 (BUG-0065 と合わせて): `achc_run`・`achc_diff` (GHC なし、期待出力との比較) のすべて、`achc_args_roundtrip`、
  ランタイムの単体テスト、`tests/core`、`tests/mir` (TSan のランタイムのないものを除く)。
