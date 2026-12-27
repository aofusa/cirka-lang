# BUG-0284: λ 持ち上げた局所関数の名前が worker の名前と重なると、元の関数が分割されない

- 状態: done
- 重大度: minor
- 発見箇所: BUG-0281 のレビュー (review 29、`crates/cirka-core/src/ww.rs`・`cpr.rs`)
- 関連: BUG-0281, FEAT-0112, FEAT-0041, FEAT-0065

## 現象

λ 持ち上げ (`strict::lambda_lift`) は局所関数を `持ち主$局所名` と名付ける (`strict.rs` の `Lifter`、`format!("{}${}", owner, name)`)。
局所関数の名前が `w` なら、持ち上げた関数は `g$w` になり、worker/wrapper の worker の名前と同じ形になる。

- `ww::worker_wrapper` は `p.bind(&format!("{}$w", b.name)).is_some()` の関数を「分割済みの wrapper」として飛ばす (`ww.rs` の
  `worker_wrapper` の最初の `for`)。`g` は箱の引数に正格でも unboxing されない。
- `cpr::product_results_limited` も同じ検査で `g` を飛ばし、名前が `$c` で終わる関数 (局所名 `c` の `持ち主$c`) を
  「分割済みの worker」として飛ばす (`cpr.rs`)。
- `opt::inline_candidates` の `is_wrapper` は `g$w` があると `g` を wrapper とみなし、大きくても常にインライン化する。

`io::is_wrapper` (`io.rs`) は同じ衝突を避けるため名前だけでなく本体の形も見ている。

## 再現手順

次の Core を `opt::optimize` にかける (`cirka-core` の単体試験の形で)。局所のループ `w` は何も捕捉しないので λ 持ち上げで
`g$w` になる。

```
(data Int () (I# (! Int#)))
(extern arg () Int#)
(def g (-> Int Int#)
  (lam ((x Int))
    (case x (xb Int) Int#
      ((I# v)
       (letrec ((w (-> Int# Int#)
                  (lam ((k Int#))
                    (case k (c Int#) Int# (0 0) (_ (w (prim sub k 1)))))))
         (prim add (w v) (w 1)))))))
(def main Int# (prim add (g (con I# () (extern arg))) (g (con I# () 2))))
```

## 期待される動作

`g` は箱の引数 `x` に正格なので worker/wrapper で分割され、呼び出し側は `I#` を作らない (局所関数の名前を `u` にしたときと同じ)。
結果: 持ち上げた `g$w` があるため分割されず、`main` に `con I#` が残る (と予想される。`g` が wrapper とみなされて
インライン化されれば箱は case-of-known で消えるので、確かめるときは `g` を 2 か所以上から呼び、`st.worker_wrapper` を見る)。

## 原因

worker・wrapper の判定を名前の形 (`f$w`・`f$c`) で行っている。λ 持ち上げの名前は同じ名前空間にあり、衝突を避けていない。

## 修正

- [x] 回帰テストを追加 (上の Core。局所名 `w` と `c` の両方)
- [x] 修正 (案: λ 持ち上げが `$w`・`$c`・`$cN`・`$io` の形の名前を避ける。または worker/wrapper と CPR が分割した関数を記録し、
      名前でなく記録で判定する。BUG-0281 の `CaseCopies::adopt_workers` はパスで判定している)

## メモ

BUG-0281 の修正では、case-of-case の複製の引き継ぎだけをパスで判定するようにした (ADR-359)。この不具合自体は直していない。

修正 (ADR-362): 案 (a) を選んだ。λ 持ち上げの名前を 1 か所 (`strict::lifted_name`) で作り、最後の `$` の後が worker の形
(`w`・`c`・`c<数字>`・`io`、`ww::is_split_form`) になるときは末尾に `_` を付ける (`g$w_`・`g$c2_`)。名前が変わるのは
捕捉のない局所関数でこの名前のものだけ。案 (b) は名前を変えないが、`Program` に欄を足して約 20 か所の構築を変え、
インライン化・不要コードの削除・写しの後も記録を保つ必要がある。ほかのパスの名前 (`$s1`・`$f1`・`$l1`・`$k…`) は
もともとこの形にならない。

試験 (`crates/cirka-core/src/tests.rs`):
- `opt_splits_a_function_whose_lifted_local_is_named_like_a_worker`: 上の Core を局所名 `w`・`c`・`io` で最適化し、
  `st.worker_wrapper >= 1` と `main` に `con I#` がないことを見る。修正前に失敗するのは `w` だけ。`c` では
  `g$w` がないので `g` は分割され、ループに積の結果がないので CPR も関係しない (`g$c` の影響は `g` を wrapper とみなして
  インライン化することだけで、`main` の `con I#` はどちらでも消える)。`io` は守りとして残す (`io_arity` は λ 持ち上げより
  前に走り、`io::is_wrapper` は本体の形も見るので、`g$io` を読むものはない)。
- `opt_splits_the_product_result_of_a_lifted_local_named_c`: 局所名 `c` のループが積を返す。修正前は `g$c` が CPR の
  worker とみなされて分割されず、`st.product_results` が 0 になる。
- `lambda_lift_avoids_the_names_of_workers`: λ 持ち上げの後の名前 (`g$w_`・`g$c_`・`g$io_`・`g$u`) と、続く
  worker/wrapper が `g$w` (`Int# -> Int#`) を作ること。名前の検査として修正前に `c`・`io` でも失敗するのはこの試験。
- `lifted_names_are_never_in_the_form_of_a_worker`: `lifted_name` と `is_split_form` の表。

フロントエンド: CirkaLang のトレイトのメソッド `impl$T$k$m`・`T$dm$m` はメソッド名が `w`・`c`・`io` のとき同じ形に
なりうる。BUG-0286 に起票した。aCHC の名前は `prim$名前` を除いてこの形にならない。

CI (2026-12-27):
- run 52047996993 (4d106d92、lint と unit): `opt_splits_a_function_whose_lifted_local_is_named_like_a_worker` だけが失敗した。
  `g` が λ 持ち上げの前に `main` へインライン化され、試験の前提 (`g` 自身が持ち上げと分割を受ける) が崩れていた。`g` を自己再帰
  (ループの切れ目) にして、`main` に入らないようにした (ccdbe256、試験だけの変更)。
- run 52050569267 (ccdbe256、lint と unit): fmt・clippy・単体テスト 1,177 件が通る。上の 4 つの試験を含む。
- IR のゲート (run 52041893086、4d106d92): BUG-0281 の候補 (505062a0) と比べて、800 件のうち 776 が同じで 24 が変わる。
  変わったのは aCHC のプログラム 12 本とその debug 版で、差はどれも 2〜18 バイト (持ち上げた局所関数の名前に `_` が付いただけ)。
  ほかのコードは変わらず、CirkaLang のプログラムも変わらない。
