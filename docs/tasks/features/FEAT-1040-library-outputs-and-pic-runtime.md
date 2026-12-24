# FEAT-1040: ライブラリの出力 (`--emit=obj|staticlib|cdylib`)・PIC のランタイム・ランタイムの初期化と終了の C API

- 状態: in-progress
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P1
- 依存: FEAT-0047, FEAT-1026
- 設計: [07-backend.md](../../design/07-backend.md)・[05-runtime.md](../../design/05-runtime.md)・[08-ffi.md](../../design/08-ffi.md)

## 概要

今の `cirka` / `achc` は実行ファイルしか作れない。ランタイムも、実行ファイルにリンクする PIE の静的ライブラリしかない (ADR-120)。
C・Rust・Python などのプログラムから Cirka のコードを呼べるように、オブジェクト・静的ライブラリ・共有ライブラリを出力する。
あわせて、共有ライブラリに入れられる PIC のランタイムと、C の側から呼ぶランタイムの初期化と終了の API を足す。
Phase 2B (双方向 FFI) の最初の単位 (P2B-1) である。

## 作業内容

- [x] `--emit=obj|staticlib|cdylib` (`cirka`・`achc`)。出力の名前と `-o`、`--interp` との組み合わせの拒否
- [x] ライブラリの出力は PIC でコンパイルし、`cirka_main` を作らない。実行ファイルの経路の LLVM IR とリンクは変えない
- [x] PIC のランタイム (release と debug)。`main` を持たず、終了の処理でプロセスを終えない
- [x] スレッドローカルの領域を local-exec 以外の方法で読み、共有ライブラリでも動くようにする
- [x] 参照カウント付きの `cirka_rt_init` / `cirka_rt_shutdown`。何度呼んでも安全で、リーク検査 (`CIRKA_LEAK_CHECK=1`) と合う
- [x] 共有ライブラリが外に見せる記号を、ランタイムの API と書き出す関数だけにする
- [ ] MIR の書き出し (export): C の名前で呼べる関数と、その C の ABI の入口 (第 2 ラウンド)

## 受け入れ条件

- [ ] Linux で `.so`・`.a`・`.o` を作れる。`nm -D` (`.so`) と `nm` (`.a`・`.o`) で期待する記号を確かめるテストが通る
- [ ] C のプログラムから初期化と終了を繰り返し、別のスレッドからも呼ぶテストが通る。debug のランタイムのリーク検査で 0 件
- [ ] 実行ファイル (`--emit=exe`) の LLVM IR が変わらず、実行の性能に退行がない (計測をこのチケットに記録する)
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 2026-12-24 に Phase 2B の指示 (P2B-1) で起票した。
- 2026-12-24 第 1 ラウンド (P2B-1): `--emit=obj|staticlib|cdylib` (`build` だけ。`run`・`test`・`check` と `--runtime=tsan` は拒否)、
  コード生成のライブラリ様式 (`cirka_main` なし・`cirka_module_init`・`cirka_tls_addr`・hidden の記号)、ランタイムのライブラリ用の様式
  (`target/rt-pic`・`target/rt-pic-debug`、`--cfg cirka_lib`)、`cirka_rt_init` / `cirka_rt_shutdown` (`cirka_lib.h`)、`CIRKA_AR`・`CIRKA_NM` を足した。
  設計は ADR-236 (出力とランタイムの様式)・ADR-237 (ライブラリの TLS)・ADR-238 (初期化と終了)。テストは `tests/driver.rs` の
  `library_outputs_link_into_a_c_host` (CirkaLang と aCHC、release と debug、記号の検査、C のホストを 3 通りにリンクして 2 つのスレッドから
  初期化と終了を繰り返す、リーク 0) と各クレートの単体テスト。staticlib の数学関数の問題は BUG-0154 に分けた。受け入れ条件の確認
  (CI と性能の計測) と第 2 ラウンド (export) が残る。
