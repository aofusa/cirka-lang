# BUG-0286: トレイトのメソッドの名前が `w`・`c`・`io` だと、Core で worker の名前の形になる

- 状態: todo
- 重大度: minor
- 発見箇所: BUG-0284 の調査 (`crates/cirkalang-resolve/src/lib.rs` の impl とデフォルトメソッドの名前)
- 関連: BUG-0284, ADR-362

## 現象

Core の最適化器は worker と wrapper を名前の形で見分ける (最後の `$` の後が `w`・`c`・`c<数字>`・`io`、
`ww::is_split_form`、ADR-362)。BUG-0284 で λ 持ち上げの名前はこの形を避けるようにしたが、CirkaLang の名前解決は
メソッド名をそのまま名前の最後に付ける。

- impl のメソッド: `impl$トレイト$k$メソッド名` (`cirkalang-resolve` の `format!("impl${tname}${k}${n}")`)。
  辞書の束縛 `impl$トレイト$k` もあるので、メソッド名が `w` なら `opt::inline_candidates` は辞書を wrapper とみなす。
  メソッド名が `c` なら `cpr::product_results_limited` はそのメソッドを CPR の worker とみなして分割しない。
  `opt::inline_candidates` は `f$c` があるときも `f` を wrapper とみなすので、辞書も wrapper とみなされる (`w` と同じ)。
  メソッド名が `io` なら `io` の分割がそのメソッドを飛ばす。
- デフォルトメソッド: `トレイト$dm$メソッド名`。メソッド名が `c`・`io` のとき同じく飛ばされる (と予想される)。

実行結果は変わらない。最適化が抜けるか、辞書が常にインライン化されるだけ。

## 再現手順

メソッド `c` (積の構築子を返す) を持つトレイトの impl を書き、`cirka build -O2` の Core で `impl$…$c` が CPR で
分割されないことを見る。

## 期待される動作

メソッド名によらず、ほかのメソッドと同じように最適化される。

## 原因

フロントエンドの名前と最適化器の worker の名前が同じ名前空間にあり、形が重なる。

## 修正

- [ ] 回帰テストを追加
- [ ] 修正 (案: 名前解決が最後の部分が worker の形になるメソッド名に `_` を付ける。`strict::lifted_name` と同じ規則)

## メモ

aCHC のフロントエンドの名前 (`$dm名前`・`f$wrapper`・`f$handler`・`f$addr`・`f$dynamic`・`prim$名前`) は、`prim$名前` の
C の名前が `w`・`c`・`io` のときを除いてこの形にならない。`cirkalang-lower` の外部宣言 `f$c` は束縛でなく外部宣言の名前なので、
束縛だけを見る検査には掛からない。
