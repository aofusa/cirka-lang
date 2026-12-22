# BUG-0127: 組の型かどうかを調べる試しの推論が燃料を使い切ると、その定義の残りの誤りが報告されない

- 状態: in-progress
- 重大度: major
- 発見箇所: エラボレータの読み取りのレビュー (FEAT-0307 の後)
- 関連: BUG-0069, BUG-0070, BUG-0081

## 現象

組 `(e1, e2, …)` を推論するとき、エラボレータは組が型の組 (`(Int, Bool)`) かどうかを決めるために、最初の要素 `e1` を
複製した文脈で試しに推論し (`ExprKind::Tuple` の probe)、その間に出た診断を捨てる。このとき燃料の状態
(`out_of_fuel`・`fuel_span`・使った燃料) は戻さない。

試しの推論の中で評価が燃料を使い切り (または BUG-0070 のスタックの予算で止まり)、その中で `check_fuel` が E1220 を出すと:

- E1220 は捨てられるが、`fuel_span` は設定されたまま残る。`check_fuel` は `fuel_span` が空のときしか報告しないので、
  本番の推論が同じところで燃料を使い切っても E1220 は出ない。
- `out_of_fuel` が立っている間、`sub_or_err` は連鎖する誤りを避けるため E1200 を出さずに失敗を返す。そのため、その定義の
  後の型の誤り (`let q : Bool = "s"` など) も報告されない。

定義は検査に失敗した (誤りの項 `Term::Error` を含む) のに、診断が一つもない状態で終わる。

## 再現手順

legacy の構文で (単体テスト `probe_out_of_fuel_keeps_its_error` と同じ):

```
spin : Nat -> Type
spin Z = Int
spin (S n) = spin (S n)

idT : (a : Type) -> a -> a
idT a x = x

f : Int
f = let p = (idT (spin (S Z)) 1, 2) in let q : Bool = "s" in 1
```

`f` について E1220 も E1200 も出ない。スタックの予算で止まる場合も同じ (最初の要素を深く入れ子にした
`probe_stack_cut_keeps_its_error`)。

## 結果 (誤りの診断がないとき、パイプラインがどうなるか)

`crates/cirkalang-elab/src/lib.rs` の `elaborate_from` は、誤りの診断がなければ TT を返す。

- デバッグビルド (`cfg!(debug_assertions)`): TT Lint が `Term::Error` を「error term in an elaborated program」として
  見つけ、内部エラー (ICE) で止まる。ユーザーには本当の誤りの代わりに ICE が出る。
- リリースビルド (配布する `cirka`): TT Lint は走らない。`cirkalang-check` の走査は `Term::Error` を読み飛ばす
  (`walk.rs`)。下ろし (`cirkalang-lower`) は実行時の位置の `Term::Error` を「unelaborated term in lowering」の ICE にして
  止まる。しかし消去される位置 (多重度 0 の `let`、証明の引数、型) の `Term::Error` は消去されて下ろしに届かないので、
  **型の誤った (証明が成り立たない) プログラムが診断なしにコード生成まで進む**。証明の項が誤っていても受け入れられるので、
  証明に頼る最適化や `rewrite` で健全性が崩れうる。

(読み取りによる。実行での確認は回帰テストの CI で行う。)

## 期待される動作

評価が燃料を使い切った (またはスタックの予算で止まった) 定義には、必ず誤り (E1220) が出る。試しの推論で止まった場合も同じ。

## 原因

<修正のコミットで記入>

## 修正

- [x] 回帰テストを追加
- [ ] 修正
- [ ] CI (cirkalang-elab の単体テスト・統合テスト・fmt・clippy)

## メモ
