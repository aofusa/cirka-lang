# BUG-0340: 変数をすべて評価済みとみなすため、正格なフィールドにサンクでありうる変数を持つ構築子の `let!` が、その変数を評価しなくなる (aCHC の `let !w = W x`。float-in・辞書の `let` の大域化・単純化器の既知の構築子)

- 状態: in-progress
- 重大度: critical
- 発見箇所: BUG-0339 のレビュー (float-in の値の判定を、aCHC の仮引数で確かめた)
- 関連: BUG-0339, FEAT-0065, FEAT-0066, FEAT-0210, BUG-0032

## 現象

正格なフィールドを持つ構築子の `let!` (aCHC の bang の束縛 `let !w = W x`) で、`x` がサンクでありうる変数のとき、`x` が評価されなくなる。GHC は `let !w = W x` で `x` を評価し、`x` が `error "bad"` ならそこで止まる (終了コード 1)。aCHC は止まらずに続く。

- float-in: `w` を使わないと、`let!` を遅延の `let` にして束縛ごと捨てる。
- 辞書の `let` の大域化 (`float_dict_lets`): 辞書に至る `let` の鎖で、遅延に束縛した非値を正格なフィールドに持つ `let!` を大域変数に移す。大域変数は初めて使うときに評価されるので、評価の場所が変わり、使われなければ評価されない。
- 単純化器の既知の構築子 (3 つ目の場所。BUG-0339 のレビューで見つかった。この単位では直さない): `opt.rs` の `remember` は、遅延の `let w = W x` も `known` (既知の構築子) に入れる。その後の `case w of W y -> 3` は `known_scrut` で、`let! y = w` は `let_strict` の `evaluated_var` (2462 行付近) で、`x` を評価せずに消える。aCHC では `` g x = let w = W x in w `seq` 3 `` を `g (error "bad")` で呼ぶと、GHC は止まり、こちらは進む恐れがある (コードを読んだだけで、試験はまだない)。CirkaLang では、遅延の `let` に残るのは値だけなので起きない。

float-in と辞書の `let` は、コードを読んで判断した。直す前の木での赤は、試験を直す前の木に足した実行 (a58) で確かめる。

## 再現手順

- float-in: `tests/achc/diff/strict_bang_constructor_parameter.hs` (acdc188f)。`f` は別の引数で 2 回呼ばれ、インライン化されない大きさなので、`x` は仮引数のまま残る。2 回目の呼び出しが `error "bad"` を渡す。
- 辞書の `let`: core の単体テスト `float_dict_lets_keep_strict_constructors_of_lazy_variables` (4cc08c9c)。

```sh
cargo test --test achc -- --exact achc_diff
cargo test -p cirka-core --lib float_dict_lets_keep_strict_constructors_of_lazy_variables
```

## 期待される動作

GHC と同じく、`let !w = W x` が `W` の正格なフィールドの `x` を評価する。`strict_bang_constructor_parameter` の標準出力は 2 回目の呼び出しの 2 行目 (`two 3`) まで、終了コードは 1。

## 原因

どちらのパスも、`let!` の右辺が値 (構築が何も評価しない) かどうかを、変数をすべて評価済みとみなす判定 (`any_var`) で決めていた。

- CirkaLang では変数はすべて評価済みなので、この判定は正しい。
- aCHC では、仮引数や遅延の `let` の変数がサンクでありうる。`W x` は構築で `x` を評価するのに値とみなされ、遅延にされた (float-in) か、大域変数に移された (辞書の `let`)。

BUG-0339 の直し (23c8e29b) は、正格なフィールドの CAF を値から外したが、変数の扱いは変えなかった。

## 修正

- [x] 回帰テストを追加 (acdc188f の achc diff `strict_bang_constructor_parameter`、4cc08c9c の core `float_dict_lets_keep_strict_constructors_of_lazy_variables`)。直す前の赤 (a58) と、直した後の緑 (BUG-0339 の全体の実行 a59e = 実行 52613032249) を見た
- [x] 修正: float-in は評価済みと分かる変数だけを数える (b52c1ca2: `whnf_params` の仮引数 (FEAT-0066)、`let!`・`case` の束縛子、構築で計算したフィールドと newtype のフィールド、unboxed の束縛子、遅延に束縛した値)。辞書の `let` の大域化は、鎖の束縛のうち `let!` と、値の遅延の `let` だけを評価済みとする (c95684d9)。BUG-0339 の全体の実行 (a59e = 実行 52613032249) と IR の門 (a59d = 実行 52610591212) が通った
- [ ] 3 つ目の場所 (単純化器の `known`): aCHC の差分の試験 (`` g x = let w = W x in w `seq` 3 `` を `g (error "bad")` で呼ぶ) と修正。BUG-0339 が main に入った後の別の単位で、BUG-0338 の後に行う。BUG-0338 と U7a はこれを待たない

## メモ

- 2026-12-29 BUG-0339 のレビューで、aCHC の変数の場合を試験で確かめることになり、見つかった。直しが小さいので、レビューの許しのもとで BUG-0339 の枝で直した (b52c1ca2・acdc188f のコミットの印は [BUG-0339])。
- ほかに変数をすべて評価済みとみなす所 (正格化・先行評価・単純化器の浮上・`known_globals`) は、BUG-0339 の票に、変えない理由を書いた。単純化器の浮上は、外側のフィールドが遅延のとき、内側の構築子が 3 つ目の場所に入る。
- 3 つ目の場所のため、この票は BUG-0339 が main に入った後も `critical` のまま開けておく (2026-12-29 のレビューの決定)。
- CirkaLang の代償: 評価済みと分からない変数を計算するフィールドに持つ構築子の `let!` は、float-in で使う経路へ沈まずに `let!` のまま残る。辞書の `let` の鎖は、CirkaLang では正格に束縛するので変わらない。BUG-0339 の `ci-bench` と IR の門で確かめる。
- 2026-12-29 a58 (実行 52599584542、08151e9a = 直す前の木) で、achc diff の `strict_bang_constructor_parameter` は「-O2: output differs」(`+done two`) で赤、core の `float_dict_lets_keep_strict_constructors_of_lazy_variables` も赤だった。achc-diff は GHC 9.4.7 と 133 本を比べ、`GHC disagrees` は 0 件なので、期待出力は GHC と一致する。回帰テストの印は、BUG-0339 の全体の実行で緑を見たら付ける。
- 2026-12-29 BUG-0339 の全体の実行 (a59e、実行 52613032249) で、achc diff の `strict_bang_constructor_parameter` と core の `float_dict_lets_keep_strict_constructors_of_lazy_variables` は緑だった。achc-diff は GHC 9.4.7 と 133 本を比べ、食い違いは 0。3 つ目の場所の箱が残るので、この票は in-progress のままにする。
