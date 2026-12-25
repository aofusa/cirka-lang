# cirka_to_c: CirkaLang から C のライブラリを呼ぶ

`main.cirka` が、小さな C のライブラリ `geom.c` (`geom.h`) を呼ぶ (FEAT-1041、`docs/design/08-ffi.md` §6・§7.3)。

| ファイル | 内容 |
|----------|------|
| `geom.h` `geom.c` | C のライブラリ。構造体 `Vec2` (`double` が 2 つ) の値渡しと値の返し、文脈ポインタ付きのコールバック `Visitor` |
| `Geom.cirka` | `cirka bindgen geom.h` の出力。差分が見えるように git に置く。テストが作り直して比べる (違えば失敗。`CIRKA_BLESS=1` で書き直す) |
| `main.cirka` | 構造体の値渡し・純粋な関数・`"wrapper"` で作ったコールバックと文脈ポインタ |
| `build.sh` | ビルドのコマンド (下記) |
| `expected/main.stdout` | 実行の標準出力 |

## ビルドと実行

`build.sh` は変数 `CIRKA`・`CC`・`OUT` (と、あれば `AR`) を読む。

```sh
CIRKA=target/debug/cirka CC=clang OUT=/tmp/ffi examples/ffi/cirka_to_c/build.sh
CIRKA_LEAK_CHECK=1 /tmp/ffi/cirka_to_c
```

`build.sh` の中身は、次の 3 つ。

- `cc -c geom.c` と `ar rcs libgeom.a geom.o`: C のライブラリを静的ライブラリにする。
- `cirka bindgen --syntax=v2 --module=Geom --link=geom --file='*geom.h' --pure='vec2_*' geom.h -o Geom.cirka`:
  ヘッダから宣言を作る。`--link=geom` で `extern "C" link "geom"` になり、`--pure` に合う関数は `IO` なしで宣言する。
- `cirka build -L<OUT> main.cirka`: `-L` で `libgeom.a` の場所を渡す。

コールバック (`wrap_Visitor`) で CirkaLang の関数を C へ渡し、使い終わったら `freeFunPtr` で解放する。
