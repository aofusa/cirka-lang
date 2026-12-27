# BUG-0123: Prelude の `show` が、UTF-8 でない文字列で範囲の外を読み、別のバイトを書く

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0307 項目 3 (BUG-0111 の修正の、前後のバイト単位の一致の確認)
- 関連: BUG-0111

BUG-0111 の修正の前からある。修正はこの振る舞いをバイト単位で保った (前後のライブラリで出力が一致する)。

## 現象

`String` は UTF-8 であることを保証しない (`IO.getLine` は行のバイトをそのまま返す)。`putStrLn` はバイトをそのまま書くが、
`impl Show String` の `show` (と `print`) は UTF-8 でないバイトで次のようになる。

- 最後の符号点が文字列の終わりで切れていると、範囲の外を読んで止まる: 行 `x\xc3`・`\xf0`・`ok\xe2`・`abc\xe2\x82`・
  `\xff\xff` の `print` は、どれも `<prog>: index out of bounds` で終了コード 1。
- 符号点にならないバイトを別の符号点として読み、別のバイトを書く。後ろの ASCII の文字が消えることもある。たとえば改行を除く
  0〜255 のバイトに `END` を続けた行 (258 バイト) の `print` は 232 バイトで、`D"` で終わる。`\xfe` を 4 バイトの符号点の
  先頭と見て `\xfe \xff E N` を 1 つの符号点 (4,186,382) として読み、`\xff\xbe\x84\x8e` を書くので、`EN` が消える。

## 再現手順

```sh
# BUG-0111 の q_show (1 行を読んで print する)
printf 'x\xc3\n' | ./q_show; echo "exit $?"            # q_show: index out of bounds、exit 1
printf '\xfe\xffEND\n' | ./q_show | od -c               # 入力の EN が出力にない
```

## 期待される動作

`show` は任意のバイトの文字列で止まらず、UTF-8 の符号点にならないバイトのほかは前と同じ文を書く。符号点にならないバイトの
書き方 (文字列のリテラルのエスケープで書くか、U+FFFD にするか) は決める必要がある。リテラルに書き戻せる形がよい。

## 原因

`lib/cirkalang/core/Prelude.cirka` の `utf8Len` は先頭のバイトだけで符号点の長さを決め、`utf8At` は続くバイトが継続
バイト (`10xxxxxx`) であることも、文字列の中にあることも確かめずに読む (`primStrIndex` の範囲の検査で止まる)。読んだ値は
範囲の外 (負や 0x10FFFF より大きい値) にもなり、`writeUtf8` (修正前は `primCharToStr`) はそれをそのまま符号化する。

## 修正

- [x] 回帰テストを追加 (切れた最後の符号点、継続バイトでないバイトが続く先頭のバイト、単独の継続バイト、0〜255 のすべての
      バイト): `tests/cirkalang/run/v010/show_invalid_utf8` (v2。入力は `.stdin`)
- [x] 修正: `lib/cirkalang/core/Prelude.cirka` の `utf8Len`・`utf8At` (と `utf8Tail`・`byteIn`・`utf8Bytes`)

## 確認

- CI: 期待出力を更新する run 51169062478 (74efac7・8d34bcd の上) で、cirkalang-run・cirkalang-rest・misc・unit・lint が成功した。
  変わった期待出力は新しいテストの `.stdout` だけ (760 バイト、15 行)。その sha256 は、Python の `decode('utf-8', 'replace')` と
  `show` の書き方から求めた値と一致した。試験の run 51172298421 (0be036e) では cirkalang-run (339 件が成功、失敗 0) と runtime が
  成功した。aCHC のジョブは、変更が CirkaLang の Prelude だけなので走らせていない。
- 独立したレビュー (読むだけ): 指摘なし。確かめたこと:
  - 大きさを数える `shownSize` と書く `writeShown` が同じ `utf8Len` で進む (460 万のモデルの入力で確かめた)。
  - 読み書きは範囲を検査する `BytesGet`・`BytesSet` になる。
  - 1〜2 バイトのすべての入力と、3〜5 バイトの境界の並びで、Python と同じ出力になる。
  - 正しい UTF-8 の出力は前と同じで、仕事は線形。
  - テストは bb451a2 で失敗する。
- 重大度は minor のまま。前のコードでも読み出しは範囲を検査するので、範囲の外は読まずに異常終了した (index out of bounds)。
- 2026-12-27: main b7cec28c に合わせた枝 (int/owner-0123-0124 e801336f) で、GitHub CI の IR のゲートと `ci-bench` を流した (run 52071701245、基準 main b7cec28c)。
  - IR: 800 のうち 755 が同じ、45 が変化、2 が追加 (`show_invalid_utf8`)。変化したのは `show`・`print`・`Show` を使う CirkaLang の試験 22 本 (とその debug 版など) だけで、1 本あたり約 8.4 KB 増えた。aCHC と bench の IR は変わらない。selfhost は `show` を使わない。
  - `ci-bench` (24 本): 実行時間の比の幾何平均 0.991、命令数 1.0044。印は `session` の 2 本だけで、IR が基準と同じなので揺れ (`ir.noisy`)。
  - bench の IR が変わらないので、24 本のどれも文字列の `show` を通らない。正しい UTF-8 の文字列の `show` そのものの時間は、まだ測っていない (仕事が線形であることはレビューで確かめた)。

