# BUG-0125: CirkaLang の長い `let` の列を、推敲の後の段が再帰でたどる

- 状態: todo
- 重大度: minor
- 発見箇所: BUG-0069 のレビュー
- 関連: BUG-0069, BUG-0070

## 現象

推敲は `let` の束縛の列をループで扱う (`Elab::elab_let`) が、できる TT は束縛ごとに入れ子になる `Term::Let` の列である。
その後の段 (zonk、TT Lint、全域性と精密型の検査、Core への変換) は `Term::Let` を本体へ再帰でたどり、スタックの予算を
見ない。原文でも推敲でも入れ子にならないので、BUG-0069 のスタックの検査 (E1010) にかからない。束縛が非常に多いと、
これらの段がスタックを使い切って異常終了するおそれがある (未計測)。Core の `LetStrict` の列を共通基盤の段がたどるときも
同じ形になる。

## 再現手順

```sh
python3 -c "print('-- syntax: legacy\nmodule Main\n\nf : Int\nf =\n  let\n' + ''.join(f'    x{i} = {i}\n' for i in range(100000)) + '  in x0\n\nmain : IO ()\nmain = printInt f\n')" > Lets.cirka
cirka check Lets.cirka
```

## 期待される動作

長さにほぼ比例する時間でコンパイルするか、E1010 を 1 回報告する。異常終了しない。

## 原因

未調査 (上の推測を計測で確かめる)。

## 修正

- [ ] 回帰テストを追加 (100,000 個の束縛の `let` がコンパイルされるか E1010 を 1 回出す)
- [ ] 修正 (`Term::Let` の列をループでたどる、または推敲で長さを制限する)

## メモ

- `do` の `let` の文も同じ列になる。
