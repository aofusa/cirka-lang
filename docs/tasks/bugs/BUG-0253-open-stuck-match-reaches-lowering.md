# BUG-0253: 実行時の変数で止まった場合分けを型の引数に書くと、降ろす段が内部の誤り (case on a non-variable) で止まる

- 状態: done
- 重大度: minor
- 発見箇所: BUG-0250 の 4 回目の修正の独立レビュー (2026-12-25)
- 関連: BUG-0250, BUG-0026, ADR-322

## 現象

- インスタンスの多重度のある引数 (`impl[many n : Int, …]`) が、実行時の変数で止まった場合分けを受け取ると、推敲の結果にその場合分けが
  そのまま入る。場合分けの対象が変数でないので、降ろす段 (`crates/cirkalang-lower/src/lib.rs` の 929 行付近) が
  `internal compiler error: lowering: case on a non-variable in lowering` で止まる。
- BUG-0250 の 4 回目の修正は、閉じた呼び出しで止まった場合分けだけを選ぶ (`Ev::quote`)。開いた (変数を含む) 場合分けは選べないので残る。
  BUG-0250 より前からある。

  ```
  data Tagged(n : Int, a : Type) { MkTagged a; }
  trait Width(a) { fn width(a) -> Int; }
  impl[many n : Int, erased a : _] Width (Tagged n a) { fn width(_) { n } }

  fn f(k : Int) -> Int { width (MkTagged True : Tagged (if k < 5 then 1 else 2) Bool) }
  ```

## 再現手順

上のプログラムに `main` を足して `cirka build` する。

## 期待される動作

- 型の検査を通るプログラムはコンパイルできる。降ろす段は、変数でない対象の場合分けを、新しい変数に束縛してから照合する
  (または推敲が結果に入れる前に束縛する)。
- 回避: 確かめていない。`let m = …` と束縛して `Tagged m Bool` と書いても、推敲は `m` を値として読み戻すので、同じ所に来うる
  (実行のテストの `viaLetIndex` がこの形を試す)。

## 原因

値を項に読み戻すとき、止まった場合分けの対象 (変数でない式) がそのまま `case` の対象になる。降ろす段は対象が変数の `case` しか受け付けない。

## 修正

- [x] 回帰テストを追加
- [x] 修正

## メモ

- 原因 (確認済み): `Ev::quote` は止まった場合分けを、止まった中立値 (`k < 5` など、変数でない式) を対象にした `case` として読み戻す。
  インスタンスの多重度のある引数はその項を実行時の値として受け取るので、推敲の結果に変数でない対象の `case` が入る。
  降ろす段の `case` は対象が変数 (`Term::Var`) のときしか扱わず、ほかは内部の誤りにしていた。
  検査 (`cirkalang-check` の `bind_scruts`) は述語の中の真偽値と大域名についてだけ同じ束縛をしていた。
- 修正: 降ろす段 (`crates/cirkalang-lower/src/lib.rs` の `case_on_expr`) で、変数でない対象の `case e …` を
  `let s : T = e; case s …` に書き換えてから降ろす。`T` は対象の型 (`infer_ty`) を読み戻したもの。分岐・型・既定の枝は
  `tt::shift` で新しい束縛の下へ移す。正格評価なので対象を先に計算しても意味は変わらない。推敲の読み戻しではなく降ろす段で
  直したのは、読み戻しの結果は型の比較にも使われ、そこに `let` を入れると比較が変わるからである。降ろす段なら、どの経路で入った
  変数でない対象も一か所で受け止められる。
  - 新しい束縛はいつも実行時の値 (多重度 many) にする。対象が消去された変数を実行時に使うなら、対象を降ろすときに内部の誤りになる。
    多重度 0 で束縛すると、場合分けが最初の枝を黙って選ぶ (`erased_case`) ので、そうしない。そうした使い方は降ろす前の検査
    (E0304、TT Lint) が拒む (独立レビューの指摘で、最初の版の、対象を文脈の写しで一度降ろして消去を判定する仕組みを外した)。
  - 対象の型が分からないとき (`Val::Error`) だけ、内部の誤りのまま残す。
  - ほかの箇所: 関数の位置 (`spine`) は任意の式を降ろして `atom` で束縛し、引数と構成子の欄も `atom` で束縛する。
    変数を前提にしているのは `case` だけだった。
- IR の比較: 変数でない対象の `case` は、これまで必ず内部の誤りで止まった。今までコンパイルできたプログラムはこの経路を通らないので、
  IR は変わらない。
- 変更したファイル: `crates/cirkalang-lower/src/lib.rs`、`crates/cirkalang-lower/src/tests.rs`、
  `tests/cirkalang/run/v010/open_stuck_match.{cirka,stdout}`。
- テスト:
  - 実行テスト `run/v010/open_stuck_match`: `if` の添字を直接・`let` の値・`let` の型注釈を通して、分岐の中と対象の中の入れ子、
    実行時の値の構成子 (`match mark k`) への場合分け。期待出力は手で書いた。
  - 単体テスト `match_on_an_expression_binds_the_scrutinee` (`cirkalang-lower`): 推敲して降ろし、内部の誤りが出ないこと。
- 2026-12-25 完了: GitHub CI run 51861611810 (Phase 3 の候補 3、`ci-mode: bless`、シャード unit・cirkalang-run・cirkalang-rest・apps) で、実行のテスト `v010/open_stuck_match` (cirkalang-run 150 件) と単体テスト `match_on_an_expression_binds_the_scrutinee` が成功した。
