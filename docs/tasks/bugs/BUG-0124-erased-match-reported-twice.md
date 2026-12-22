# BUG-0124: 消去された変数での場合分けが、同じ位置で E0304 を 2 回報告する

- 状態: in-progress
- 重大度: minor
- 発見箇所: BUG-0122 のテスト `fail/own/erased_match{,_v2}` の期待出力 (D3 の CI の bless)
- 関連: BUG-0122

BUG-0122 の前からある (BUG-0122 は文と案内の言葉だけを変えた)。

## 現象

多重度 0 の変数で場合分けすると、同じ位置に E0304 が 2 つ出る。

```text
error[E0304]: erased variable `n` is used at runtime
error[E0304]: cannot match on the erased variable `n`
```

どちらも注と案内は同じ。

## 再現手順

```sh
cirka check tests/cirkalang/fail/own/erased_match.cirka       # legacy
cirka check tests/cirkalang/fail/own/erased_match_v2.cirka    # v2
```

## 期待される動作

E0304 は 1 つ (「cannot match on the erased variable `n`」のほうが具体的)。

## 原因

`cirkalang-elab` の `elab.rs` の `split_con` が、場合分けの対象を使うときに `use_var` を呼び (消去された変数なら E0304
「is used at runtime」)、そのあとで `xm == Mult::Zero` の分岐が「cannot match on the erased variable」を報告する。
同じ変数について両方が走る。

## 修正

- [x] 回帰テストを追加 (`cirkalang-elab` の `matching_on_an_erased_variable_reports_one_error` が、legacy と v2 の両方で E0304 がちょうど 1 つで、メッセージが「cannot match on the erased variable」であることを確かめる)
- [x] 修正 (`split_con`)
- [ ] 期待出力 `fail/own/erased_match{,_v2}.stderr` を CI の bless で更新 (E0304 が 1 つになる)
- [ ] CI が通る

## メモ

- 現在の期待出力は 2 つを記録している (修正のときに更新する)。
- 原因: 場合分けの各枝で、対象の変数が枝の中で使われていなければ `use_var` を呼んでいた。多重度 0 の変数では `use_var` は E0304「is used at runtime」を報告するだけで、使用回数は記録しない。そのあとで `xm == Mult::Zero` の分岐が「cannot match on the erased variable」を報告するので、同じ位置に 2 つ出ていた。
- 修正: 対象が多重度 0 のときは、枝の中の `use_var` を呼ばずに「枝で未使用」の印だけを付ける。ループのあとで、枝が 2 つ以上なら具体的な E0304 だけを報告する。枝が 1 つ以下なら、これまでと同じ `use_var` の報告を 1 回だけ出す (診断は変わらない)。
- 使用の勘定は変わらない: 多重度 0 の変数に対して `use_var` が行うのは報告だけで、`uses` を更新しない。多重度 0 以外の変数は、これまでと同じ呼び出しを枝の中で行う。`use_var` のほかの呼び出し (変数の参照、空の場合分け、リテラルの場合分け) は触っていない。
- 同じ二重報告がありうる他の場所を調べた。`let` パターンと入れ子の場合分けは `split_con` を通るので、同じ修正で 1 つになる。リテラルの場合分け (`split_lit`) は「cannot match on the erased variable」を報告しないので、二重にならない。空の場合分けの `use_var` も、もう一方の報告がない。ほかに修正した場所はない。
