# BUG-0124: 消去された変数での場合分けが、同じ位置で E0304 を 2 回報告する

- 状態: todo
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

- [ ] 回帰テストを追加 (期待出力の E0304 が 1 つになる。`fail/own/erased_match{,_v2}`)
- [ ] 修正

## メモ

- 現在の期待出力は 2 つを記録している (修正のときに更新する)。
