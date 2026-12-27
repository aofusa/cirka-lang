# FEAT-0333: HTTP/1.1 のクライアントと URL (`Std.Net.Url`・`Std.Net.Http`) (Phase 4 P4-3a)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0327
- 設計: [20-net-http.md](../../design/20-net-http.md) (この単位で作る)

## 概要

Phase 5 の Web ブラウザに向けた HTTP のクライアント。`Std.Net` の TCP の上に、URL の解析と HTTP/1.1 を書く。TLS は FEAT-0334 で足す。

## 作業内容

- [x] 設計 (20-net-http.md と ADR-374〜377)
- [x] `Std.Net.Url`: RFC 3986 の解析 (スキーム・ホスト (名前・IPv4・IPv6 のリテラル)・ポート・パス・問い合わせ・断片)、パーセント符号化、相対の参照の解決
- [x] `Std.Net.Http`: 要求の組み立てと送信、応答の解析 (状態行・大文字と小文字を区別しないヘッダ・`Content-Length`・`Transfer-Encoding: chunked`・接続の終わりまで読む本体)、大きさの上限と時間切れ、回数を限ったリダイレクト
- [x] 同じプログラムの中のループバックの試験のサーバで、正常・チャンク・壊れた応答・大きな本体を試す

## 受け入れ条件

- [x] 壊れた入力や上限を超える入力でパニックせず、誤りの値を返す
- [x] ループバックの統合テストが通り、リーク 0
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 実装 (CI の結果を待つ。状態は `in-progress` のまま):
  - `Std.Net.Url` (`lib/cirkalang/std/Std/Net/Url.cirka`)、`Std.Net.Conn` (流れの境界)、`Std.Net.Http`。`Std.Net` に `sendSomeTimeout` を 1 つ足した。
  - 設計との違い: 応答の読み出しは `respStatus` などの名前。要求の補助は `getRequest` など。`Std.Net.Http.get` は URL の文字列を取る `fetch`。`optTotalMs`・`optMaxBody` は設定の読み出し。
  - テスト (`tests/cirkalang/run/v010/`): `net_conn_types` (型の確認)、`net_url`、`net_url_resolve`、`net_http_basic`・`framing`・`limits`・`redirect`・`timeout`・`request`・`transport`。`.stdout` は手で書いた。食い違えば bless で直す。
  - 確かめていないこと: v2 の型検査器で通るか (Std.Net.Http の継続の多い関数、`lin` を取る関数値、部分適用の `MkDialer (fakeConnect h m code)`)。
- 残り: 名前解決の期限 (`Std.Net.resolve` に期限がない)。TLS は FEAT-0334。
- 2026-12-27 の bless の実行 52086343290 (8fe5fabc): ライブラリと 11 本の試験はコンパイルでき、10 本は手書きの期待出力と一致した。
  書式の差分 (Conn・Http・Url、空白・改行・余分な括弧だけ) は a8b99633 で入れた。
  `net_http_request` の 4 行は、手書きの期待出力と実際の出力が違った。1 件ずつ決めた結果:
  - 「CR and LF in the path」「a space in the path」「CR and LF in the query」: 期待は `BadRequest request target`、実際は `BadRequest host`。
    実際の出力が設計どおり (§4: `HostName "127.0.0.1"` は最後のラベルが数字なので、要求の対象を見る前に host で拒む)。
    試験の誤りで、調べたいのは要求の対象なので、host を `HostV4 "127.0.0.1"` に直し、期待出力はそのまま残した。
  - 「a scheme in capitals」: 期待は `Io 111` (正しい要求として送られた)、実際は `BadRequest host`。理由と直し方は上と同じ。
  - ライブラリは変えていない。`/chunks-many` (1 バイトのチャンク 262,144 個) は debug と release のネイティブの実行で時間内に通った。
- 2026-12-27: 閉じる前の確かめ。f7694681 の試験の実行 (CI run 52092218644) で、fmt・clippy・cirkalang-run (161 件成功、失敗 0、リークの検査あり)・cirkalang-rest がすべて成功した。
  変更が届くのは `Std.Net` (`sendSomeTimeout` を足しただけ)・`Std.Net.{Url,Http,Conn}`・試験なので、この 4 つの群で確かめた。ほかの群は、feat/phase4 に統合した後の全体の実行で確かめる。
  レビューは合格。`/chunks-many` を valgrind で流したときの時間は P4-5 で確かめる (長すぎるときはチャンクを 65,536 個に減らす)。
