# BUG-0192: `import A as A;` は通るが、`A.x` が「import していない」になる

- 状態: todo
- 重大度: minor
- 発見箇所: FEAT-0313 のテスト `emit_header_names_and_clashes` の入力 (`tests/driver/exports/clash/Main.cirka`、2026-12-25 の bless の実行)
- 関連: FEAT-0313

## 現象

モジュールの名前と同じ別名で import すると、別名の検査 (E1120) は通るのに、修飾名を使った所で E1101 になる。

```text
error[E1101]: module `A` is not imported
11 | export "C" fn both(p : Ptr A.Pt, q : Ptr B.Pt) -> IO () { pure () }
   |                            ^^^^ add `import A`
```

## 再現手順

```cirka
module Main;
import A as A;
fn f(p : A.T) -> A.T { p }
```

## 期待される動作

spec-v0.1.0.md §1.1 のとおり、`import A as A;` は修飾名 `A.x` だけで見せる (別名とモジュールの名前が同じなので、書いた修飾はそのまま別名になる)。

## 原因

`cirkalang-resolve` の `lookup_global` は、別名を引いたあと「書いた修飾がモジュールの名前と違うこと」を import の条件にしている
(`aliases.values().any(|t| *t == m) && q.module.join(".") != m`)。これは `import A.B as C;` のときに `A.B.y` を隠すための条件だが、
別名がモジュールの名前と同じだと、別名で書いた `A.x` まで隠してしまう。書いた修飾が別名の表にあるかで決めればよい。
型の中の修飾名 (`member_of_type` の側) も同じ形かを確かめる。

## 修正

- [ ] 回帰テストを追加 (`import A as A;` と `A.x`、`import A.B as C;` で `A.B.y` が隠れたままであること)
- [ ] 修正

## メモ

- FEAT-0313 のテストの入力は、修飾なしの `import A;` と `import B;` にして避けた。
