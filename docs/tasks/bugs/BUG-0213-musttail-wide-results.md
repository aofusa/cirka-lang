# BUG-0213: 結果が多い (箱なしの組の欄が多い) 関数の末尾呼び出しで、LLVM が `musttail` の末尾呼び出しを作れずに異常終了する

- 状態: todo
- 重大度: major
- 発見箇所: FEAT-0319 (シェル `apps/shell`) の CI (run 51822695737、`apps/shell#build`) (2026-12-25)
- 関連: FEAT-0065, ADR-049, FEAT-0319

## 現象

`cirka build --runtime=release apps/shell` が、型検査と Linter を通ったあと、LLVM のバックエンドで止まる:

```
error: clang-23 failed:
fatal error: error in backend: failed to perform tail call elimination on a call site marked musttail
clang-23: error: clang frontend command failed with exit code 70
```

利用者のプログラムでコンパイラの外部ツールが異常終了するので、内部の誤り (ICE) にあたる。

## 原因 (推定。修正のチケットで確かめる)

- 単一構築子の型を返す関数は worker/wrapper で複数の値を返す worker になる (ADR-049、組の CPR。`crates/cirka-core/src/ww.rs` の `prod_of` は欄 8 個まで)。MIR の関数は複数の結果を持ち (FEAT-0065)、LLVM では構造体を返す `tailcc` の関数になる。
- `crates/cirka-codegen-llvm/src/lib.rs` の `try_tail` は、`let (r1, ..) = call g(..); ret (r1, ..)` と `let r = call g(..); ret r` を `musttail call tailcc` にする。結果の型が同じことしか確かめない。
- x86-64 の LLVM は、構造体の戻り値をレジスタで返せる数を超えると (整数とポインタは RAX・RDX・RCX の 3 個、浮動小数点は XMM0・XMM1 の 2 個と思われる)、戻り値を隠れたポインタ (sret) に降格する。降格した戻り値の `musttail` は末尾呼び出しにできず、バックエンドが異常終了する。
- シェルの `(Sh, Out)` などの組は、入れ子の欄も含めると 3 個を超える結果になりうる。

## 再現手順

- `apps/shell` (FEAT-0319、`feat/p3b-shell-calc` の 0cc89e96) を `cirka build --runtime=release` でビルドする。
- 最小の再現は修正のチケットで作る (欄が 4〜8 個の組を返す関数どうしの末尾呼び出し。整数・ポインタ・浮動小数点の混在)。

## 期待される動作

ビルドが通り、末尾呼び出しは今までどおり保証される (相互再帰でスタックが伸びない)。

## 修正

- [ ] 回帰テストを追加 (結果の欄の数と型を変えた末尾呼び出し。相互再帰で長く回してスタックが伸びないこと)
- [ ] 修正 (案: レジスタで返せない結果を持つ関数は、明示の `sret` の引数で返し、末尾呼び出しでは呼び出し元の `sret` をそのまま渡す。または CPR の欄の数をレジスタで返せる範囲に限る)

## メモ
