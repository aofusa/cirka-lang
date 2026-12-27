# FEAT-0334: TLS の包みと HTTPS (`Std.Net.Tls`) (Phase 4 P4-3b)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0333
- 設計: [20-net-http.md](../../design/20-net-http.md) §9・§12 (ADR-381〜383)

## 概要

`Std.Net.Http` で `https` を扱う。TLS は自前で実装せず、OS のライブラリを使う。Linux では OpenSSL 3 (`libssl`) を使う。Windows (Schannel) と macOS (Security) は、同じ API の後ろに P4-4 以降で足す。

## 作業内容

- [ ] TCP の接続の上の TLS のクライアント (SNI。既定で証明書とホスト名を検証する。試験のために CA を足せる)
- [ ] 検証を黙って無効にする道を作らない
- [ ] `Std.Net.Http` の `https`
- [ ] 試験: 自己署名の CA とサーバの証明書を試験の実行時に作り (秘密鍵を git に入れない)、ループバックの TLS サーバと通信する。証明書の誤りとホスト名の不一致を拒むことも試す
- [ ] Docker イメージに要るものがあれば足す (`libssl-dev` など)

## 受け入れ条件

- [ ] ループバックの HTTPS の統合テストが通り、リーク 0
- [ ] 誤った証明書・違うホスト名への接続が拒まれる
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 2026-12-27: 設計 (20-net-http.md §12、ADR-381〜383) を書いた。レビューの後に実装する。
