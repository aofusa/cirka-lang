# python_to_cirka: Python から CirkaLang のライブラリを呼ぶ

`demo.py` が、`c_to_cirka` のライブラリ (`demo.cirka`) を共有ライブラリとして `ctypes` で読み込んで呼ぶ (FEAT-1041、`docs/design/08-ffi.md` §10)。

| ファイル | 内容 |
|----------|------|
| `demo.py` | `argtypes`・`restype` の宣言、ヘッダに合わせた `ctypes.Structure` (大きさ・整列・欄の位置をヘッダの `_Static_assert` の値と比べる)、`CFUNCTYPE` のコールバック (文脈ポインタ付きも)、`bytes` の文字列、`cirka_rt_init`・`cirka_rt_shutdown` |
| `build.sh` | 共有ライブラリとヘッダを作るコマンド |
| `expected/main.stdout` | 実行の標準出力 |

## ビルドと実行

`build.sh` は変数 `CIRKA`・`OUT` を読む。`demo.py` は、環境変数 `CIRKA_DEMO_LIB` (共有ライブラリ) と `CIRKA_DEMO_HEADER` (ヘッダ) の絶対パスで場所を知る。

```sh
CIRKA=target/debug/cirka OUT=/tmp/ffi examples/ffi/python_to_cirka/build.sh
CIRKA_DEMO_LIB=/tmp/ffi/libdemo.so CIRKA_DEMO_HEADER=/tmp/ffi/demo.h CIRKA_LEAK_CHECK=1 \
    python3 -I examples/ffi/python_to_cirka/demo.py
```

- `cirka build --emit=cdylib --emit-header demo.h -o libdemo.so ../c_to_cirka/demo.cirka`
- リークの検査 (`CIRKA_LEAK_CHECK=1`) は CirkaLang のランタイムのもので、Python 自身の確保は数えない。結果は `cirka_rt_shutdown` が標準エラーに出す。
- Python のスレッドは CirkaLang のランタイムのスレッドではないので、そこでのスタックあふれはホストのクラッシュになる (`docs/design/08-ffi.md` §10.2)。
