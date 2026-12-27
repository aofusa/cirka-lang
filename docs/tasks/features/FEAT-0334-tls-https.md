# FEAT-0334: TLS の包みと HTTPS (`Std.Net.Tls`) (Phase 4 P4-3b)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0333
- 設計: [20-net-http.md](../../design/20-net-http.md) §9・§12 (ADR-381〜383)

## 概要

`Std.Net.Http` で `https` を扱う。TLS は自前で実装せず、OS のライブラリを使う。Linux では OpenSSL 3 (`libssl`) を使う。Windows (Schannel) と macOS (Security) は、同じ API の後ろに P4-4 以降で足す。

## 作業内容

- [x] TCP の接続の上の TLS のクライアント (SNI。既定で証明書とホスト名を検証する。試験のために CA を足せる)
- [x] 検証を黙って無効にする道を作らない
- [x] `Std.Net.Http` の `https`
- [x] 試験: 自己署名の CA とサーバの証明書を試験の実行時に作り (秘密鍵を git に入れない)、ループバックの TLS サーバと通信する。証明書の誤りとホスト名の不一致を拒むことも試す
- [x] Docker イメージに要るものがあれば足す (`libssl-dev` など)

## 受け入れ条件

- [x] ループバックの HTTPS の統合テストが通り、リーク 0
- [x] 誤った証明書・違うホスト名への接続が拒まれる
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 2026-12-27: 設計 (20-net-http.md §12、ADR-381〜383) を書いた。レビューの後に実装する。
- 2026-12-27: 実装と試験を書いた (Std.Net.Tls、Dialer に `erased clk`、試験 net_tls_capture / pure / basic / verify / close / concurrent / deadline と C の補助 net_tls_server.h、Dockerfile に libssl-dev)。ビルドと実行はまだ (Docker で走らせ、期待出力の bless が要るものを確認する)。鍵と証明書は試験の実行時にメモリ上で作り、git には入れない。
- 2026-12-27: `SSL_CTX` は接続ごとに作って `SSL_new` の直後に解放している。同じ設定の接続で `SSL_CTX` (と読み込んだ信頼する認証局) を共有するのは Phase 5 の作業とする (バグチケットは起票しない)。
- 2026-12-27: レビューの 5 点を直した。`SSL` に触れる区間をすべて `takeMVar`〜`putMVar` の間に入れた (表を分解して 2 つのスレッドから使っても、`SSL_read` の最中に `SSL_free` しない)。長さ 0 の送信は `Ok 0`、受信は `Err` (`EINVAL`)。試験のサーバに `accept` の期限 (20 秒) と SNI の記録を足し、`net_tls_concurrent` の失敗する側を TLS 1.1 だけのサーバにした (混線がないことの証明ではない)。**`net_tls_close` の 413 の場合は送信が成功するので、送信の失敗の後に応答を読む `ReadOnly` の経路は試験していない** (時間に依存する試験は足さない)。
- 2026-12-27: 閉じた。TLS の実行試験 (net_tls_* の 7 本) は 52102787705 (9b0c7192、run 179/0) で通り、P4-3b の最後の版 (lint の掃除の直し ce0ca5fa・2db26817 を含む) を含む木 6b40aa81 の 52117525978 で unit (ライブラリの lint の掃除) と実行試験 (193/0/0) が通った。memcheck の実行 52109290227 (`ci-memcheck: 1`・`ci-cases: net_tls_`) で、7 ケースのネイティブの実行 14 回が valgrind を通り、外したもの 0、エラー 0 (抑制なし)。Phase 4 のバッチ 1 の全体の実行 (番号は FEAT-0336 に記録) でも確かめる。そこで net_tls か unit が落ちたら、main に入れる前に in-progress に戻す。
