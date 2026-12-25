# examples/ffi: C・Rust・Python と CirkaLang の間の呼び出し

Phase 2B の双方向 FFI のサンプル (FEAT-1041、`docs/design/08-ffi.md` §10)。CI が `tests/ffi_examples.rs` で、ビルド・実行・出力の照合・リーク検査をする。

| ディレクトリ | 向き | 内容 |
|--------------|------|------|
| [`c_to_cirka/`](c_to_cirka/) | C → CirkaLang | `export "C" fn` のライブラリ (静的・共有) と C のプログラム、panic の境界 |
| [`cirka_to_c/`](cirka_to_c/) | CirkaLang → C | C のライブラリ、`cirka bindgen` の宣言、構造体の値渡しとコールバック |
| [`rust_to_cirka/`](rust_to_cirka/) | Rust → CirkaLang | 独立した Cargo プロジェクト。ヘッダとの構造体のレイアウトの照合 |
| [`python_to_cirka/`](python_to_cirka/) | Python → CirkaLang | `ctypes` で共有ライブラリを呼ぶ |

呼び出しの費用の計測は [`bench/ffi/`](../../bench/ffi/)。

## 動かし方

各ディレクトリの `build.sh` が、利用者の打つコマンドを並べたもの。次の変数から場所を読む (スクリプトの先頭に説明がある)。相対パスでもよい (スクリプトが自分のディレクトリへ移る前に、絶対パスにする。`clang` のような名前だけの指定は `PATH` から探す)。

| 変数 | 内容 |
|------|------|
| `CIRKA` | `cirka` の実行ファイル |
| `CC` | C コンパイラ (clang) |
| `CIRKA_INCLUDE` | `cirka_lib.h` のあるディレクトリ (`crates/cirka-runtime/include`) |
| `OUT` | できたものの置き場 (`cirka` のビルドのディレクトリもここに置く) |
| `RUNTIME` | `debug` (既定。`CIRKA_LEAK_CHECK=1` のリーク検査にはこれが要る) か `release` |

手で動かす例は、各サンプルの README を見る。テストは、リポジトリの直下で次のように動かす (Docker のコンテナの中で)。

```sh
cargo test -p cirka-integration --test ffi_examples        # 出力の照合を更新するときは CIRKA_BLESS=1
```

## 決まり

- CirkaLang が確保したメモリは C へ渡さない。出力は呼び出し側のバッファへ書く。
- 使う前に `cirka_rt_init`、使い終わったら `cirka_rt_shutdown` を呼ぶ (結果 0 を確かめる)。
- 静的なリンクは `-lm` を CirkaLang のアーカイブの前にも置く (BUG-0154)。Rust の例 (`rust_to_cirka`) は静的なアーカイブも共有ライブラリもリンクする (アーカイブの大域の定義は C の API と書き出した関数だけなので、ランタイムの記号が Rust の std とぶつからない。BUG-0195、ADR-289)。
- `rust_to_cirka` はこのリポジトリのワークスペースに入らない (自分の `[workspace]` を持つ)。
