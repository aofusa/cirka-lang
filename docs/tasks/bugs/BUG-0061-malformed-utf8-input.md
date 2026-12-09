# BUG-0061: 不正な UTF-8 の入力で aCHC のプログラムが落ちるか不正な文字を作る

- 状態: todo
- 重大度: major
- 発見箇所: FEAT-0148 (ファイルのハンドルの読み込みで UTF-8 の文字が塊の境目で切れる場合を調べていて)
- 関連: FEAT-0113, FEAT-0145, FEAT-0148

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

- [ ] 回帰テストを追加
- [ ] 修正

方針:

- 判定は表 3-7 の一つの実装 (ランタイムの `utf8.rs`、インタプリタと共有) に寄せる。`cirka_utf8_decode(s, i, n)` は `i` からの列が
  正しければ `文字 << 3 | 長さ`、不正 (終わりで切れたものを含む) なら -1。
- `prims.core` の復号は不正なバイトごとに、ライブラリが渡す関数 `bad b rest` を呼ぶ (`rest` はその次のバイトからの復号)。既定の
  `prim$unpack` (引数・環境変数・プログラム名) は U+DC00+`b`、ハンドルの読み込みは `IOError` を投げる関数を渡す。
- 標準入力は 1 文字ずつのランタイムの関数 (`cirka_read_char`: 文字、終わりは -1、不正な列は読まずに -(2+`b`)) にする。GHC と
  同じく、不正な列は読んだことにせず、次の読み込みも同じ失敗になる。
- `peekCString` の復号 (`Cirka.Foreign.Marshal`) は表 3-7 で判定し、不正な部分を落とす。

## メモ

- 出力の符号化 (サロゲートの文字を書くと GHC は `commitBuffer: invalid argument (cannot encode character '\55296')`、ファイル名などは
  U+DC80〜DCFF をバイトに戻す) は別のバグ (BUG-0062) にする。
