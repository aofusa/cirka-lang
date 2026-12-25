# BUG-0154: `--emit=obj|staticlib` の静的なリンクで、数学関数が compiler-builtins の弱い記号に解決されうる

- 状態: todo
- 重大度: minor
- 発見箇所: FEAT-1040 (P2B-1 第 1 ラウンド、設計の検討)
- 関連: FEAT-1040, BUG-0028

## 現象

`--emit=staticlib` の `lib<stem>.a` は、ランタイムのアーカイブの写しにモジュールのオブジェクトを足したもの (07-backend.md §4.1)。
ランタイムのアーカイブには、Rust の compiler-builtins の数学関数 (`cbrt`・`fma`・`floor` など) が弱い記号として入っている。
モジュールがこれらを呼ぶと、ホストのリンク (`cc main.c lib<stem>.a -lm -lpthread`) で、リンカがアーカイブを走査する間に
同じアーカイブの弱い記号に解決しうる。すると、C ライブラリの関数と結果や性能が変わる (BUG-0028 と同じ問題)。

同じことは次でも起きる。

- `--emit=obj`: 利用者が `cc main.c <stem>.o <runtime-pic>/libcirka_rt.a -lm` とリンクすると、モジュールの呼び出しがランタイムの
  アーカイブの弱い記号に解決されうる。
- ホスト自身の呼び出し: `main.c` が `floor` を呼ぶと、`-lm` より前にあるアーカイブ (`lib<stem>.a` やランタイム) の弱い記号が
  それを満たしうる。

実行ファイルと `cdylib` では、`-lm` をランタイムより前に置くので起きない。当面の回避は、ホストのリンクで `-lm` を Cirka の
オブジェクト・アーカイブの前にも置くこと (07-backend.md §4.1、08-ffi.md §10.1。`build` の注意もそう出し、`tests/driver.rs` の
ホストのリンクもそうする)。

`tests/driver.rs` の C のホストは、自分でも `floor` を呼ぶ (コンパイラに値の分からない `argc` から)。テストが示すのは、`-lm` を前に置いた
リンクが通り、その呼び出しが正しい値を返すことだけである。どの定義に解決されたか (libm か compiler-builtins の弱い記号か) は
確かめない。後ろだけに `-lm` を置いたときに起きることも再現しない。

## 再現手順

```sh
# 数学関数 (例: floor) を呼ぶプログラムで
cirka build --emit=staticlib -o libm_user.a m_user.cirka
cc main.c libm_user.a -lm -lpthread -Wl,-Map,out.map
# out.map で floor がアーカイブのメンバから来ていないかを見る
```

## 期待される動作

モジュールの数学関数の呼び出しは、C ライブラリ (libm) の関数に解決される。

## 原因

アーカイブの中の解決の順序 (未定義の記号を、同じアーカイブのメンバで先に解決する)。

## 修正

- [ ] 回帰テストを追加
- [ ] 修正 (案: アーカイブに入れる前にランタイムの compiler-builtins の数学関数を局所化する (`llvm-objcopy --localize-symbol`)、
      またはモジュールとランタイムを `ld -r` で 1 つのオブジェクトにまとめ、数学関数を未定義のまま残す)

## メモ

- 2026-12-24 に FEAT-1040 の作業中に起票した。
- 2026-12-25 (BUG-0195、ADR-289): `staticlib` では起きなくなる。アーカイブを作るときに、ランタイムの写しで弱い大域の定義のうち C の数学関数の名前
  (`floor`・`fma` ...) を `llvm-objcopy --localize-symbols` で局所にしてから、モジュールと 1 つのオブジェクトにまとめる (`clang -r`)。
  モジュールとランタイムの数学関数の呼び出しは未定義のまま残り、ホストの `-lm` が解決する。ホスト自身の呼び出しも、アーカイブの記号に
  取られない (アーカイブは数学関数を大域に持たない)。`tests/driver.rs` の `staticlib_keeps_only_the_api_and_the_exports_global` が、
  `floor` を呼ぶプログラムの `staticlib` で `floor` が未定義 (`U`) で、大域の `floor` の定義がないことを確かめる。
  `--emit=obj` は残る (利用者がランタイムのアーカイブをリンクするので、`-lm` を前に置く回避のまま)。状態は主セッションが決める。
- 2026-12-25 状態は todo のまま: `staticlib` は BUG-0195 で直ったが、`--emit=obj` (利用者がランタイムのアーカイブをリンクする) が残る。
