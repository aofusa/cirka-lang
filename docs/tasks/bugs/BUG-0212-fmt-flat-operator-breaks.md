# BUG-0212: `cirka fmt` が、強さの違う演算子の並ぶ式を折り返すとき、すべての演算子の前で改行し、`a == b` を 2 行に割る

- 状態: in-progress
- 重大度: minor
- 発見箇所: FEAT-0320 の CI (run 51817442244) の `cirka fmt --check` の差分 (2026-12-25)
- 関連: FEAT-0306, ADR-165, ADR-166, FEAT-0320

## 現象

構文解析器は演算子の並びを、結合の強さを解決しない平らな列 (`OpSeq`) のまま残す。結合の強さは名前解決 (`cirkalang-resolve`) で決まる。
整形器 (`crates/cirkalang-fmt/src/print/expr.rs` の `opseq`) はこの平らな列をそのまま 1 つのまとまりとして書くので、幅 100 に収まらないと、
**すべての** 演算子の前で、同じ字下げで改行する。`||` の列の中の `==` も割れる:

```
  f
    == "sqrt"
    || f
    == "sin"
    || f
    == "cos"
```

人が読む形は、`||` の前だけで改行し、`f == "sqrt"` を 1 行に保つ形:

```
  f == "sqrt"
    || f == "sin"
    || f == "cos"
```

テストの中の `answer "…" == "…" && answer "…" == "…" && …` も同じように割れる。

## 再現手順

```sh
cat > x.cirka <<'END'
module X;

fn known(f : String) -> Bool {
  f == "sqrt" || f == "sin" || f == "cos" || f == "tan" || f == "log" || f == "exp" || f == "abs" || f == "floor"
}
END
cirka fmt --stdout x.cirka
```

## 期待される動作

折り返すときは、列の中で最も弱い演算子の前だけで改行し、強い演算子でつながる部分 (`f == "sqrt"`) は、それだけで幅に収まる限り 1 行に保つ。
整形器は名前解決の前に動くので、結合の強さは Prelude の演算子の表 (lib/cirkalang/core/Prelude.cirka の `infixl 6 +` など) と同じ組み込みの表から取り、
表にない演算子 (利用者が定義したもの) は今と同じ扱いにする (案)。冪等であることと、整形の前後で AST が同じことの確認 (ADR-165) はそのまま保つ。

## 原因

`opseq` が演算子の列を平らな 1 つのまとまりにし、結合の強さを見ない。

## 修正

- [ ] 回帰テストを追加 (`crates/cirkalang-fmt/src/tests.rs`: `||` と `==` の混ざる長い列、`&&` と `==`、`++` と `+`)
- [ ] 修正 (正規の形が変わるので、lib/cirkalang・tests/cirkalang・apps・selfhost の `.cirka` を整形し直す)

## メモ

- 正規の形が変わるので、リポジトリ全体の CirkaLang のコードを整形し直す大きな差分になる。Phase 3 の各単位が並行して `apps/`・`selfhost/` を書いている間は直さない。
- それまでの回避策: 長い `x == "a" || x == "b" || …` は、補助関数 (`elem` など) か `match` に書き換える。
