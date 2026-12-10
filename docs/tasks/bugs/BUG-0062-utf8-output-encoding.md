# BUG-0062: 出力の符号化がサロゲートと U+DC80〜DCFF の文字を GHC と違って扱う

- 状態: done
- 重大度: minor
- 発見箇所: BUG-0061 (GHC 9.4 の復号の振る舞いを調べていて)
- 関連: BUG-0061, BUG-0063, BUG-0068, FEAT-0148

## 現象

aCHC の文字列からバイト列への符号化は、UTF-8 で表せないサロゲート (U+D800〜DFFF) を GHC と違って扱う。

- `putStr`・`putChar` (ランタイムの `cirka_write_char`) は U+FFFD にして書き、失敗しない。
- 標準エラーとファイルへの書き込み・ファイル名・環境変数の名前 (`prims.core` の `prim$pack`)・`withCString` などは、一般化した UTF-8
  (`\xED\xA0\x80`) の不正なバイト列にする。
- `error` のメッセージを捕まえると、BUG-0061 の厳しい復号でサロゲートが U+DC00 + バイトの 3 文字に変わる。捕まらなければ
  不正なバイト列をそのまま表示する。

## 再現手順

```haskell
import Data.Char (chr)
main = putStrLn ("x" ++ [chr 0xD800] ++ "y")   -- aCHC は x�y、GHC は x を書いて <stdout>: commitBuffer: invalid argument (...)
```

## 期待される動作

GHC 9.4 (Docker の `ghc`、2026-12-09 に確かめた) と同じにする。GHC は出力の先ごとに違う符号化を使う。

| 出力の先 | GHC の符号化 | サロゲート |
|----------|--------------|------------|
| ハンドル (標準出力・標準エラー・ファイル) | ロケール (`UTF-8`、失敗はエラー) | その前の文字を書いて `IOError` の `InvalidArgument` (`cannot encode character '\55296'`)。位置はバッファなしと `hPutChar` で `hPutChar`、バッファがあれば `commitBuffer`、`withFile` の中・`writeFile`・`appendFile` で `withFile`。ハンドルはその後も使える。U+DC80〜DCFF も失敗する |
| ファイル名 | ファイルシステム (`//ROUNDTRIP`) | U+DC80〜DCFF はバイト 0x80〜0xFF、ほかは開く前に `<path>: openFile: invalid argument (cannot encode character '\55296')` |
| 環境変数の名前 (`getEnv`・`lookupEnv`)・`withCString` など | 外部 (`//IGNORE`) | 落とす (`lookupEnv "A\xD800\&B"` は `AB` を引く) |
| 捕まらなかった例外の表示 | 外部 (`//IGNORE`) | 落とす (`error "a\xD800\&b"` は `prog: ab`) |

`error` のメッセージは文字列なので、捕まえた `ErrorCall` はサロゲートを保つ。バッファのある書き込みでは、確定 (BUG-0063) する単位の中で
サロゲートより後の文字も評価され、その例外が先に投げられる (`putStr ("a\xD800" ++ error "boom")` は `boom`)。

## 原因

文字列の符号化が出力の先によらず 2 通り (U+FFFD にするものと一般化した UTF-8) しかなく、失敗を報告する経路がなかった。

## 修正

- [x] 回帰テストを追加 (`tests/achc/diff/output_encoding`・`output_encoding_uncaught`・`output_encoding_hook`・
      `output_encoding_stdout` (GHC と比べる)、`tests/achc.rs` の `achc_uncaught_hook_only_when_raising`、
      ランタイムの `utf8.rs` の `surrogates_in_generalized_utf8`・`pieces_without_surrogates`、`io.rs` の
      `commits_stop_at_a_surrogate`・`put_char_refuses_surrogates`)
- [x] 修正

- ハンドルへの書き込みは BUG-0063 の確定の単位で行い (05-runtime.md §5、ADR-149)、サロゲートは一般化した UTF-8 で積んで印を付ける。
  確定 (`cirka_put_commit`) はその前までを書いて `コード + 1` を返し、ライブラリ (`cirkaPutError`) が GHC の位置の `IOError` を投げる。
  `hPutChar` (`cirka_put_char`) はサロゲートを書かずに返す。
- 標準のハンドル (`<stdout>`・`<stderr>`) の失敗は、`IOError` の値ではなく GHC の文言 (`<stdout>: commitBuffer: invalid argument
  (cannot encode character '\57343')`) のランタイムのメッセージで投げる (文言はランタイムの `cirka_std_put_message` が作り、
  `prim$std_put_failed` が投げる。ライブラリで `++` で作ると、出力をインライン化した所が大きくなり、`h3/when_loop` のループで
  case-of-case が働かず反復ごとに箱を作った)。捕まらなければランタイムが GHC と同じに
  表示し、捕まえるとメッセージの表 (`cirkaRuntimeException` の `cirkaStdIOError`、14-achc-advanced.md §2.2) が同じ `IOError` に戻す。
  値で投げると、出力するすべてのプログラムが捕まらなかった例外のフックと `IOError` の `show` を持つ (60〜70 KB 大きくなり、
  FEAT-0145 の「`error` だけのプログラムはフックを持たない」が成り立たなくなる) ため。ファイルのハンドルは値のまま (開く操作が
  すでに `IOError` を値で投げる)。
- ファイル名は `prim$pack_fs` (U+DC80〜DCFF をバイトに) で渡し、ほかのサロゲートは `cirkaCheckPath` が開く前に投げる。
  環境変数の名前はサロゲートを落とし、`cirkaEncodeUtf8` (`withCString` など) も落とす。
- `prim$exn_message` は `prim$unpack_msg_from` (一般化した UTF-8 のサロゲートも復号する) で読む。
- ランタイムの `report_error` (インタプリタの `cirka_report_error`・`cirka_panic_bytes` も) はメッセージのサロゲートを落として書く。
  判定は `utf8.rs` (`first_surrogate`・`without_surrogates`) で、インタプリタと共有する。
- 結合テストの `cirka-stats:` の行の読み取り (`tests/lib.rs` の `stat`) は、プログラムの標準エラーへの出力が改行で終わらないとき
  その後ろに続く行も読む (`output_encoding` の標準エラーは `ux` で終わる)。

## メモ

- aCHC には `setEnv` がない (GHC の `setEnv` はファイルシステムの符号化で、U+DC80〜DCFF 以外のサロゲートは
  `recoverEncode: invalid argument (cannot encode character ...)`)。
- `die` は `hPutStrLn stderr` と同じく 1 文字ずつ書くので、サロゲートの前の文字が書かれてから失敗する。
- aCHC のリテラルにはサロゲートを書けない (BUG-0068) ので、テストは `chr` で作る。再現手順の `"x\xD800y"` も今は E0101 になる。
