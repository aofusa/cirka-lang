# FEAT-0155: RankNTypes の残り (文脈を持つ多相型・具体化・多相型のパターン)

- 状態: done
- トラック: aCHC
- マイルストーン: H5 高度な型システム (CirkaLang v0.0.4 の後)
- 優先度: P2
- 依存: FEAT-0143
- 設計: [14-achc-advanced.md](../../design/14-achc-advanced.md) §2.3、[03-type-system.md](../../design/03-type-system.md) §7.2

## 概要

FEAT-0143 は `forall` 型どうしの単一化 (α 同値) までを入れた (`mask (\restore -> …)` が型検査を通る)。`RankNTypes` の残りを
GHC 9 の単純な包摂の範囲で入れる。

- 文脈を持つ多相型 (`(forall a. Show a => a -> String) -> …`): 今は入れ子の `forall` の下の制約が E0001。`Ty::Forall` に制約を
  持たせ、検査では与えられた制約に、具体化では要求に、脱糖では辞書の引数にする。多相のレコードのフィールドも同じ。
- 適用の連鎖に沿った具体化: 多相型の結果 (`f :: Int -> forall a. a -> a`) を、引数を与えるたびに具体化する。
- 多相型のパターンの列: `forall` 型の引数を持つ関数の、多引数の等式での照合 (今は注釈から決まる λ の形が中心)。
- 文脈付きの型注釈の式 (`(e :: forall a. Show a => a -> String)`)。
- DeepSubsumption を採るかの判断 (GHC 9.2.4 以降は Haskell2010 の既定。互換性の計測で決める)。

## 作業内容

- [x] 制約を持つ `Ty::Forall` と、その検査・具体化・脱糖
- [x] 適用の連鎖と多引数の等式での具体化と固定 (skolem 化)
- [x] 文脈付きの型注釈の式
- [x] DeepSubsumption を採るかの判断 (互換性の計測)

## 受け入れ条件

- [x] 文脈を持つランク 2 の引数を受け取る関数と、多相のレコードのフィールドを使う例が GHC と同じ出力
- [x] 多相性が足りない引数を渡す誤りの失敗テスト
- [x] テストを追加し `scripts/ci.sh` が通る

## メモ

- 設計は 14-achc-advanced.md §2.4 と ADR-141。入れ子の `forall` の文脈は、クラスの辞書の多相なメソッドのフィールドと同じく
  辞書の型を引数とする矢印にした (`Ty::Forall` の形は変えない)。型検査器の変更は次のとおり:
  - `check_poly`: 剛体変数にした後、文脈を与えられた制約と辞書の λ にする。
  - `infer`: 推論のモードの結果が多相型なら具体化する (`instantiate_poly`。変数でない式は `$inst` の `let` に束縛)。
    多相型の引数の変数の参照も同じ関数を通る (前は型変数だけを具体化し、文脈がなかった)。
  - `fun_bind`: 型を引数ごとに分ける途中の多相型を剛体変数にし、後の引数の λ と照合を `$poly` の束縛に入れる。
  - `typed`: 文脈のある型注釈を、そのシグネチャを持つ局所的な束縛として検査する。
  - `record_con`: レコードの構築のフィールドを、メタ変数でなく構築子のフィールドの型に対して検査する (多相のフィールドを
    `Shower {runShow = …}` で与えられなかった)。
  - `pat`: 多相型の値を調べるパターンを `Pat::View` にする。脱糖は具体化した値を `let` に束縛して照合を続ける
    (`special` の 1 行ずつの扱い)。網羅性の検査は中のパターンを見る。
  - メッセージ: 型の表示で文脈を `C a => τ` にし (`for_display`)、多相型の剛体変数の E0604 と E0608 に、それを束縛した
    多相型を注記する (`poly_origin`)。既存の `tests/achc/typeck/fail/extensions.stderr` の注記が
    `bound by a type signature` から `` bound by the polymorphic type `forall a. a -> a` expected here `` に変わった。
- テスト:
  - `tests/achc/diff/rankn_context.hs`: 文脈を持つランク 2 の引数 (`show`・λ・別のランク 2 の関数への受け渡し・複数の
    等式・2 つの制約・高階の種の変数)、多相のレコードのフィールド (選択子・パターン・レコードの構文での構築)、構築子の
    多相のフィールド、多相型の結果 (等式の途中の `forall`・複数の等式・文脈つき・λ で与える)、文脈付きの型注釈の式、
    多相型の値のパターン (文脈の辞書を渡す `Nums (x : _)`)。GHC と同じ出力。
  - `tests/achc/fail/compile/rankn_not_polymorphic.hs`: 文脈にない制約を使う引数 (E0608)、単相の関数 (`show :: Int -> String`)
    を渡す (E0604)、等式の途中の多相型の変数を `Int` として使う (E0604 と E0608)。
- 互換性 (`scripts/compat.sh`): 基準 (`baseline.tsv`) の pass が 142 本から 146 本に増え、後退はない。
  tcrun026 は type → pass (多相型の値のパターン)、tcrun008・tcrun036・thurston-modular-arith は extension → pass
  (入れ子の `forall` の下の文脈。前は E0001)。
- DeepSubsumption: 採らない (ADR-141)。互換性の計測で型の誤り (`type`) に残る 8 本は、遅延した型の誤り
  (`-fdefer-type-errors`) の 3 本 (Defer01・T7023・T9576)、再帰的な辞書の 3 本 (tcrun030・tcrun032・T5913、FEAT-0157)、
  型を変えるレコードの更新の record_upd、`Integral (Ratio Int)` を要求する nofib の exact-reals で、深い包摂を要するものは
  なかった。
- 作業中に見つけたもの: 同じ解けない制約を要求の数だけ E0608 で報告する (BUG-0056。前からの挙動で、失敗テストでは
  重複しない形にした)。
