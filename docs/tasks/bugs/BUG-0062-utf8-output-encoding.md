# BUG-0062: 出力の符号化がサロゲートと U+DC80〜DCFF の文字を GHC と違って扱う

- 状態: todo
- 重大度: minor
- 発見箇所: BUG-0061 (GHC 9.4 の復号の振る舞いを調べていて)
- 関連: BUG-0061, FEAT-0148

## 現象

aCHC の文字列からバイト列への符号化 (`putStr`・`hPutStr`・`writeFile`・ファイル名・`withCString`) は、サロゲート (U+D800〜DFFF) も
ほかの文字と同じ式で 3 バイトにする (要確認)。結果は不正な UTF-8 になる。

## 再現手順

```haskell
main = putStrLn "x\xD800y"
```

## 期待される動作

GHC 9.4 (Docker の `ghc` で確かめた) と同じにする。

- ハンドル (ロケールの符号化、失敗はエラー): 前の文字を書いてから `<stdout>: commitBuffer: invalid argument (cannot encode character '\55296')`
  (ファイルのハンドルの位置も確かめる)。
- ファイル名・環境変数・引数 (`//ROUNDTRIP`): U+DC80〜DCFF はバイト 0x80〜0xFF に戻す (BUG-0061 で `getArgs` が作る文字が
  元のファイル名に戻る)。ほかのサロゲートの扱いを確かめる。
- `withCString` など (`//IGNORE`): 符号化できない文字を落とすかを確かめる。

## 原因

## 修正

- [ ] 回帰テストを追加
- [ ] 修正

## メモ

- BUG-0061 の後、`prim$unpack` は一般化した UTF-8 のサロゲート (`\xED\xA0\x80`) を不正な列として U+DC00 + バイトの 3 文字にする。
  `prim$pack` と往復させる文字列 (例外のメッセージ `prim$exn_message` など) の孤立したサロゲートが変わるので、`pack` で
  U+DC80〜DCFF をバイトに戻すと往復する (ファイル名と同じ規則)。