## メモ

- Prelude で `utf8Len` と `utf8At` を使うのは `show` (`shownSize`・`writeShown`) だけ。`Data.String` の `chars` は
  同じ先頭のバイトの規則で読むが、切れた符号点の足りないバイトを 0 と見なす (止まらない)。二つの読み方を合わせて決める。

### 決定 (正しくない列の書き方)

- リテラルは任意のバイトを書けない。字句解析は `\xNN` を文字 U+00NN と読み、NN ≥ 80 では UTF-8 の 2 バイトになる。書き戻せる形は
  言語を変えないと作れない (この範囲の外)。
- `show` は、正しくない列の最大の部分 (maximal subpart) ごとに U+FFFD (EF BF BD) を 1 つ書く。Unicode の推奨の方法で、Rust の
  `String::from_utf8_lossy` (と Python の `decode('utf-8', 'replace')`) と同じ。最大の部分は、正しい列の始まりになる最長のバイト列で、
  少なくとも 1 バイト。その後ろは、最大の部分を続けられなかった最初のバイトから読み直すので、後ろの ASCII の文字は欠けない。
- 正しくないのは: どの列も始めないバイト (継続バイト 80〜BF と C0・C1・F5〜FF)、足りないか文字列の終わりで切れた継続バイト、
  冗長な形 (E0 の後の 80〜9F、F0 の後の 80〜8F)、サロゲート (ED の後の A0〜BF)、U+10FFFF より大きい値 (F4 の後の 90〜BF)。
- 正しい UTF-8 の文字列の `show` は前とバイト単位で同じ。`putStrLn` などほかの操作は、バイトをそのまま書く。

### 修正の形

- `utf8Len s i` は位置 `i` の列を調べ、正しい列ならそのバイト数、正しくなければ最大の部分のバイト数の符号を反転した値を返す。
  先頭のバイトで 2 バイト目の範囲 (E0: A0〜BF、ED: 80〜9F、F0: 90〜BF、F4: 80〜8F、ほか 80〜BF) を決め、`utf8Tail` が続くバイトを
  文字列の中にあるかと合わせて順に調べる。`utf8At s i m` は負の `m` で 65533 を返す。`shownSize` と `writeShown` は同じ
  `utf8Len` の値で進む (`utf8Bytes`) ので、大きさの計算と書き込みはすべてのバイトで一致する。
- 1 バイトあたりの仕事は定数のまま (読み直しはない)。ASCII は前と同じく比較 1 回で 1 を返す。継続バイトは `byteIn` と
  `utf8At` で 2 回読む。確保は増えない (`Int` と `Bool` だけ)。
- `Data.String` の `chars` は同じ先頭のバイトの規則で読み、切れた符号点の足りないバイトを 0 と見なす (止まらない)。このチケットの
  範囲は Prelude の `show` だけにした。`chars` は `Char` を返すので、U+FFFD にするかは標準ライブラリの設計 (FEAT-0301) で決める。
- 凍結した legacy のライブラリ (`tests/cirkalang/fmt-to-v2/lib/Prelude.cirka`、`--to-v2` の変換の題材) は変えない。

### 回帰テストの期待するバイト

`show_invalid_utf8.stdin` の各行 (`\xNN` はバイト、`|` は区切り) と、`print` が書くべき行 (`�` は EF BF BD)。

| 入力 | 出力 |
|------|------|
| `x\xc3` | `"x�"` |
| `\xf0` | `"�"` |
| `ok\xe2` | `"ok�"` |
| `abc\xe2\x82` | `"abc�"` |
| `\xff\xff` | `"��"` |
| `\xfe\xffEND` | `"��END"` |
| `a\xe0\x80\xafb\|\xc0\xaf\|\xf0\x80\x80\x80` (冗長な形) | `"a���b\|��\|����"` |
| `\xed\xa0\x80\|\xed\xbf\xbf` (サロゲート) | `"���\|���"` |
| `\xf4\x90\x80\x80\|\xf5\x80\x80\x80` (U+10FFFF より大きい) | `"����\|����"` |
| `\xe2\x82A\|\xf0\x9f\x98A\|\xe2A\x82\|z\xf0\x9f\x98` | `"�A\|�A\|�A�\|z�"` |
| 正しい形の境目: U+007F・U+0080・U+07FF・U+0800・U+D7FF・U+E000・U+FFFD・U+FFFF・U+10000・U+10FFFF | 入力のバイトのまま、`"` で囲む |
| `é\xff€\xc3😀"\x80\` とタブ | `"é�€�😀\"�\\\t"` |
| 改行を除く 0〜255 のバイトと `END` (258 バイト) | 520 バイト: `"`、00〜7F (09・0D・22・5C は `\t` `\r` `\"` `\\`)、80〜FF の各バイトに `�`、`END"` |
| `\xf4\x8f` | `"�"` |
| `\xe0\xa0` | `"�"` |

期待する標準出力の全体は 760 バイト (15 行)。入力を Python の `decode('utf-8', 'replace')` で読んで `show` のエスケープを
したものと同じで、その sha256 は `577c534d6b3cdf17641c841fa53b5d85c7dfb86d5b6c96eea0e2bebd20bd8dd4`。
