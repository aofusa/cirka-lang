# FEAT-1041: 双方向 FFI のサンプル (`examples/ffi/`) と自動テスト、C との呼び出しの費用の計測

- 状態: in-progress
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P1
- 依存: FEAT-1040, FEAT-0313
- 設計: [08-ffi.md](../../design/08-ffi.md)

## 概要

Cirka と C・Rust・Python の間の呼び出しを、動くサンプルとして `examples/ffi/` に置く。CI で自動的にビルドと実行をし、出力の照合とリーク検査をする。
C と Cirka の間の呼び出しの費用を計測し、不要なヒープの確保がないことを確かめる。Phase 2B の 3 番目の単位 (P2B-3) である。

## 作業内容

- [ ] `examples/ffi/cirka_to_c/`: Cirka から C を呼ぶ (構造体の値渡し・コールバック・`cirka bindgen`)
- [ ] `examples/ffi/c_to_cirka/`: C から Cirka を呼ぶ (`.so`・`.a` と生成したヘッダをリンクして実行)
- [ ] `examples/ffi/rust_to_cirka/`: Rust から `extern "C"` で Cirka のライブラリを呼ぶ
- [ ] `examples/ffi/python_to_cirka/`: Python (`ctypes`) から `.so` を呼ぶ (文字列・構造体・コールバック)
- [ ] C と Cirka の間の呼び出しのマイクロベンチ

## 受け入れ条件

- [ ] 4 つのサンプルが CI で自動的にビルド・実行・出力の照合を通り、リーク検査で 0 件
- [ ] マイクロベンチで呼び出しごとのヒープの確保がないことを確かめ、数値をこのチケットに記録する
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 2026-12-24 に Phase 2B の指示 (P2B-3) で起票した。
