# BUG-0112: Core の簡約が `let x = e in x` を、`e` が構成子・静的な値・未評価の変数のとき `e` にしない

- 状態: todo
- 重大度: minor
- 発見箇所: FEAT-0306 (D12、392994a の性能の調査)
- 関連: FEAT-0306, FEAT-0254, FEAT-0066, FEAT-0074, FEAT-1009

D12 による回帰ではない。D12 より前から、Core の最適化 (`crates/cirka-core`) にある。D12 の前は、精緻化の印
(`primRefine`) を展開したところに毎回この形が残っていた。D12 は印を呼び出しなしで下ろすので、その出どころは
なくなった。ただし利用者のコードの恒等関数の包みでは、今も同じ形ができる。

## 現象

`wrap x = x` のような関数をインライン展開すると、`let! x = arg in x` (遅延の束縛なら `let x = arg in x`) が残る。
`arg` が次のどれかのとき、この束縛は簡約されない。

- 構成子の適用。静的な値に浮かせた後なら `(let ((t T $staticN)) t)`。
- 評価済みと分からない変数。

本体が変数 1 つで終わるので、次の 4 つの構文的な判定がどれも失敗する。どれも Let / LetStrict の本体をたどり、
最後が変数だと諦める。

1. `is_constant` (`opt.rs` 891-899 行): 定数の定義が `Inline::Always` にならず、CAF のまま残る (964-965・980 行)。
2. `single_con_tail` / `known_tails` (`opt.rs` 2913-2942 行): `case_of_case_ok` (2325-2378 行) が成り立たず、
   `let! b = (case ..) in case b of alts` の case-of-case (2208-2224 行) が働かない。
3. `strict::type_of` (`strict.rs` 55-78 行): FEAT-0066 の規則 (`opt.rs` 2187-2204 行) が型を得られない。
4. `join::returns` (`join.rs` 325-337 行): 積の合流 (FEAT-1009) にならない。

簡約される `arg` は 2 種類ある。呼び出し・プリミティブ・外部関数は 2134-2144 行 (FEAT-0254)、
リテラル・評価済みの変数・既知の大域は 2117-2129 行。

## 再現手順

```sh
cat > wrap_caf.cirka <<'EOF'
wrap : a -> a
wrap x = x

seven : Int
seven = wrap 7

eight : Int
eight = 8

main : IO ()
main = do
  printInt seven
  printInt eight
EOF
cirka build -O2 --dump=core-opt --build-dir=out -o wrap_caf wrap_caf.cirka
cat out/wrap_caf.opt.core   # 最適化後の Core
```

最適化後の Core は次のようになる。`Main.seven` は CAF として残り、使う場所で `case Main.seven ..` と評価される。
`Main.eight` は畳み込まれ、`(extern cirka_write_i64 8)` になる。

```
(def Main.seven Int
  (let ((t Int $static0))
    t))
```

## 期待される動作

`let x = e in x` と `let! x = e in x` は、意味が変わらない限り `e` に簡約される。`seven` は `eight` と同じく
畳み込まれる。

## 原因

上の「現象」のとおり。`opt.rs` 2117-2144 行の規則が、構成子の適用・静的な値・未評価の変数を扱っていない。

## 修正

- [ ] 回帰テストを追加する (`seven = wrap 7` が CAF にならない。Core のスナップショット)。
- [ ] 修正する。候補:
  - `e` が構成子の適用・静的な値なら `e` にする。どちらも評価済みの値なので、評価の順序は変わらない。
  - 未評価の変数 `v` の `let! x = v in x` は、`v` を評価して返すという意味になる。戻り値の位置の変数が評価される
    (06-ir.md §3) と確かめてから `v` にする。
  - 遅延の `let x = e in x` は、`x` に線形の使用がなく型も変わらなければ、`e` と同じ。
- [ ] `bench/` で、FEAT-0254 の `ensures` の自己呼び出しと文字列の切り出しの性能が変わらないことを確かめる。

## メモ

- D12 の前 (c0e4928) と後 (HEAD) の比較は FEAT-0306 のメモにある。印が消えた分だけ、case-of-case と積の合流が
  働くようになった。たとえば `string_search_paths` では、`Data.String.slice` ごとの `I#` の箱が消え、確保が 24.7% 減った。
- **決定 (FEAT-0307 の項目 5): v0.1.0 では直さず、v0.1.X に送る。状態は `todo` のまま。**
  - minor で、安全に直せるが効果が小さい。D12 が印 `primRefine` を呼び出しなしに下ろしたので主な出どころはなくなり、残るのは、利用者のコードが
    値を恒等関数で包む所と、ほぼ CAF だけ。
  - 共通基盤の Core 全体にかかる変更 (`cirka-core`、aCHC も使う) を v2 への移行の最中に入れると、移行の前後の性能と IR の差の出どころが
    分からなくなる。
  - 13 題材の `main` とのゲートで、直さなくても後退していないことを確かめる: 結果は、13 題材のゲート (7e20677 で計測) はすべて通り、時間を測った行は出力が `main` と一致し、LLVM IR の差分が 0 行だった (http-server は要求/s だけを比べた)。直さなくても `main` から後退していない。
  - 評価の詳細は FEAT-0307 のメモ「項目 5: BUG-0112・BUG-0113 の評価」。
