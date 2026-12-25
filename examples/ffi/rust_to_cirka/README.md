# rust_to_cirka: Rust から CirkaLang のライブラリを呼ぶ

Rust のプログラムが、`c_to_cirka` のライブラリ (`demo.cirka`) を C の ABI で呼ぶ (FEAT-1041、`docs/design/08-ffi.md` §10)。

| ファイル | 内容 |
|----------|------|
| `Cargo.toml` | 空の `[workspace]` を持つ独立した Cargo プロジェクト (リポジトリのワークスペースには入らない)。依存はない |
| `build.rs` | `CIRKA_FFI_LIB_DIR` の `libdemo.a` (静的、`CIRKA_FFI_LINK=static`) か `libdemo.so` (共有、既定) をリンクする。共有では rpath に同じディレクトリを入れ、静的では `-lm`・`-lpthread` を渡す。生成したヘッダ `demo.h` の `struct Point` の大きさ・整列・欄の位置を読み、定数にする |
| `src/main.rs` | 手で書いた `extern "C"` の宣言と `#[repr(C)] struct Point`。大きさ・整列・位置が `demo.h` と同じことをコンパイル時に確かめる。`cirka_rt_init` → 呼び出し → `cirka_rt_shutdown` |
| `build.sh` | ビルドのコマンド (下記)。静的なアーカイブと共有ライブラリの両方でリンクした 2 つのプログラムを作る |
| `expected/main.stdout` | 実行の標準出力 |

## ビルドと実行

`build.sh` は変数 `CIRKA`・`OUT` (と、あれば `CARGO`) を読む。

```sh
CIRKA=target/debug/cirka OUT=/tmp/ffi examples/ffi/rust_to_cirka/build.sh
CIRKA_LEAK_CHECK=1 /tmp/ffi/target-static/release/rust_to_cirka   # 静的なアーカイブ
CIRKA_LEAK_CHECK=1 /tmp/ffi/target/release/rust_to_cirka          # 共有ライブラリ
```

- `cirka build --emit=staticlib --emit-header demo.h -o libdemo.a ../c_to_cirka/demo.cirka` と `--emit=cdylib -o libdemo.so`: 静的なアーカイブ・共有ライブラリとヘッダ。
- `CIRKA_FFI_LIB_DIR=<OUT> CIRKA_FFI_LINK=static cargo build --offline --locked --release --target-dir <OUT>/target-static`: アーカイブをリンクした Rust のプログラム。
  アーカイブの大域の定義は C の API と書き出した関数だけなので (ADR-289)、ランタイムの `rust_begin_unwind`・`rust_eh_personality` は Rust の std の記号とぶつからない (BUG-0195)。
- `CIRKA_FFI_LIB_DIR=<OUT> CIRKA_FFI_LINK=shared cargo build ... --target-dir <OUT>/target`: 共有ライブラリをリンクした Rust のプログラム。

`--locked` なので、コミット済みの `Cargo.lock` は書き換わらない。cargo は変数 `CARGO` (既定は `cargo`) のもの。テストは外側の `cargo test` と同じ cargo を渡すので、同じ版の Rust でビルドされる。
テストは、外側の `cargo test` が設定した `CARGO_TARGET_DIR` などを消してから `build.sh` を動かす。出力は両方とも `expected/main.stdout` と同じで、
テストは共有ライブラリを消してから静的なプログラムを動かし、共有ライブラリに頼っていないことを確かめる。
