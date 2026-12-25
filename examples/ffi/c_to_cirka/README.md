# c_to_cirka: C から CirkaLang のライブラリを呼ぶ

`demo.cirka` は `export "C" fn` で C の関数を書き出すライブラリ。`main.c` がそれを呼ぶ (FEAT-1041、`docs/design/08-ffi.md` §10)。

| ファイル | 内容 |
|----------|------|
| `demo.cirka` | 書き出す関数。スカラー (`Int`・`CInt`)・`double` の配列 (ポインタと長さ)・構造体 (ポインタと値)・コールバック (文脈ポインタ付きも)・C の文字列 (出力は呼び出し側のバッファ) |
| `main.c` | `cirka_rt_init` → 書き出した関数 → `cirka_rt_shutdown` (結果 0 を確かめる) |
| `panic.cirka` と `panic_main.c` | 例外の境界。panic する書き出しは、メッセージを出して `abort` する |
| `build.sh` | ビルドのコマンド (下記) |
| `expected/main.stdout` | `main_static` と `main_shared` の標準出力 |

CirkaLang が確保したメモリは C へ渡さない。バッファはすべて呼び出し側のもので、文字列の出力は `demo_greet(name, out, cap)` のように呼び出し側のバッファへ書く。

## ビルドと実行

`build.sh` は変数 `CIRKA` (`cirka`)・`CC` (C コンパイラ)・`CIRKA_INCLUDE` (`crates/cirka-runtime/include`)・`OUT` (出力先) を読む。

```sh
CIRKA=target/debug/cirka CC=clang CIRKA_INCLUDE=crates/cirka-runtime/include OUT=/tmp/ffi \
    examples/ffi/c_to_cirka/build.sh
CIRKA_LEAK_CHECK=1 /tmp/ffi/main_static
CIRKA_LEAK_CHECK=1 /tmp/ffi/main_shared
CIRKA_LEAK_CHECK=1 /tmp/ffi/panic_main      # abort する
```

`build.sh` の中身は、次の 5 つ (順に)。

1. `cirka build --emit=staticlib --emit-header demo.h -o libdemo.a demo.cirka`: 静的ライブラリ (ランタイムを含む) と C のヘッダ。
2. `cirka build --emit=cdylib -o shared/libdemo.so demo.cirka`: 共有ライブラリ (アーカイブと別のディレクトリに置く)。
3. `cc main.c -lm libdemo.a -lm -lpthread -o main_static`: 静的なリンクは `-lm` をアーカイブの前にも置く (BUG-0154)。
4. `cc main.c -Lshared -ldemo -Wl,-rpath,shared -o main_shared`: 共有ライブラリへのリンク。
5. panic の境界: `panic.cirka` を `--emit=staticlib` で作り、`panic_main.c` をリンクして `panic_main` を作る。

テストは、リリース用のランタイム (`RUNTIME=release`) で作った `main_static` を、`CIRKA_ALLOC=system` で valgrind の下でも動かし、エラー 0 と同じ出力を確かめる (リリース用のランタイムは独自のアロケータを持ち、`CIRKA_ALLOC=system` でシステムのものに替わる。リーク検査はデバッグ用だけ)。

リークの検査には、デバッグ用のランタイム (`--runtime=debug`、`build.sh` の既定) が要る。リリース用のランタイムは `RUNTIME=release` で選ぶ。
