# FEAT-0144: 型レベル Nat / Symbol (GHC.TypeLits 互換)

- 状態: done
- トラック: aCHC
- マイルストーン: H5 高度な型システム (CirkaLang v0.0.4 の後)
- 優先度: P1
- 依存: FEAT-0142, FEAT-0141
- 設計: [14-achc-advanced.md](../../design/14-achc-advanced.md) §2.9・ADR-146

## 概要

型レベルの算術・文字列、組み込みの算術正規化ソルバ、KnownNat / KnownSymbol。

## 作業内容

- [x] 型レベルリテラルと演算 (構文 `TypeKind::Lit`、名前がリテラルの型構築子、`NoStarIsType`、型演算子の `~`。
      `Numeric.Natural`・`Data.Proxy`・`Data.Type.Equality`・`GHC.TypeNats`・`GHC.TypeLits`。組み込みの族の評価と単位元の規則、
      項ごとの引き算)
- [x] 算術正規化ソルバ (`crates/achc-typeck/src/typelits.rs`: 多項式の標準形・改善・与えられた等式の精密化・網羅性の照合)
- [x] KnownNat / KnownSymbol (リテラルと、既知の自然数の多項式。`withKnownNat`・`withKnownSymbol`・`sameNat`・`sameSymbol` の
      組み込みの定義。利用者のインスタンスは E0631)

## 受け入れ条件

- [x] `Vect n a` の append などが型検査を通る (`tests/achc/run/h5/type_lits_arith.hs`: append・vtail・vsecond・vzip・
      積の添字・改善・`KnownNat (n + 1)`・`withKnownNat`、網羅性の警告)
- [x] テストを追加し `scripts/ci.sh` が通る (`tests/achc/diff/type_lits.hs` は GHC 9.4 と比べる。`tests/achc/diff/context_argument.hs`、
      `tests/achc/parse/type_lits.hs`、`tests/achc/fail/compile/typelits_*.hs`、`typelits.rs` の単体テスト)

## メモ

- 設計は 14-achc-advanced.md §2.9・ADR-146。GHC が受け付けるプログラムの意味は変えず、GHC ではプラグイン
  (ghc-typelits-natnormalise・ghc-typelits-knownnat) が要る形も通す。
- 作業中に入れた一般の変更: 引数の型の `forall` のない文脈 `(C a => r) -> r` を入れ子の文脈として読む。与えられた制約の下の要求を、
  剛体変数に関わらなくても内側の与えられた制約から先に解く (GHC と同じ。同書 §2.4)。`deriving` は種が `Type` でない型の引数に
  文脈を付けない。文脈の `n + 1 ~ m` を `~` で分けて読む。
- `case` が `do` の最後の文で、選択肢が GADT の等式を与えると、結果の型が外のメタ変数のままで E0620 になる (FEAT-0146 の
  「含意制約の一部の遅延」の項目)。テストは型シグネチャのある関数に分けた。
- 型変数のない局所シグネチャの文脈 (`go :: Show a => String`) で Core Lint の内部エラーになるのを見つけた (この版より前から。
  BUG-0058)。
- 互換性の計測 (`scripts/compat.sh`): pass 155 → 158。GHC の typecheck/TcTypeNatSimpleRun・TcTypeSymbolSimpleRun
  (以前は parse) と numeric/T18509 (以前は module) が通るようになった。
- 制限 (同書 §2.9): 型レベルの文字、`TypeError`、`Data.Type.Ord`、`-` などの `KnownNat`、変数と型の形でない与えられた算術の等式
  (`n + m ~ 5`) からの推論。曖昧さの検査はないので、`Proxy (n + 5) -> …` のような型も受け付ける (使う所で改善が決める)。
