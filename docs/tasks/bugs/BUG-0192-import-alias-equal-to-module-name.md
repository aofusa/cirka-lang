# BUG-0192: `import A as A;` は通るが、`A.x` が「import していない」になる

- 状態: done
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

(確かめた。) `cirkalang-resolve` の `lookup_global` は、別名を引いたあと「書いた修飾がモジュールの名前と違うこと」を import の条件にしている
(`aliases.values().any(|t| *t == m) && q.module.join(".") != m`)。これは `import A.B as C;` のときに `A.B.y` を隠すための条件だが、
別名がモジュールの名前と同じだと、別名で書いた `A.x` まで隠してしまう。書いた修飾が別名の表にあるかで決めればよい。
型の中の修飾名 (`member_of_type` の側) は、別名の表にあれば通すので、もとから正しい。

## 修正

- [x] 回帰テストを追加 (`cirkalang-resolve` の単体テスト: `import A as A` で `A.x`・`A.y` が通り、修飾なしの `x` は E1101。`import A as X (x)` で `A.y` が隠れたままのテストは前からある)
- [x] 修正: 書いた修飾が別名の表のキーなら import 済みとする (`aliases.contains_key`)。

## メモ

- FEAT-0313 のテストの入力は、修飾なしの `import A;` と `import B;` のままにした (E1279 を確かめるテストで、別名は関係しない)。
