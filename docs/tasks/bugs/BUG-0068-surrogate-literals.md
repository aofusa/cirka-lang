# BUG-0068: 文字・文字列のリテラルにサロゲートを書けない

- 状態: done
- 重大度: minor
- 発見箇所: BUG-0062 (サロゲートの出力の差分テスト)
- 関連: BUG-0062

## 現象

`'\xD800'`・`"a\xDC80b"`・`'\55296'` など、サロゲート (U+D800〜DFFF) のコードの文字・文字列のリテラルを aCHC の字句解析が拒む。

```
error[E0101]: invalid string literal: character code out of range
```

GHC は U+10FFFF までのどのコードも受け付ける (`Char` はサロゲートを含む)。

## 再現手順

```haskell
main = print (fromEnum '\xD800')
```

## 期待される動作

GHC と同じく受け付ける (出力は `55296`)。

## 原因

字句解析 (`achc-syntax` の `lexer.rs` の `lit_char`) が文字を Rust の `char` で持ち、トークン (`Tok::Char(char)`・`Tok::Str(String)`)
と AST のリテラルも `char`・`String` なので、サロゲートを表せない。

## 修正

- [x] 回帰テストを追加 (GHC との差分テスト `tests/achc/diff/surrogate_literals.hs`: 各エスケープの形のサロゲートの `fromEnum`・`show`・
      文字と文字列の照合・`words`、16 進の数字が続くエスケープ (`"a\xDC80b"` は U+DC80B、`\&` で区切れば U+DC80 と `b`)。
      字句解析の単体テスト `lexes_surrogates_in_literals`。出力の失敗は BUG-0062 のテストにある)。脱糖の Core の期待値
      (7 本) はサロゲートの展開の関数が 1 つ増えて変数の番号がずれただけ (`~N` をそろえると同じ)
- [x] 修正

字句解析・AST・型付きの AST は文字をコードポイント (`u32`) で、文字列のリテラルを `LitStr` (一般化した UTF-8 のバイト列。
サロゲートを含まなければ UTF-8 そのもの) で持つ。U+10FFFF を超えるコードは今までどおり `character code out of range`。
脱糖はサロゲートを含む文字列のリテラルを `prim$unpack_lit` (一般化した UTF-8 を復号する `prim$unpack_msg_from`) で、ほかは今までどおり
`prim$unpack` で展開する (サロゲートのないプログラムの Core は変わらない)。名前としての文字列 (`foreign import` の実体・`extern` の
ライブラリ・型レベルの `Symbol`) はサロゲートを U+FFFD にする。網羅性の検査で、文字列のパターンの各文字と文字のパターンを同じ
リテラルとして比べるようにした (前は `'a' : _` と `"a"` を別のリテラルとみなした)。

案: リテラルの文字をコードポイント (`u32`) で持ち、文字列のリテラルは一般化した UTF-8 のバイト列にする。Core の文字列のリテラル
(`Bytes`) もそのバイト列で、復号は `prim$unpack_msg_from` (BUG-0062。一般化した UTF-8 のサロゲートも復号する) のようにする。
文字列のリテラルの照合と表示 (型付きの AST のダンプ) も合わせる。

## メモ

- 実行時に作ったサロゲート (`chr 0xD800`・引数の不正なバイトの U+DC80〜DCFF) は BUG-0062 で GHC と同じに扱う。テストはそれで書いた。
