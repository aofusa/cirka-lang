# BUG-0284: λ 持ち上げた局所関数の名前が worker の名前と重なると、元の関数が分割されない

- 状態: todo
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

- [ ] 回帰テストを追加 (上の Core。局所名 `w` と `c` の両方)
- [ ] 修正 (案: λ 持ち上げが `$w`・`$c`・`$cN`・`$io` の形の名前を避ける。または worker/wrapper と CPR が分割した関数を記録し、
      名前でなく記録で判定する。BUG-0281 の `CaseCopies::adopt_workers` はパスで判定している)

## メモ

BUG-0281 の修正では、case-of-case の複製の引き継ぎだけをパスで判定するようにした (ADR-359)。この不具合自体は直していない。
