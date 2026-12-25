# BUG-0159: Microsoft x64 で uwtable を付けるとサンクの入口が clang-23 で止まる

- 状態: todo
- 重大度: minor
- 発見箇所: FEAT-0054 / `tests/targets.rs` の `run_tests_compile_to_objects_for_each_target` / CI run 51690872572 (579a67a)
- 関連: FEAT-0054, ADR-243

## 現象

すべての関数に `uwtable` を付けた x86_64-pc-windows-msvc の IR を `clang-23 -c` すると、aCHC の 15 のプログラム
(h2/base_modules・classes・exit・ffi・ffi_callbacks・file_error・io・prelude、h3/array・bounds_negative・uarray・unique_entry・
unique_loop_shared、h4/extern_file、h5/gadt_do) が次で止まる。

```
<unknown>:0: error: Missing .seh_endepilogue in _C28Main.main$init$lam394$thk408$thk
error: cannot compile inline asm
```

名指されるのはいつもサンクの入口 (`f$thk`、`cirka_force` から C の規約で呼ばれ、`tailcc` の関数を `call` して `ret` する) である。
CirkaLang にはサンクがないので落ちない。

## 再現手順

```sh
# 07-backend.md §6 の target_fn_attrs で Microsoft x64 に " uwtable" を戻してから
cargo test --release --test targets run_tests_compile_to_objects_for_each_target
```

## 期待される動作

Microsoft x64 のすべての葉でない関数に SEH のアンワインドの情報 (.pdata・.xdata) があり、オブジェクトにできる。

## 原因

未調査。LLVM 23 の Win64 のエピローグの検査 (`.seh_startepilogue`/`.seh_endepilogue`) と、入口の `call` を末尾のジャンプにした
エピローグ (TCRETURN) との組み合わせと推測する。この環境ではビルドしないので、最小の IR は第 2 段 (Windows のランタイム) で取る。

## 修正

- [x] 当面の回避: Microsoft x64 では `uwtable` を付けない (`target_fn_attrs`。テスト `target_function_attributes`)。
  失うもの: `nounwind` の関数に SEH の情報がなく、デバッガ・クラッシュダンプはそのフレームをたどれず、SEH の例外
  (アクセス違反・ガードページ) はそこを越えてハンドラに届かない。
- [ ] 最小の IR を取り、入口の形 (`notail call` など) か LLVM の版で直して `uwtable` を戻す
- [ ] 回帰テスト (Windows の掃引で、`uwtable` 付きのサンクの入口がオブジェクトになる)

## メモ
