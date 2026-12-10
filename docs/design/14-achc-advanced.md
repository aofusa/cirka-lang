# 14. aCHC 後期拡張: 高度な型・依存型・検証・効果

aCHC (試作A) は、初期の検証 (GC なしで Haskell が動くか・所有権拡張の書き味: H1–H4) の後、
**CirkaLang で検証済みの** 依存型・検証機能・効果システムを Haskell の拡張として取り込む (ADR-027)。

## 1. 順序と前提

```
aCHC H1–H4 (GC なし・所有権)  ──────────────────────────────┐
CirkaLang v0.0.4 (依存型・証明・検証) ───┐                    │
                                       ├─► aCHC H5 高度な型 ─► aCHC H6 依存型・検証 ─┐
CirkaLang v0.0.7 (効果・能力・セッション) ─────────────────────────────────────────► aCHC H7 効果・能力・セッション
```

| 原則 | 内容 |
|------|------|
| 最優先は GC なしと所有権 | H5 以降は H1–H4 (評価レポート FEAT-0132 を含む) の完了後に着手する |
| CirkaLang で先に検証する | 依存型・検証は CirkaLang v0.0.4、効果・能力・セッション型は v0.0.7 のリリース後に、その評価を踏まえて aCHC に入れる |
| Haskell の意味を変えない | 追加する機能はすべて GHC の拡張・提案、Liquid Haskell、既存の効果ライブラリの流儀に沿い、`.hs` の意味を変えない (TypeScript の考え方を維持) |
| 実行時コストゼロ | 型・証明・述語は消去される (多重度 0)。効果は evidence passing で末尾再開形のハンドラを関数呼び出しと同じコストにする |
| 共通基盤を再利用する | `cirka-smt`、証明済み事実による検査除去、効果ハンドラの Core 上の変換は CirkaLang と共有する |

## 2. H5: 高度な型システム

GHC と同じ構文・意味で次の拡張を扱う (02 §1.2 の後期分)。

| 拡張 | 内容 | 実装上の要点 |
|------|------|--------------|
| `GADTs`, `ExistentialQuantification` | 構築子ごとの型の精密化、存在型 | 局所的な型等式制約 (OutsideIn(X) の簡易版)。GADT のマッチには型注釈を要求する |
| `TypeFamilies` | open / closed / 関連型族、データ族、等式の制約 | 単一化と制約ソルバでの型族の簡約 (§2.7)。単射性は後回し |
| `DataKinds`, `PolyKinds`, `KindSignatures` | 構築子の昇格、型レベルのリスト・タプル、種多相 | 種の推論と検査 (§2.8)。種 `Type`/`LType` と昇格した種の共存 (LType は昇格しない) |
| `MultiParamTypeClasses`, `FunctionalDependencies` | 関数従属による改良、多引数クラスのスーパークラス | 制約ソルバの improvement (FEAT-0143、§2.3) |
| `TypeOperators`, `ConstraintKinds`, `RankNTypes` (完全) | | 型演算子・制約のシノニムは §2.8。`forall` 型の α 同値は FEAT-0143 (§2.3)、`RankNTypes` の残りは FEAT-0155 |
| 型レベル `Nat` / `Symbol` (`GHC.TypeLits` 互換) | 型レベルの算術・文字列 | 組み込みの族の評価・改善と多項式の正規化、`KnownNat` / `KnownSymbol` (§2.9) |

**Core での表現**: GADT や型族による型等式は、共通 Core では CirkaLang の依存型と同じく `Any` / `cast` で表す (ADR-021)。
型等式の正しさはフロントエンドの型検査器が保証し、Core Lint は `cast` の制約 (boxed 型間のみ) だけを検査する。
将来、Core Lint の検査力を上げる必要があれば、等式の証拠 (coercion) を Core に追加することを検討する。

### 2.1 GADTs と存在型 (FEAT-0140)

**構文**: GADT 構文 (`data T a where C :: … -> T τ`。複数名の `C1, C2 :: …`、`data T :: Type -> Type where`、空の宣言も) と、
存在型の構文 (`data T = forall a. Show a => MkT a`。正格の印・中置構築子・レコードも) を受け付ける。どちらも以前は構文エラーだったので、
受け付けていたプログラムの意味は変わらない。`GADTs`・`GADTSyntax`・`ExistentialQuantification`・`ExplicitForAll` の pragma は
受け付けるが、構文を切り替えない (`forall`・`\case` と同じ)。

**正規形**: 型検査器は、どちらの構文で書いた構築子も GHC と同じ形に直す:
`K :: forall params exs. ctx => fields -> T params` と、局所的な型等式 `eqs` (パラメータの位置 i と型 τ の組)。
結果の型 `T ρ1 … ρn` の ρi がまだ使っていない型変数ならそれを i 番目のパラメータとし、そうでなければ (i, ρi) を等式にする。
残りの型変数が存在型の変数。`exs`・`ctx`・`eqs` がすべて空の構築子 (vanilla) は従来と同じ経路で扱うので、
`data T a where C :: a -> T a` は `data T a = C a` と同じ Core になる。

**構築**: パラメータと存在型の変数をメタ変数で具体化し、等式は単一化で確かめ、文脈の制約は辞書の要求にして構築子の先頭の
隠れた引数にする。要求は外側の汎化点で解くので、`pack x = MkT x` は `Show a => a -> T` と推論される。

**照合 (分岐のスコープ)**: パターンが vanilla でない構築子を含む節 (`case` の選択肢・関数の節・ラムダ・`\case`・`do` の束縛・
リスト内包の生成器・パターンガード) だけに分岐のスコープを開く。含まない節の型検査は変わらない。パターンガード (`| MkT x <- e`) の
スコープは、そのガードより後のガードと右辺 (FEAT-0146)。

- 存在型の変数は新しい剛体変数にする。分岐の外へ出ると E0621。
- 詰めた辞書は、分岐の中で与えられた制約になる。その辞書で解くのは、そのパターンより後に生じた制約だけ
  (左の列のリテラルの `Eq a` は、シグネチャの文脈か外側から解く。GHC と同じ)。
- 分岐の中のパターンの型注釈 (`MkS (y :: b)`) は、スコープにない型変数 `b` を束縛する (GHC のパターンで束縛される型変数)。
  存在型に名前を付ける唯一の方法。ほかの節でも同じ (BUG-0053)。
- GADT の等式は、被検査式の型の引数 (剛体変数) から構築子の型への **局所的な置換 σ** として、分岐の中だけで有効にする
  (OutsideIn(X) の簡易版)。単一化は、剛体変数で失敗するところでだけ σ を見る。
- σ があるあいだ、外側のメタ変数には触れない (untouchable)。それを束縛する必要のある等式は、その分岐の σ とともに遅延する
  (含意制約、FEAT-0146)。外側のメタ変数は、GHC と同じく分岐の外のコードだけが決め、分岐の等式からは推論しない。下の「遅延した等式」。
- GADT の照合には、等式の位置で被検査式の型が分かっている必要がある (分からなければ E0620)。
- 等式が矛盾する選択肢 (`Expr Int` の値に対する `BoolE`) には到達しない。W0623 を出し、右辺を実行時エラーにする (被検査式は評価する)。
  右辺は、等式のうち矛盾しない部分のもとで型検査する (GHC と同じ。`(Int, x) ~ (Bool, y)` からも `x ~ y` は使える)。
- 制約は、それが生じた時点で有効な等式だけで解く。左の列のリテラルの `Eq a` に、右の列の GADT の等式は使わない
  (分岐を出た制約は、その分岐の等式を使わない)。
- 等式の両辺の種が食い違う宣言 (`K1 :: K Int` と `K2 :: K Maybe`) は E0603。

遅延パターンと `let`/`where` のパターン束縛の中では、これらの構築子は E0622 (GHC と同じ)。

**遅延した等式 (FEAT-0146)**: 分岐の中で外側のメタ変数を束縛する必要がある等式 (単一化 1 回分の期待する型と実際の型) は、その時点の
σ と、外側とみなすメタ変数のレベルとともに記録し、単一化は成功したものとして続ける。記録した等式は、それを囲む含意
(型シグネチャのある束縛・多相の引数・文脈付きの型注釈) を閉じるときに、それぞれの σ のもとで単一化し直す:

- 分岐の中で生まれたメタ変数は束縛してよい (`B b -> (0, x && b)` の `0` の型は、外で決まった結果の型から決まる)。
- 外側のメタ変数がすでに決まっていれば検査になる。矛盾すれば通常の型エラー (E0601 など。σ の注記付き)。
- 外側のメタ変数がまだ決まっていなければ、もう一度遅延する。そのメタ変数がこの含意の中のもの (使い方をすべて見た後) なら
  E0620 で型シグネチャを促す。さらに外のものなら、外側の含意で同じことをする (最上位では E0620)。

```haskell
f :: E a -> a -> Int
f e x = let r = case e of { I _ -> x; _ -> 0 } in r + 1   -- 結果が r :: Int を決め、a ~ Int のもとで x :: Int を確かめる
g e x = let r = case e of { I _ -> x } in 0               -- r の型を決めるものがない: E0620 (GHC も拒否する)
```

遅延した等式のメタ変数は、`let` の汎化で汎化しない (外側のメタ変数はその `let` の外のレベルに下げる)。分岐の中で生まれたメタ変数の
制約は、分岐の終わりで既定化せずに外へ出す (再検査で決まりうるので)。GHC と同じく、外のコードが決めないメタ変数を分岐の等式から
推論しないので、受け付けるプログラムは GHC と同じ。

**レコード (FEAT-0146)**: vanilla でない構築子もレコード構文を使える。選択子は、構築子の結果の型 (GADT の等式で精密化した型。
`C :: { fld :: Int } -> T Int` の `fld :: T Int -> Int`) を引数に取る関数で、フィールドのない構築子には実行時エラーの節を足す
(照合しうる構築子だけ)。型が存在型の変数を含むフィールドの選択子は、照合 (レコードパターン) には使えるが、関数として使うと E0621。
レコード更新は、GHC と同じく型がデータ型の引数だけを含むフィールドだけ (存在型の変数を含むと E0621。GADT の構築子の結果の型が
決める変数、たとえば `Pair :: { arg1 :: Term b, … } -> Term (b, c)` の `b` も存在型の変数に数える)。更新は構築子と辞書を作り直す。型を変える GADT のレコード更新
(`{ arg = IsZero … }` で結果の型の等式が変わるもの) は GHC と同じく対応しない (E0601)。複数の構築子が同じフィールドに異なる型を
与える宣言は E0603。

**証拠と Core**: 分岐の右辺の型は σ を適用した形で型付き AST に書き、σ を適用した型とそうでない型の境目に `Coerce`
(Core の `cast`。MIR で消えるので実行時のコストはない) を置く。境目は次の 4 種類:

1. 分岐の値と、選択肢全体の型
2. 分岐の外で束縛した局所変数の参照
3. σ を使って解いた辞書 (与えられた制約を σ のもとで使った所)
4. σ で等しい型での、後続の列の照合 (`Pat::Coerce`)

Core では、存在型の変数を `Any`、文脈の辞書を `C Any` 型のフィールドにする。精密化されるパラメータは通常のデータのパラメータのまま
(06-ir.md §1.1)。高階の種の存在型の変数 (`forall f. Functor f => MkF (f Int)`、FEAT-0146) も `Any` にし、その適用 (`f Int`) も
`Any` にする。Core の `Any` はどの種の型の代わりにもなる (`Functor Any`)。存在型の変数の種は、フィールドと文脈での使い方
(文脈だけなら、そのクラスのパラメータの種) から決める。Core Lint は `cast` の制約 (箱型どうし) だけを検査するので、等式の健全性は型検査器が保証する。
境目の `cast` の書き漏らしは、デバッグビルドの Core Lint が ICE として見つける。

```
eval :: Expr a -> a            -- IntE :: Int -> Expr Int など
eval (IntE n) = n              --   ((Main.IntE n) (cast n a))
data Showable = forall a. Show a => MkShowable a
                               --   (data Main.Showable () (Main.MkShowable (Cirka.Base.Show Any) Any))
```

**網羅性**: 列の型の引数と等式が矛盾する構築子は、網羅性の検査と `case` の既定の選択肢から除く (`Expr Int` の照合に `BoolE` は要らない)。
構築子の等式による精密化はほかの列にも適用する (`f (I _) (I _)` のあとの `f (B _) (B _)` で不要な W0610 を出さない。FEAT-0142)。

**この版の制限 (E0624)**: vanilla でない newtype、LType の存在型の変数、`->`・`⊸`・`%1 ->` 以外の多重度のフィールド、
構築子の文脈の等式で、片方が (ほかの等式のない) 型パラメータでも構築子の型変数でもないもの。vanilla でない構築子を持つ型の `deriving` は E0615。
型族・DataKinds などとの組み合わせは FEAT-0141・FEAT-0142。

### 2.2 Control.Exception (FEAT-0145)

GHC の `Control.Exception` を存在型 (§2.1) の上に置く。投げる・捕まえるのは共通 Core の `raise`・`raise_io`・`catch`
([06-ir.md](06-ir.md) §1.8、FEAT-0040)、例外の経路の後始末は `cleanup`、捕まらなかった例外の表示はフック
([05-runtime.md](05-runtime.md) §6.5) で行う。`catch` を使わないプログラムは中止の様式 (ADR-125) のままで、今ある失敗の Core・表示・
終了コードは変わらない (下の「費用」)。

**例外の値** (ADR-131): 投げられる値 (Core の `Any`) は 2 種類ある。

- ランタイムのメッセージ (BYTES)。今あるすべての失敗 (`error`・`undefined`・パターンとレコードの失敗・0 での除算・範囲外・`<<loop>>`)
  がこれで、投げる側は変えない。`Int` の除算と負の量のシフトの溢れ (FEAT-0147) も、GHC の `overflowError` と同じ文言のメッセージで投げる。
  標準のハンドルへの出力の符号化の失敗 (BUG-0062) も、GHC の `IOError` を `show` した文言のメッセージで投げる (出力するプログラムが
  捕まらなかった例外のフックと `IOError` の `show` を持たずに済む)。
- Haskell の `SomeException` を `cast` で `Any` にしたもの (`throw`・`throwIO`)。

ライブラリは両方を `Exn` (Core の `Any` の newtype。`IORef` と同じ宣言) として受け取り、純粋な外部関数 `cirka_exception_is_message`
で見分ける。`cirkaSomeException :: Exn -> SomeException` は、メッセージを次の表で型付きの例外にする (上から順に試す)。

| メッセージ | 例外 |
|------|------|
| `divide by zero` | `DivideByZero` |
| `arithmetic overflow` | `Overflow` (FEAT-0147) |
| `Ratio has zero denominator` | `RatioZeroDenominator` |
| `<<loop>>` | `NonTermination` |
| `m ++ "\nCallStack (from HasCallStack):\n" ++ s` (`error`・`undefined`) | 内部の `CirkaErrorCallAt m ("CallStack (from HasCallStack):\n" ++ s)` (`ErrorCall m` として捕まる) |
| `…Non-exhaustive patterns in …`・`…Non-exhaustive guards in …` (位置の有無を問わない)・`non-exhaustive patterns`・`irrefutable pattern failed`・`irrefutable pattern` | `PatternMatchFail` |
| `No match in record selector …` | `RecSelError` |
| `…: Missing field in record construction …` | `RecConError` |
| `No instance nor default method for class operation …` | `NoMethodError` |
| `<stdout>: <位置>: invalid argument (cannot encode character '…')`・`<stderr>: …` (改行を含まない。BUG-0062) | `IOException` (`InvalidArgument`。ハンドル・位置・説明・ファイル名 (`<stdout>`) をメッセージから戻す) |
| ほか (`index out of bounds`・`Prelude.head: empty list` など) | `ErrorCall` (GHC の配列の範囲外も `ErrorCall`) |

表の型の `show` は GHC 9.4 の文言になる: `PatternMatchFail`・`RecConError`・`NoMethodError` は GHC と同じく末尾に改行を持ち
(GHC はこれらの文言を `untangle` で作る。コンパイラが作るパターンの失敗とレコードの構築の文言は改行で終わり、ほかのメッセージには
`cirkaLine` が足す)、ほかはメッセージそのもの (`tests/achc/diff/exc_runtime_texts.hs` で GHC と比べる)。

**パターンの失敗の文言** (BUG-0005): 型検査器が照合 (型付き AST の `Match`) ごとに GHC 9.4 の文言と位置 (`tast::Fail`) を付け、
脱糖器が照合の失敗の `panic` にする。位置は `file:行:列-列` (複数行は `file:(行,列)-(行,列)`) で、GHC の脱糖器が位置にする範囲と同じ。

| 照合 | 文言 | 位置 |
|------|------|------|
| 関数の束縛 (変数のガード付きの束縛 `v \| g = e`・インスタンスのメソッドを含む) | `Non-exhaustive patterns in function f` | すべての等式 (`where` を含む) |
| `case` | `Non-exhaustive patterns in case` | `case` の式 |
| ラムダ | `Non-exhaustive patterns in lambda` | ラムダの式 |
| `\case` | `Non-exhaustive patterns in \case` | `\case` の式 |
| 複数方向の `if` | `Non-exhaustive guards in multi-way if` | `if` の式 |
| パターン束縛 | `Non-exhaustive patterns in <パターン>` | 束縛全体 |
| ガード付きのパターン束縛 | `Non-exhaustive guards in pattern binding` | 束縛全体 |
| 遅延パターン `~p` | `Non-exhaustive patterns in <p>` | それを含む照合の位置 |

`<パターン>` は GHC の `ppr` と同じ形にする: 外側の括弧と `!` を除き、中置の構築子・タプル・リスト・レコードを GHC の空白で書き
(`a : _`・`(p, Just q)`・`R {fa = c}`)、名前とリテラルは書いたとおり (`0x10`)、利用者が書いた括弧は残す (`Just (o)`・`a : (b : _)`。
改名器は括弧を落とすので、ソースの範囲の前後の括弧から決める)。文言は改行で終わるので、捕まらなければ GHC と同じくプログラム名の
行のあとに空行が出る。`do` の束縛の失敗は `fail` の文言 (`Pattern match failure in 'do' block at …`、FEAT-0145) のまま。
型検査器が作る照合 (選択関数・`if` など。失敗しない) は脱糖器の文言 `non-exhaustive patterns` を持つ。`catch` は選別に合わない例外を元の値のまま投げ直すので、捕まらずに抜けたメッセージは今ランタイムが出すのと同じ
文字列になる。捕まらなかったメッセージは今までどおりランタイムが表示するので、
今ある失敗の表示は変わらない (変わるのは GHC 9.4 に合わせる `exitWith (ExitFailure 0)` と `do` の束縛の失敗の文言だけ:
[09-libraries.md](09-libraries.md) §1.2。パターンの失敗の文言は BUG-0005 で GHC の文言に変えた)。文言で型を決めるので、利用者の `errorWithoutStackTrace "divide by zero"` は
`DivideByZero` として捕まる (02 §10)。投げる所で `SomeException` を作る案 (すべての `error` とパターンの失敗に辞書と確保が要り、
全プログラムのコードが変わる)、メッセージに種類の印を付ける案 (すべてのゴールデンが変わる)、ランタイムが分類して Haskell の値を作る案
(Haskell の型の名前とデータの配置がランタイムに入る。不変の設計原則 6) は採らない。

**型の選別** (ADR-133): `class Show e => Exception e` に隠れたメソッド `cirkaExceptionType :: CirkaProxy e -> [Char]` を足す。
型検査器がすべてのインスタンスにインスタンスの頭部の型の修飾名 (`"Main.MyErr"`) を入れる (`Control.Exception` は公開しない)。
インスタンスで定義すると、ほかの名前を名乗れて `cast` が健全でなくなるので、GHC の公開されないメソッドと同じく E0201
(「見えるメソッドでない」。`Cirka.Base` を直接 import しても同じ)。既定の `fromException (SomeException x)` は、詰めた値の型の名前と求める型の名前が等しければ `cast` し、違えば `Nothing` を返す。
型の修飾名は全体プログラム (ADR-010) の中で一意なので、名前が等しければ `cast` は健全である。頭部が型引数を持つインスタンス
(`instance Exception (E a)`) は名前で `E Int` と `E Bool` を区別できないので E0625 (FEAT-0149)。`Typeable` (型の表現を導出する
クラス全体が要る) とハッシュの鍵 (衝突すると `cast` が健全でない) は採らない。

newtype が導出 (GND、03-type-system.md §7.2) した `Exception` のインスタンスは、GHC の GND と同じくメソッドが表現型のものの
キャストで、鍵もメソッドなので **表現型の鍵を共有する** (ADR-136)。`toException` は値を表現型の辞書で詰め (捕まらなければ表現型の
`show` で表示する)、`fromException` は表現型でも newtype でも合う。どれも表現が同じ型なので `cast` は健全で、E0625 は書いた
インスタンスにだけ適用する (`newtype Tagged t = Tagged Inner deriving Exception` は受け付け、`Tagged Bool` の値は `Tagged Int` として
捕まる。GHC と同じ)。スーパークラスの `Show` は newtype 自身のものなので、`Exception e` の文脈の `show` は newtype の `show` になる
(BUG-0049)。

```haskell
data SomeException = forall e. Exception e => SomeException e     -- `Exception Any` の辞書を詰める (§2.1)
class Show e => Exception e where
  toException :: e -> SomeException;  fromException :: SomeException -> Maybe e
  displayException :: e -> String;    cirkaExceptionType :: CirkaProxy e -> [Char]   -- 型検査器が定義する
  toException = SomeException;  displayException = show
  fromException (SomeException x) = cirkaCast x CirkaProxy          -- 名前が等しいときだけ cast
```

**`ErrorCall`**: GHC 9.4 は `data ErrorCall = ErrorCallWithLocation String String` とパターンシノニム `ErrorCall` を持つ。aCHC には
パターンシノニムがないので、`data ErrorCall = ErrorCall String` と、`error`・`undefined` のメッセージのための内部の
`CirkaErrorCallAt msg stack` を置く (メッセージを `"\nCallStack (from HasCallStack):\n"` で分ける)。`ErrorCall` の `fromException` は
両方を受け付けて `ErrorCall msg` を返すので、`\(ErrorCall m) -> …` は GHC と同じく照合し、`show (e :: SomeException)` は呼び出し履歴を
出す。`ErrorCall` として捕まえた値の `show` と投げ直しだけが位置を失う (02 §10)。構築子を 2 つにする案 (`\(ErrorCall m)` が位置付きの
値に合わない) と、名前解決で 1 つの名前を特別に扱う案は採らない。パターンシノニムは FEAT-0149。

**IO の例外** (ADR-134): `throwIO`・`ioError`・`fail`・`exitWith` は Core の `raise_io` で投げる (正確な例外)。`throw` は `raise`
(純粋なコードの不正確な例外。GHC と同じ)。正格性解析は効果の後の要求を前へ伝えないので (06-ir.md §1.8)、`throwIO` の前の出力と、
`throwIO` が投げる例外は GHC と同じく保たれる。`IOException` は GHC と同じレコードで、ファイルの失敗は発生源で型付きにする
([09-libraries.md](09-libraries.md) §1.2)。

**ライブラリ**: `Cirka.Base` が例外の中心を持ち、`Control.Exception`・`System.IO.Error`・`System.Exit` が再エクスポートする
(09-libraries.md §1.2)。主な定義は GHC と同じ:

```haskell
catch act h = primCatch act (\x -> case fromException (cirkaSomeException x) of
                                     Just e  -> h e
                                     Nothing -> primRaiseIO x)       -- 元の値のまま投げ直す
onException io what = primCatch io (\x -> what >> primRaiseIO x)
bracket before after thing = do { a <- before; r <- thing a `onException` after a; _ <- after a; return r }
finally a sequel = do { r <- a `onException` sequel; _ <- sequel; return r }
try a = catch (fmap Right a) (return . Left)                         -- try (return ⊥) は Right ⊥ (下)
evaluate = primEvaluate                                              -- let! x
mask f = f id                                                        -- 非同期例外がない
```

**`try` と `evaluate`**: IO のアクションの結果は GHC と同じく遅延で、`return x` は `x` を評価しない (06-ir.md §1.6 の IO の結果の箱、
BUG-0048)。`try (return ⊥)` は `Right ⊥` になる。`evaluate x` は `x` を `let!` で評価してから箱に入れる。効果の境 (06-ir.md §1.8) が
`evaluate` の評価を前の出力とアクションの後に (`catch` のあるプログラムでは `IORef` などへの書き込みの後にも) 保つので、GHC の
`seq#` に当たる別のプリミティブは要らない。

`Handler` は存在型 (`data Handler a = forall e. Exception e => Handler (e -> IO a)`)、`mask` 系は `RankNTypes`。
`mask (\restore -> …)` と、ランク 2 の型注釈を持つ関数を `mask` に渡す形は、`forall` 型どうしの単一化 (α 同値、§2.3) で
型検査を通る (FEAT-0145 の時点では E0601 だった)。非同期例外はないので、
`bracket` などは `mask` のない GHC の定義と同じ順に動く。`Release` が投げた例外は元の例外に代わる (GHC の `bracket` と同じ)。
`assert` は置かない (GHC の挙動が `-O` で変わる)。例外の中心を `Cirka.Base` の下の別のモジュール (`Cirka.Exception`) に置く案は、
`Show`・`Eq` を使えず循環するので採らない (Prelude が `ioError`・`userError` を出し、フックはすべてのプログラムに要る)。

**捕まらなかった例外** (ADR-132): `Cirka.Base.cirkaUncaught :: Exn -> IO Int` は GHC 9.4 の `topHandler` と同じく、`ExitCode` なら
何も表示せずにそのコードを返し (`ExitFailure` の -127〜-1 は返らずにシグナルで終える。GHC 9.4 の `exitHelper`、05-runtime.md §7、
BUG-0050)、ほかは `showsPrec 0 e ""` を表示して 1 を返す。ランタイムはメッセージをフックに渡さないので (05-runtime.md §6.5)、
フックは値をそのまま `SomeException` として読み、`cirkaSomeException` の表を通さない (表のコードは `catch` を使うプログラムにだけ
入る)。脱糖器が `main` の包みの隣で `$uncaught : Any -> Int#`
に包み、Core の `Program.uncaught_hook` に登録する (05-runtime.md §6.5)。`Main.main` を `catch` で包まないので、`catch` のない
プログラムは中止の様式を保つ。フックの `show` が投げた例外はランタイムの書式で表示する (GHC はもう一度最上位の処理に通す: 02 §10)。

**`.chs` の後始末** (ADR-135): `Release` と利用者の `Drop` は例外の経路でも実行する ([03-type-system.md](03-type-system.md) §3.1)。
`catch` のないプログラムでは例外がその場でプログラムを終えるので実行しない。

**費用**:

- `catch` が Core に入るのは `primCatch` を通してだけで、それを呼ぶのは `Control.Exception`・`System.IO.Error` の関数だけである。
  使わなければ DCE が消すので `Module::catches` は偽のまま (中止の様式)。フックは `catch` ではなく、`cleanup` は `catch` のない
  プログラムでは動作の実行になる。
- 今ある失敗はどれも Core もメッセージも変わらず、`raise`・`raise_io` が生きていなければフックも登録もない。コードが変わるのは次の
  3 つだけ: (a) 効果の境 (ADR-134) が正格性の注釈か `strictify` の判断を変えたとき、(b) `raise_io` を持つとき (`exitWith`・`ioError`・
  `fail`・`throwIO`・ファイルの失敗・EOF): フックの登録と投げる冷たいコードが付く、(c) `readFile`・`writeFile`・`appendFile` を使う
  とき (記述子の関数を呼ぶ。入出力が律速)。
- `catch` を使うプログラムはアンワインドの様式の費用を払う (FEAT-0040 の計測: aCHC の `.hs` で大きさが 4.6〜6.1 %、時間が最大 5.8 %
  増える。bench-report.md)。FEAT-0145 の前後の差 (ベンチの LLVM IR の差分と、変わったプログラムの時間) も bench-report.md に記録する。
- ゼロコストの確認: `tests/achc/run/zerocost/io_after_effect.hs` (数歩ごとに出力する `IO` のループと `Int` の累積) が、bang パターンで
  書いた同じループと同じ費用 (`same-cost-as`) であること。

### 2.3 関数従属・多引数クラスのスーパークラス・RankNTypes (FEAT-0143)

**関数従属** (`FunctionalDependencies`、ADR-139): クラス宣言の頭部の後に `| a -> b, a b -> c` と書く (左辺は空でもよい)。
両辺はクラスの引数でなければならない (E0201)。型検査器はクラスごとに従属を引数の位置の組として持つ。関数従属を持つクラスが
1 つもなければ、以下の改良と検査は何もしない (型検査の結果は前と同じ)。

- **改良** (improvement): 要求された制約 `C t̄` について、従属 `ls -> rs` ごとに次を変わらなくなるまで繰り返し、`rs` の位置の
  引数を単一化する。改良は、束縛のグループの汎化の前 (水準を下げる前)・型シグネチャの検査の終わり・トップレベルの解決の前と、
  解決と頭部正規形への簡約の途中の各制約で行う。
  - インスタンスとの一致: インスタンスの頭部の `ls` の位置が `t̄` の `ls` の位置に一方向に一致するなら、`rs` の位置の引数を
    頭部の引数 (一致で決まらないインスタンスの変数は新しいメタ変数) と単一化する (`foo :: [a] -> b` を `instance Foo [a] (Maybe a)`
    で `Maybe a` にする)。`rs` の位置がすでに一致するなら何もしない。
  - 与えられた制約との一致: 型シグネチャの文脈 (とそのスーパークラスの閉包) の `C ū` と `ls` の位置が等しいなら `rs` の位置を
    単一化する (`MonadState Int m =>` の下の `get` の結果は `Int`)。存在型のパターンが持ち込んだ辞書は、解決と同じく、その
    パターンの後に生じた制約にだけ使う。
  - 要求どうし: 同じクラスの 2 つの要求の `ls` の位置が等しいなら `rs` の位置を単一化する。

  単一化に失敗すれば E0601 (制約ごとに 1 度。どの従属で何と食い違ったかを注記する)。解決と簡約の途中の改良は失敗を報告せず、
  その制約は解けないまま残る (前後の改良か解決が報告する)。GHC と同じく、改良は型を決めるだけで辞書は作らない (解決は従来どおり
  インスタンスと与えられた制約から)。
- **インスタンスの検査** (E0626): 整合性 (同じクラスの 2 つのインスタンスの頭部の `ls` の位置が単一化できるなら、`rs` の位置は
  その単一化のもとで等しい) と緩い被覆条件 (`rs` の位置の型変数は、`ls` の位置の型変数から、インスタンスの文脈の制約の従属と
  そのスーパークラスを通して決まる。GHC の `UndecidableInstances` のもとの条件) を確かめる。`UndecidableInstances` の pragma は
  受け付けるが、条件は変えない (いつも緩い条件。mtl の `instance MonadState s m => MonadState s (ReaderT r m)` に要る)。
- **頭部にない文脈の変数**: インスタンスの文脈は、頭部の変数から従属で決まる型変数を使える (`instance (Times a b p, Plus b p c) =>
  Times (S a) b c` の `p` は `Times a b p` の `a b -> p` で決まる)。決まらない変数は E0201。解決では、それらを新しいメタ変数にして文脈の制約を解く (改良が決める)。
- **解決の深さ**: 緩い被覆条件のもとでは解決が止まることを保証できず、文脈が頭部より大きいインスタンスは関数従属がなくても
  際限なく適用されうる (前は型検査が終わらなかった: BUG-0051)。インスタンスによる解決の深さを 200 段 (GHC の `-freduction-depth` の
  既定と同じ) までにし、超えれば E0627 (1 度だけ。根の制約を述べ、繰り返し使われたインスタンスを示す)。解決が同じ制約に戻る
  場合 (`instance Eq (r (D r)) => Eq (D r)` の `Eq (D [])` が `Eq [D []]` を経て `Eq (D [])` に戻る) は、GHC と同じく解いている
  途中の辞書を使う再帰的な辞書にする (§2.6)。E0627 は同じ制約に戻らずに育ち続ける場合 (`instance C [[a]] => C [a]`) だけ。

**多引数クラスのスーパークラス**: クラスの文脈には、クラスの変数を引数とする任意のクラスの制約を書ける (`class Monad m => MonadState s m`、
`class (Monoid w, Monad m) => MonadWriter w m`)。制約の引数はクラスの変数で作った任意の型でよい (`FlexibleContexts`、FEAT-0156 の
§2.5。前は変数そのものに限り E0001 だった)。スーパークラスは (クラス, クラスの変数で書いた制約の型) の組の列として
持ち、辞書のフィールドとセレクタ `C$super<i>` (型引数はクラスの変数) を作る。与えられた制約からの解決と包含の判定は、
スーパークラスの閉包を置換を通して深さ優先の前順で辿る (1 引数クラスでは前の選択子の連鎖と同じ順)。インスタンスの宣言は
スーパークラスの制約を頭部で具体化して解く。スーパークラスの循環 (`class B a => A a`、`class A a => B a`) は E0001 にし、
循環を閉じる辺を除いて続ける (GHC は `UndecidableSuperClasses` なしでは拒む。前の aCHC は黙って受け付けていた)。

**クラスの変数の種**: クラスの変数の種は、メソッドの型の中での適用から構造的に求める (`class MonadTrans t where
lift :: Monad m => m a -> t m a` の `t` は `(* -> *) -> * -> *`)。前は適用の引数の数だけを数えて `* -> * -> *` とし、
Core Lint の ICE になった。メソッドが決めない変数は、スーパークラスの制約の引数の位置から求める (`class Monad m => C1 m x` の
`m` は `* -> *`。スーパークラスがさらにスーパークラスから求めるものは、決まらなくなるまで繰り返す)。どこからも決まらなければ `*`。

**RankNTypes**: `forall ā. τ` と `forall b̄. σ` (変数の数が同じ) の単一化は、両方の束縛変数を同じ新しい剛体変数に置き換えて本体を
単一化する (α 同値。GHC 9 の単純な包摂と同じく、深い具体化はしない)。剛体変数は内側の水準に置くので、外側のメタ変数には入らない。
これで `mask (\restore -> restore act)` (λ の引数の型が期待された型から決まり、本体を検査した後の λ の型が期待された型と
単一化される) と、ランク 2 の型注釈を持つ関数を `mask` に渡す形が型検査を通る。残り (文脈を持つ多相型・具体化・多相型の
パターン・文脈付きの型注釈の式) は §2.4 (FEAT-0155)。

**ライブラリ**: transformers / mtl の部分集合は §2.5 (FEAT-0156)。`tests/achc/diff/mtl_classes.hs` はクラスと変換子を
プログラムの中で定義する。

### 2.4 文脈を持つ多相型と具体化 (RankNTypes の残り、FEAT-0155)

GHC 9 の単純な包摂 (simplified subsumption) の範囲で RankNTypes の残りを入れる (ADR-141)。型は注釈から決まるものに限り、
多相型を推論で保つことはしない (`ImpredicativeTypes` の Quick Look は対象外)。

- **表現**: 入れ子の `forall ā. C₁ ā, …, Cₙ ā => τ` は `Ty::Forall(ā, d₁ -> … -> dₙ -> τ)` になる (`dᵢ` は `Cᵢ ā` の辞書の型)。
  文脈は辞書の型を引数とする矢印として本体の前に並ぶ。クラスの辞書の、自分の文脈を持つメソッドのフィールドと同じ形なので、
  単一化 (α 同値)・ゾンク・種・脱糖と Core の型はそのまま扱える。矢印の引数の型の頭部がクラスで、引数の数がクラスの変数の数と
  同じとき、その矢印を文脈として読む (クラスと型は名前空間を共有するので、値の矢印と取り違えない)。メッセージでは
  `forall a. Show a => a -> String` と表示する。前は入れ子の `forall` の下の制約が E0001 だった。
- **検査**: 多相型に対して式を検査するときは、変数を剛体変数にし、文脈の制約を与えられた制約 (辞書の引数) にして本体に対して
  検査する。結果は辞書の λ を持つ局所的な多相の束縛 (`$poly`)。剛体変数と内側のメタ変数に関わる要求はそこで解き、ほかは外へ
  出す (局所的な型シグネチャと同じ)。多相の引数・構築子とレコードのフィールド・`mask` の引数などが同じ規則に従う。
- **具体化**: 推論のモードで多相型を得た式 (多相型の引数とパターンで束縛した変数・多相型を結果とする関数の適用・多相の
  フィールドの選択子の適用) は、変数を新しいメタ変数で、文脈を辞書の要求 (穴) で具体化し、結果がまた多相型なら繰り返す。
  GHC と同じく、多相型の結果は適用の連鎖に沿って引数を与えるたびに具体化される (`konst :: Int -> forall a. a -> a` の
  `konst 0 True`)。型付き AST には任意の式への型の適用がないので、変数でない式は単相の `let` (`$inst`) に束縛してから型を
  適用する。
- **関数の等式**: 型を引数ごとに分ける途中で多相型に出会ったら (`konst _ x = x`)、そこで変数を固定し文脈を与えて残りの引数を
  分ける。変換は、その位置より後の引数の λ と照合を、辞書の λ を持つ多相の束縛に入れる
  (`\x₁ … xᵢ -> let $poly = Λā. \dicts -> \xᵢ₊₁ … -> match … in $poly`)。照合は全部の引数がそろったときに行う (GHC と同じ)。
- **多相型の値のパターン**: 多相型の値を構築子・リテラル・組・リスト・レコードのパターンで調べるときは、値を具体化してから
  照合する (`newtype FA c = FA (forall x. c x)` の `FA (L x)`、`newtype Nums = Nums (forall a. Num a => [a])` の
  `Nums (x : _)`)。型付き AST では `Pat::View` (値を具体化する関数・列の型・具体化した型・パターン) で表し、照合の変換は
  具体化した値を `let` に束縛して照合を続ける。変数のパターンは多相型の値をそのまま束縛する。
- **型注釈の式**: `(e :: forall a. Show a => a -> String)` は、そのシグネチャを持つ局所的な束縛として検査し (文脈は与えられた
  制約)、使う所で具体化する。前は文脈を無視して E0608 になっていた。
- **`forall` のない文脈の引数** (FEAT-0144): 引数の型の文脈 `(KnownNat n => r) -> r` は、変数のない `forall` の下の文脈として
  読む (GHC の rank-2 の型と同じ)。前は関数自身の文脈になっていた (`withKnownNat` が書けなかった)。
- **内側の与えられた制約から解く** (FEAT-0144): 与えられた制約の下で検査した式・束縛の要求は、剛体変数に関わらなくても、
  その与えられた制約 (とそのスーパークラス) にそのまま一致するものはそこで解く (GHC と同じく内側の与えられた制約を先に使う)。
  前は外へ出してから解こうとして、変数のない文脈 (`(Show a => a -> String)`) の引数の中の `Show a` が E0608 になった。
- **メッセージ**: 多相型の剛体変数に関わる E0604 は、それを束縛した多相型を注記する (`` `a` is a rigid type variable bound by
  the polymorphic type `forall a. Show a => a -> String` expected here``、等式の途中の多相型なら `in the type signature`)。
  多相型の文脈にない制約を使う E0608 は、その文脈に含まれないことを注記する。
- **DeepSubsumption は採らない**: 多相型どうしは α 同値でだけ一致し、深い具体化・矢印の引数の反変な包摂・自動の η 展開は
  しない。`DeepSubsumption` は GHC 9.2.4 以降、Haskell98 / Haskell2010 の言語では既定で有効だが、GHC 9.4 の既定の言語の
  GHC2021 では無効。互換性の計測 (`tests/achc/compat`) で、深い包摂を要するために通らないプログラムはなかった (結果は
  FEAT-0155 のチケット)。要するプログラムは、GHC2021 と同じく λ で η 展開すれば通る。

### 2.5 transformers / mtl の部分集合 (FEAT-0156)

GHC 9.4 に同梱の transformers 0.5.6 と mtl 2.2.2 のよく使う部分を `cirka-base` に書き下ろす (BSD-3 のソースは写さない。ADR-142)。

- **transformers**: `Data.Functor.Identity`・`Control.Monad.Trans.Class` (`MonadTrans`)・`Control.Monad.IO.Class` (`MonadIO`。base)・
  `Control.Monad.Trans.{State,Reader,Writer,Except,Maybe}`。`State`・`Writer` は GHC と同じく遅延の版 (組を遅延パターンで
  照合する。`evalState` で無限の結果の頭だけを使える) を既定にし、`.Strict` の版も置く。変換子は `newtype` なので、表現は
  中の関数そのもの (02-language-extensions.md の newtype と同じく、構築子の適用と照合は費用がない)。
- **mtl**: `Control.Monad.{State,Reader,Writer,Error}.Class` (`MonadState`・`MonadReader`・`MonadWriter`・`MonadError`。関数従属つき)
  と、各変換子を通す持ち上げのインスタンス、まとめのモジュール `Control.Monad.{State,Reader,Writer,Except,Identity,Trans}`
  (`.Lazy`・`.Strict` も)。GHC 9.4 の mtl 2.2.2 と同じく、まとめのモジュールは `Control.Monad` と `Control.Monad.Trans` を
  再エクスポートする (mtl 2.3 はやめた。`when` などを `Control.Monad.State` から得る古いプログラムが通る)。
  `MonadError IOException IO` は `ioError` と `catch` (`Control.Exception`、§2.2) で書く。
- **関数のインスタンス**: `Functor`・`Applicative`・`Monad` の `((->) r)` (`Cirka.Base`) と `MonadReader r ((->) r)`。型検査器は
  前から `m a` と `r -> a` を `m := (->) r` で単一化する。Core では部分適用の `(->)` を型構築子 `->` (種 `Type -> Type -> Type`、
  引数は箱入りの型) とし、2 つ目の引数を得たら `Type::mk_app` が関数型 `Fun(Many, a, b)` に正規化する (代入による適用も同じ所を
  通る)。前は Core Lint の ICE (`unknown type constructor`) だった。
- **クラスの機能**:
  - スーパークラスの制約の引数に、クラスの変数で作った型を書ける (`class MonadState Int m => Counter m`)。辞書のフィールドと
    選択子・与えられた制約の閉包・インスタンスの宣言での解決は、制約の型に代入するだけでそのまま扱える。クラスの変数でない
    型変数は E0201。
  - 要求のスーパークラスを通した改良: 改良 (§2.3) は、要求された制約のスーパークラスの閉包のうち関数従属を持つクラスの制約も
    改良だけに使う (GHC が要求のスーパークラスを展開するのと同じ。辞書は作らない)。`class Convert a b => Twice a b` の
    要求 `Twice Int b` が、インスタンス `Convert Int Bool` から `b` を `Bool` に決める。食い違いは E0601 で、どの要求の
    スーパークラスかを注記する。
- **費用**: 1 層の `StateT s IO` のループは、状態を手で受け渡すループと同じ費用 (`tests/achc/run/zerocost/statet.hs` の
  `same-cost-as: statet_hand.hs`。-O2 で最適化した MIR の関数は名前を除いて一致する)。クラスの特殊化と newtype の消去で、
  `get`・`put`・`lift` と `>>=` は状態を引数とする関数の呼び出しになり、インライン化で消える。文脈を持つインスタンスの辞書
  (`MonadState s (StateT s m)` は `Monad m` を要する) は、特殊化の前の簡約で使う所にインライン化され、フィールドが λ のまま
  遅延の `let` に束縛される。簡約器は引数がアトムの構築子しか既知としないので、そこから `put` を選ぶ `case` が残り、
  ループが辞書を組み立てていた (最適化した MIR が 2.4 倍)。簡約器は、後で分解される遅延の辞書のフィールドを先に束縛して
  既知の構築子にする (16-performance.md §4)。

### 2.6 再帰的な辞書 (FEAT-0157)

インスタンスによる解決は、解いている途中の制約に戻ることがある (`instance Eq (r (D r)) => Eq (D r)` の `Eq (D [])` は
`Eq [D []]` を経て `Eq (D [])` に、`instance Show (f (Fix f)) => Show (Fix f)` の `Show (Fix L)` は `Show (L (Fix L))` を経て
`Show (Fix L)` に戻る)。GHC と同じく、戻った制約は作っている途中の辞書で解く (余帰納的な解決。ADR-143)。

- **解決**: インスタンスを適用して解いている制約 (ゾンクして正規形にしたもの) をフレームとして外側から積む。フレームの制約に
  また出会ったら、その辞書への参照にする。参照されたフレームとその上のフレームは一つの再帰的な組になり、組のいちばん下の
  フレームを解き終えたときに組の辞書をまとめて束縛する (積んだフレームの上の強連結成分)。文脈の推論 (頭部正規形) でも、
  戻った制約は何も要らない。
- **束縛**: 組の辞書はトップレベルの束縛にする (局所的な値の `letrec` は参照カウントで回収できない循環になる)。組が外から使う
  もの (型変数・まだ解けていないメタ変数・与えられた辞書・後で解く穴) は束縛の引数にし、使う所で渡す。
  - 閉じた組 (外のものを使わない。`Eq (D [])`・`Show (Fix L)`) は定数の組で、辞書は 1 度だけ作る。ほかの定数の辞書
    (`$fEq0` は既定のメソッドが自分を参照する) と同じく CAF なので不死で、循環してもリークにならない (04-memory-model.md §5)。
  - 開いた組 (`showAll :: Show a => [a] -> String` の `Show (Fix (ListF a))` は与えられた `Show a` を使う) は関数の組。
    再帰の参照は自分の呼び出しを遅延の引数に置くので、辞書は使う深さまで 1 段ずつ作られ (`cirka-base` の `fix` と同じく
    共有しない)、循環がなく参照カウントで解放される。GHC は 1 つの辞書に結ぶので、深い値では aCHC の方が多くの辞書を作る
    (値の深さに比例し、辞書ごとに 1 度)。
- **スーパークラスの規則**: 再帰的な辞書のスーパークラスが自分自身から取られて止まらなくならないように、GHC の規則
  (Note [Recursive superclasses]) に合わせる。インスタンス宣言のスーパークラスの制約を、文脈の制約のスーパークラスとして
  解くのは、選択の途中の制約がすべてインスタンスの頭部より小さい (型の構築子と変数の数) ときに限る。文脈の制約そのものと、
  インスタンスを適用した後の制約は制限しない。T5913 の `instance L2 T => L1 T` は、スーパークラス `L0 T` を `L2 T` から取らず
  `L0 T` のインスタンスで解く (取ると `L1 T` の再帰的な辞書の `L0` が自分自身を選び、止まらない)。文脈が頭部より小さい
  インスタンス (Paterson の条件) には影響しない。取れずに解けなければ E0608 に、取らなかった文脈の制約を注記する。

### 2.7 型族と等式の制約 (FEAT-0141)

GHC と同じ構文・意味で、open / closed / 関連型族、データ族と、型シグネチャ・インスタンスの文脈の `~` を扱う (ADR-144)。
`TypeFamilies` の pragma は受け付けるが構文を切り替えない (`family` は `type`・`data` の後でだけ予約語として扱う)。

**宣言**:

| 形 | 意味 |
|----|------|
| `type family F a b [:: k]` | open 型族。インスタンスは `type instance F t1 t2 = s` (どのモジュールでもよい) |
| `type family F a where { F t1 = s1; F t2 = s2 }` | closed 型族。式は上から順に試す |
| `data family D a [:: k]` | データ族。インスタンスは `data instance D t = …`・`newtype instance D t = …` (導出もできる) |
| クラスの本体の `type F a [:: k]`・`data D a` | 関連族 (引数にクラスの変数を含む)。`type F a = s` (または `type instance`) は既定 |
| インスタンスの本体の `type F t = s`・`data D t = …` | 関連族のインスタンス。クラスの変数の位置はインスタンスの頭部の型と同じでなければならない |

族の適用は宣言の引数の数で飽和していなければならない。インスタンスの頭部に型族の適用は書けない。open 型族のインスタンスどうしは、
左辺が単一化できるなら、その代入で右辺が一致しなければならない (GHC の compatible)。どれも E0628。

**データ族**: データインスタンスは表現の型 (GHC の `R:DInt`) を持つふつうのデータ型にして、族の適用をその表現の型に簡約する
(`D Int` → `R:DInt`、`D [a]` → `R:DList a`。表現の型の引数はインスタンスの型変数)。構築子・照合・導出・Drop・Core は
ふつうのデータ型と同じ経路を通る。データ族は単射なので、同じデータ族の適用どうしは引数を単一化する。診断では元の `D Int` で表示する。
データインスタンスの構築子とフィールドは族の子で、族を別のモジュールで宣言していても `D(..)` でエクスポート・インポートする
(GHC と同じ。名前解決は、インポートを読んだ後で族の宣言されたモジュールを親に付け直す)。

**簡約**: 族の適用は、引数を正規化してから簡約する。

- open 族は左辺が一致するインスタンスで簡約する (左辺の型変数だけを具体化する一方向の照合)。
- closed 族は上から順に式を試す。式 i の左辺が一致し、それより前の式 j がすべて、引数と **apart** (メタ変数・剛体変数も
  具体化されうるものとして単一化できない) か式 i と **compatible** なら i で簡約する。一致しない式が apart でなければそこで止まる
  (`F a` は `F Int = …` の式で止まる。`a` が後で `Int` になりうる)。
- 簡約は 1 つの型につき 200 段まで (GHC の `-freduction-depth` の既定)。超えたら E0629。

**単一化**: 族の適用は簡約してから比べる。簡約できない適用 (止まった適用) は、同じ適用 (引数が構文的に等しい) とメタ変数
(それに束縛する) としか直ちには一致しない (型族は単射でないので引数どうしを単一化しない)。それ以外の等式は **保留** し、
メタ変数が解けた後で簡約し直す: 束縛の組を一般化する前、型シグネチャを持つ束縛の検査の後、トップレベルの最後。
保留した等式に現れるメタ変数は一般化しない (`MonoLocalBinds` と同じく単相のまま外へ残し、使う所で決まるのを待つ)。
最後まで残った等式は E0601 にし、止まった適用を「簡約できない」と注記する。

**クラス**: 解く制約・与えられた制約・インスタンスの頭部の族を正規化してから比べる (データ族の適用は表現の型になる)。
関連族のインスタンスがない (既定もない) インスタンスでは、その適用は止まったまま残る (GHC と同じく、使う所で E0601 になる)。

**等式の制約 `t1 ~ t2`**: 型シグネチャの文脈 (`(F a ~ b) => …`)・インスタンスの文脈 (`instance (a ~ Char) => C [a]`) に書ける。
辞書を持たない (実行時の引数にならない)。

- **型シグネチャ**: 等式は、シグネチャで量化した型変数について解く。片方がその変数で他方に現れないなら、変数を他方の型で
  置き換える (`(F a ~ b) => a -> b` は `a -> F a`、`(a ~ Int) => a -> a` は `Int -> Int`)。両辺が同じ型構築子の適用なら分解する。
  使う所では置き換えた型を具体化するので、等式は単一化として要求される。束縛の本体では、与えられた等式がそのまま成り立つ
  (変数がもう他方の型になっている)。
- **インスタンス**: 選択では、頭部が一致した後に等式を単一化する (`instance (a ~ Char) => C [a]` は `C [m]` を選んで
  `m := Char` を決める。GHC と同じ改良の慣用句)。等式の変数は頭部になくてもよい (等式が決める)。メソッドと辞書は、等式を
  インスタンスの型変数について解いて置き換えた頭部 (`C [Char]`) で検査・構築する。辞書の型も置き換えた頭部の型で、選んだ所では
  等式の単一化で同じ型になる。
- 片方が型変数でない与えられた等式 (`F a ~ Int`) と、クラスの文脈 (スーパークラス) の `~` は扱わない (E0624)。
- **GADT の照合**: 構築子の結果の添字が族の適用のときも、照合で得る局所的な等式 (§2.1) は族を簡約してから使う。簡約できない
  型族の適用を含む等式は何も与えない (型族は単射でないので分解しない: `F c ~ F Int` から `c ~ Int` は出ない。`F Char` と
  `F Int` が同じ型でありうる)。その分岐は到達しうるものとして扱う。片方が剛な型変数なら、その変数を族の適用に精密化する
  (`n ~ F k`)。データ族は単射なので、同じデータ族の適用どうしは引数を分解する。

**Core**: 族の適用は `Any` にする (§2 冒頭、ADR-021)。簡約できるものは型検査器の最後の段 (`finish`) で簡約した型にするので、
Core に残る `Any` は、多相の束縛・構築子・メソッドの型の中の止まった適用だけ。型が食い違うのは、それらを具体化した所
(`h :: a -> F a` の `h @Int` は Core で `Int -> Any`、使う所では `Int -> Bool`) なので、そこに `cast` を置く:

- 型に族の適用を持つ大域・局所の多相の束縛 (クラスのメソッドの選択子・既定のメソッドを含む) の参照は、具体化して簡約した型に
  `cast` する (簡約で型が変わるときだけ)。
- フィールドの型に族の適用を持つ構築子は、構築では引数を Core のフィールドの型 (`Any`) に `cast` し、照合ではフィールドを
  簡約した型に `cast` してから照合する (FEAT-0140 の `Pat::Coerce`)。部分適用した構築子は、残りのフィールドを簡約した関数の型に
  `cast` する。メソッドの型に関連族を持つクラスの辞書もこの規則で `cast` が入る。

Haskell の値は Core ですべて箱型なので、この `cast` は箱型どうしで Core Lint を通る。簡約器は `cast` の入れ子をまとめ、
型の変わらない `cast` を消す。族を使わないプログラムの型検査と Core は変わらない (族があるときだけ単一化が簡約を試す)。

**GND**: メソッドの型がクラスの変数を型族の引数に渡すクラス (GHC ではクラスの変数の役割が nominal) の GND は、表現型のメソッドを
`cast` すると健全でない (`F Int` と `F N` は別の型になりうる) ので E0628 で拒む (GHC も拒む。03-type-system.md §7.2)。
関連族を持つクラスの GND も、関連族のインスタンスを導出しないので E0628 にする。

**この版の制限**: 単射性の注釈 (`TypeFamilyDependencies`) と単射性による改良、制約の種の族 (`:: Constraint`、FEAT-0158)、
GADT 構文のデータインスタンス、クラスの文脈 (スーパークラス) の `~`、片方が型変数でない与えられた等式、
等式の制約の推論 (保留した等式は一般化しない)。演算子の名前の族は §2.8 (FEAT-0142)。

### 2.8 DataKinds・PolyKinds・型演算子・ConstraintKinds (FEAT-0142)

**種**: 型検査器は種を型とは別の小さな言語で表す (`crates/achc-typeck/src/kinds.rs`):
`κ ::= Type | Constraint | κ -> κ | D κ̄ | k | ?m`。`D κ̄` は種として使うデータ型 (DataKinds: `Nat`・`[κ]`・`(κ, κ)`・
`Maybe κ`)、`k` は種の変数 (PolyKinds)、`?m` は推論中のメタ変数。`*` は `Type`。`LType` は種の検査では `Type` と同じに扱う
(線形の値の型の検査は従来どおり 03 §1)。種の中の型シノニムは展開する (`type Effect = (Type -> Type) -> Type -> Type` の
`[Effect]`)。`Type`・`Constraint`・`LType` は `Data.Kind` の名前 (種の位置では構文で決まる)。

**種の推論**: 全モジュールの型レベルの宣言 (データ型・newtype・型シノニム・クラス・型族・データ族) を、宣言が参照する型構築子・クラス・
昇格した構築子の型で依存グラフにし、強連結成分ごとに依存の順に推論する (GHC と同じ)。

- 引数の種は注釈 (`(a :: κ)`) があればそれ、なければメタ変数。結果の種はデータ型が `Type`、クラスが `Constraint`、open な族は
  注釈か `Type`、closed な族とシノニムは注釈かメタ変数。単独の種シグネチャ (`type T :: κ`、`StandaloneKindSignatures`) が
  あれば宣言の種として先に置く。データ型・クラスのほか、シノニムと族にも書ける。
- 構築子のフィールドは `Type`、文脈の制約は `Constraint`、メソッドの型は `Type`、シノニムの右辺は結果の種、closed 族の式は
  左辺を引数の種で、右辺を結果の種で検査する。関連族の引数のうちクラスの引数はクラスの種を持つ。GADT の構築子の結果は、宣言した型を
  引数の数どおりに適用したものなら、その引数を引数の種で検査する (形の誤りは従来どおり E0624)。
- 成分の推論の後、残ったメタ変数は成分のどれかのモジュールが `PolyKinds` なら種の変数に一般化し (`k0`、`k1`、…)、でなければ
  `Type` にする (Haskell 2010 と同じ)。注釈に書いた種の変数は一般化する。
- 表現の種 (Core の種) は推論した種を消去したもの: `Type`・昇格した種・種の変数・`Constraint` は `Type`、矢印はそのまま。
  前の、適用の引数の数から表現の種を推す方法 (FEAT-0143) は、宣言のない型の引数にだけ残る。
- GADT の構築子の間で引数の種が食い違うこと (`K1 :: K Maybe` と `K2 :: K Int`) は、前は専用の検査 (E0603) で報告していたが、
  種の推論の E0630 になった。

**種の検査**: ユーザーが書いた型 (型シグネチャ・式とパターンの型注釈・インスタンスの頭部と文脈・族のインスタンス・foreign の型)
の種を、宣言の種で検査する。型の変数は束縛 (`forall`・注釈) か最初の出現でメタ変数を得る。注釈の種の変数
(`forall k (a :: k).` の `k`) はその型の中で剛体。誤りは E0630 (`expected kind `κ1`, but `t` has kind `κ2``、型の位置に
型構築子があれば `expected a type, but …` と足りない引数の数、型でないものの適用は `… is applied to too many type arguments`)。
前は種の誤りが Core Lint の内部エラーになった (BUG-0057)。式の型の推論のメタ変数は種を持たない (具体化の種の正しさは、
宣言と型シグネチャの検査で保たれる)。`forall` の束縛のうち、種の注釈の中だけに現れる変数は種の変数で、型の量化から除く。

**昇格 (DataKinds)**: データ構築子は型としても使える。`'C` は常に構築子、`C` は同じ名前の型がなければ構築子 (GHC と同じ。
名前解決で決める)。昇格・型レベルのリストと組・データ型を種に使うことは、GHC と同じくそのモジュールに `DataKinds` が要る
(ないと E0001。同じ名前の型がない構築子の名前は E0201 で、DataKinds の案内を付ける)。型レベルのリスト `'[t1, …, tn]` (2 要素以上なら `'` を省ける)、組 `'(t1, …, tn)`、`t ': ts` (`:` の結合性
infixr 5)。昇格した構築子の種は構築子の型を種にしたもの: `'S :: Nat -> Nat`、`'Just :: forall k. k -> Maybe k`、
`'[] :: forall k. [k]`、`': :: forall k. k -> [k] -> [k]`、`'(,) :: forall k1 k2. k1 -> k2 -> (k1, k2)` (データ型の型変数が種の
変数になる)。

- 昇格しないもの: LType のデータ型とその構築子 (03 §1。線形の値は型の上で複製できない)、文脈・存在型の変数を持つ構築子、
  結果が引数を精密化する GADT の構築子、種が `Type` でない引数を持つデータ型の構築子 (種の中で種の変数を適用することになる)、
  フィールドの型が種にならない構築子 (関数型など)。使うと E0630 (注記で理由を示す)。
- 型検査器は昇格した構築子を `'M.C` という名前の型構築子で表す。単一化・型族の簡約・インスタンスの照合は構造的にそのまま働く。
  表示は `'Z`・`'S n`・`'[Int, Bool]`・`x ': xs`・`'(a, b)`。
- 網羅性の検査は、GADT の構築子の等式が列の型の変数を精密化した結果を他の列の型にも適用する (`vzip VNil VNil` で 2 列目が
  `Vec 'Z b` になり `VCons` が入らない。GHC と同じ)。

**Core**: 昇格した構築子とその適用は `Any` にする。表現の種が `Type` の位置 (データ型の引数・型の具体化) の型の引数は、表現の種が
矢印なら `Any` にする (`Proxy Maybe` は Core で `Proxy Any`、クラスを型の引数に書いた `Proxy Show` も同じ)。この写しは代入と
可換なので、具体化の前後で Core の型が一致する。種の変数を含む矢印の種 (`f :: k -> Type`) の引数を、表現の種が違う型
(`k := Type -> Type` の `App2 :: (Type -> Type) -> Type`) で具体化することは扱わない (Core に表す型がない。脱糖が E0624 を出す)。

**型演算子 (TypeOperators)**: 型の中の中置の演算子 (`a :+: b`、`` a `Either` b ``、`` a `p` b ``、`xs ++ ys`)、演算子の名前の
宣言 (`data a :+: b = …`、`type a ~> b = …`、`type family xs ++ ys`、`class a <: b`)、前置の形 (`(:+:)`)、
`ExplicitNamespaces` の `type` (`import M (type (++))`)。結合性の宣言は値と型で共通 (同じモジュールの同じ名前の両方に効く)。
宣言のない演算子は infixl 9、`->` はどの演算子より弱い。`~` は文脈の等式のまま。修飾なしの `*` は種の注釈の中では `Type` で、
型の演算子にはならない (`L.*` のような修飾した `*` は演算子)。`DataKinds` でも型演算子の構文を受け付ける (`':` のため)。
型の表示は中置の演算子を中置で示す。

**ConstraintKinds**: 種 `Constraint`、制約のシノニム (`type Stringy a = (Show a, Read a)`、`type Showish = Show`、
`(() :: Constraint)`)。制約のシノニムは文脈 (型シグネチャ・クラス・インスタンス・GADT の構築子) で展開する。組の制約と
`()` (空の制約)。クラスは種 `κ̄ -> Constraint` の型構築子として型の引数にも書ける (種の検査まで。Core では `Any`)。
制約の種の族 (`type family F a :: Constraint`) と制約の変数 (`c a =>`、`MkT :: a => T a`) は FEAT-0158。

**この版の制限**: 種の等式、種の中の型族、可視の種の適用 (`@k`)、種どうしの依存 (`TypeInType`: `Type :: Type` を越える使い方)、
種として使うデータ型の引数の数と種の検査、上の E0624、型レベルのリテラル (FEAT-0144)、制約の種の族と制約の変数 (FEAT-0158)。

### 2.9 型レベルの自然数と文字列 (GHC.TypeLits / GHC.TypeNats、FEAT-0144)

**構文と種**: 型の中の自然数のリテラル `0`・`42` (種 `Nat`。`Nat` は `Natural` のシノニム) と文字列のリテラル `"abc"` (種
`Symbol`)。GHC と同じく `DataKinds` が要る (ないと E0001)。型レベルの文字 (`'c'`、種 `Char`) は扱わない (制限)。
`NoStarIsType` (GHC と同じ) では型の中の修飾のない `*` が型演算子 (掛け算) になる (既定の `StarIsType` では種 `Type`)。
`TypeOperators` (か `DataKinds`) があるとき、型の等式 `~` も GHC 9.4 と同じく `infix 4` の型演算子で、`(x <=? y) ~ 'True` の
ように型の中に書ける。文脈の `n + 1 ~ m` は `~` で分けて `(n + 1) ~ m` と読む (`~` は型の演算子のどれよりも結合が弱い)。

**表現**: 型検査器はリテラルを、名前が数字 (自然数。先頭のゼロのない 10 進) か `"` (文字列。エスケープを正規化した
Haskell の文字列リテラル) で始まる型構築子で表す。同じ値は同じ名前になるので、単一化・族の照合・インスタンスの照合は
構造的にそのまま働く。値は任意の大きさ (`cirka-bigint`)。Core では昇格した構築子と同じく `Any`。

**モジュール** (cirka-base): `Numeric.Natural` (`Natural`: `Integer` の上の newtype。負になる演算は `Underflow` の
`ArithException`)、`GHC.TypeNats` (`Nat`・`KnownNat`・`natVal :: proxy n -> Natural`・`+ * ^ -`・`Div`・`Mod`・`Log2`・
`CmpNat`・`<=?`・`<=`・`SomeNat`・`someNatVal`・`sameNat`)、`GHC.TypeLits` (`GHC.TypeNats` の再輸出。ただし `natVal` は
`Integer` を返す。`Symbol`・`KnownSymbol`・`symbolVal`・`AppendSymbol`・`CmpSymbol`・`SomeSymbol`・`someSymbolVal`・
`sameSymbol`)、`Data.Type.Equality` (`:~:`)。

**組み込みの族**: 上の族はライブラリで等式のない closed 型族として宣言し (インスタンスは E0631)、型検査器が名前で見分けて
次の規則で簡約する。

1. 評価: 引数がすべてリテラルなら結果のリテラル (`a - b` は `a >= b`、`Div`・`Mod` は割る数が 0 でない、`Log2` は 0 でない
   ときだけ)。`CmpNat`・`CmpSymbol` は `'LT`・`'EQ`・`'GT`、`<=?` は `'True`・`'False`。
2. 単位元と零: `0 + x = x`、`x + 0 = x`、`1 * x = x`、`x * 1 = x`、`0 * x = 0`、`x * 0 = 0`、`x ^ 0 = 1`、`x ^ 1 = x`、
   `1 ^ x = 1`、`x - 0 = x`、`x - x = 0`、`CmpNat x x = 'EQ`、`x <=? x = 'True`、`0 <=? x = 'True`、
   `AppendSymbol "" x = x`、`AppendSymbol x "" = x`、`CmpSymbol x x = 'EQ` (GHC と同じ)。
3. 改善 (GHC と同じ): 結果がリテラルの等式から変数を決める。`x + 3 ~ 5` で `x ~ 2`、`x + y ~ 0` で両方 0、`x * 2 ~ 8` で
   `x ~ 4`、`x * y ~ 1` で両方 1、`x ^ 2 ~ 9` で `x ~ 3`、`2 ^ y ~ 8` で `y ~ 3`、`x - 2 ~ 3` で `x ~ 5`、
   `AppendSymbol "ab" y ~ "abc"` で `y ~ "c"`、`AppendSymbol x y ~ ""` で両方 `""`、`CmpNat x y ~ 'EQ` と `CmpSymbol x y ~ 'EQ`
   で `x ~ y`、`(x <=? 0) ~ 'True` で `x ~ 0`。解がないもの (`x + 5 ~ 3`) は型の誤り。
4. 正規化 (GHC にはない。ghc-typelits-natnormalise に当たる): `+`・`*`・リテラルの指数の `^` とリテラルからなる種 `Nat` の
   型は、自然数の係数の単項式の和の標準形で比べる。`(k + m) + 1` と `(k + 1) + m` は等しい。両辺から共通の項を消したあと、
   - 両辺とも空なら成り立つ。
   - 一方がメタ変数 1 つ (係数 1) で他方に現れなければ、それを解く。GADT の精密化の中の剛な変数も同じく精密化する。
   - 定数どうしが違う、または一方が 0 で他方に正の定数があるなら成り立たない (型の誤り。網羅性の検査ではその構築子が
     入らない)。
   - ほかは保留し、メタ変数が解けるたびに試し直す。最後まで決まらなければ型の誤り。
   `-`・`Div`・`Mod`・`Log2`・`^` (指数がリテラルでない) の簡約できない適用は標準形の中で 1 つの原子として扱う (原子の引数も
   標準形にするので、`Div (1 + n) 2` と `Div (n + 1) 2` は同じ原子)。`a - b` は、`b` の項がすべて `a` に (係数が以下で)
   あるとき項ごとの差に簡約する (`(n + 3) - 1 = n + 2`)。
   ℕ で成り立つ等式だけを足すので健全で、GHC が受け付けるプログラムの意味は変わらない (GHC が拒む `Vect` の `append` も通る)。
   - **与えられた等式** (GADT のパターン): 共通の項を消したあと、一方が剛な変数 1 つなら精密化する (`VCons` の `n + 1 ~ k + 1`
     で `k := n`、`n + 2 ~ k + 1` で `k := n + 1`)。成り立たないもの (`0 ~ n + 1`) は、その選択肢が決して照合しないことを示す
     (W0623、到達できない選択肢)。ほかの算術の等式からは何も得ない。
   - **網羅性の検査**: 構築子の添字と列の型の照合でも同じ判定を使い、成り立たない構築子を除く (`Vect (n + 1) a` の `VNil`)。
     構築子の存在型の変数 1 つと列の型の一部の等式 (`k + 1` と `n + 2`) は、その変数を決める (`k := n + 1`)。
   - 解く順は、メタ変数 1 つの側の束縛、改善 (`-`・積・冪・零・`AppendSymbol`・比較)、保留。改善で部分の等式を足したあとは、元の
     等式が成り立つか成り立たないかだけを見て、決まらなければ保留する。
   - メッセージ: 成り立たない算術の等式には、その標準形を注記する (`` `(n + 1) + m` is `(m + n) + 1` in normal form ``)。

**KnownNat / KnownSymbol**: 組み込みのインスタンスで解く。`KnownNat L` (`L` はリテラル) の辞書は値 `L` を持つ
(`SNat L` は `Natural` の newtype。値は `i64` に収まれば整数のリテラル、越えれば 10 進の数字の列から作る)。`KnownNat p`
(`p` は `+`・`*`・リテラルの指数の `^` からなる多項式で、原子がすべて `KnownNat` の解ける型) は原子の辞書の値から実行時に
計算する (GHC では ghc-typelits-knownnat に当たる。`GHC.TypeNats` の非公開の `natPlus`・`natTimes`・`natPower` を使う)。
`-`・`Div`・`Mod`・`Log2` の適用の `KnownNat` は解かない (E0608 で、解ける形を注記する)。利用者のインスタンスは E0631
(GHC と同じく書けない)。値から辞書を作る `withKnownNat :: SNat n -> (KnownNat n => r) -> r`・`withKnownSymbol` と、
`sameNat`・`sameSymbol` が値を比べて示した等式 `unsafeNatEq`・`unsafeSymbolEq :: a :~: b` (モジュールの外に出さない) は、
ライブラリの型シグネチャに型検査器が本体を与える組み込みの定義 (`\s k -> k (KnownNat$Dict s)` と、`Refl` を `a :~: b` に
`cast` したもの)。`someNatVal`・`someSymbolVal` はそれらの上にライブラリで書く。`SNat` と `SSymbol` の構築子は出さないので、
利用者が値と合わない辞書や等式を作ることはできない。

**導出**: `deriving` は、種が `Type` でない型の引数 (`newtype Zn (n :: Nat) = Zn Integer` の `n`) に文脈の制約を付けない
(フィールドから推論する文脈だけになる。前は `Eq n` を付けて種の誤り E0630 になった)。

**この版の制限**: 型レベルの文字 (`KnownChar`・`ConsSymbol`・`UnconsSymbol`・`CharToNat`・`NatToChar`)、`TypeError` と
`ErrorMessage`、`Data.Type.Ord` の `OrdCond`・`Compare`、多項式でない `KnownNat` (`n - 1` など)、与えられた等式のうち
変数と型の形でない算術の等式 (`n + m ~ 5`) を使った推論。

## 3. H6: 依存型と検証

### 3.1 依存型 (Dependent Haskell の方向に沿う最小限)

GHC の Dependent Haskell 関連の提案に沿い、CirkaLang の QTT で得た知見 (0 = 消去、1 = 線形、ω = 共有) を当てはめる。

```haskell
{-# LANGUAGE CirkaDependent #-}

-- 必須の型引数 (GHC の RequiredTypeArguments と同じ)
sizeOf :: forall a -> Storable a => Int

-- 依存量化: n は型にも値にも現れる。実行時には n の値 (シングルトン) が渡される
replicate :: foreach (n :: Nat) -> a -> Vect n a

-- 消去される量化 (従来の forall と同じ。多重度 0)
vlength :: forall n a. Vect n a -> Proxy n
```

- `foreach` (関連する依存量化) は、型検査後に **シングルトンの受け渡しへ elaborate** する (singletons ライブラリの手法を自動化)。
  `Cirka.Singletons` に `SNat`、`SBool`、`SList` などと、データ型からシングルトンを導出する `deriving Sing` を用意する。
- 型レベルで使う関数は型族として書く (H5)。値レベルの関数を型族へ自動昇格する仕組み (singletons の `promote`) は、CirkaLang の評価を見て判断する。
- 多重度は既存の `%0` / `%1` / `ω` をそのまま使い、`foreach` の引数に多重度を付けられる (`foreach (n :: Nat) %1 ->`)。

### 3.2 検証

13-verification.md で CirkaLang 向けに設計したものを、Haskell の流儀で提供する。

| 機能 | aCHC での形 |
|------|-------------|
| 洗練型 | Liquid Haskell 互換の `{-@ ... @-}` 注釈 (`.hs` でも書ける。TypeScript の `--checkJs` に相当) と、`.chs` のネイティブ構文 `{v : τ \| p}` / `(x : τ) ->` (`CirkaRefinement`) |
| 契約 | `.chs` の `requires` / `ensures` / `invariant` (`CirkaContracts`)、`--contracts=off\|check\|verify` |
| 全域性・終了性 | `{-@ total f @-}`、尺度 `/ [n]`。証明に使う関数は全域必須 |
| 証明 | Liquid Haskell の reflection 方式 (`reflect`、等式推論の関数) と、H6 の依存型による証明 |
| 検査除去 | 証明済みの事実で境界検査などを除去 (共通基盤、ADR-019) |

- 検証は型検査が通った Core 上の独立パス (Liquid Haskell と同じ) で、`cirka-smt` を使う。
- **遅延評価への配慮**: 洗練型の健全性には束縛の評価が停止することが必要。正格な束縛・`LType` の値・全域性検査を通った関数の結果だけを仮定に使う (Liquid Haskell と同じ扱い)。

## 4. H7: 効果・能力・セッション型

### 4.1 ケイパビリティ

`Cirka.Capability` (能力トークン) と、`{-# CIRKA capability-safe #-}` モジュールでの生の IO の禁止。CirkaLang v0.0.7 の設計に合わせる。

### 4.2 効果システム

Haskell 互換を保つため、効果は **モナド `Eff es a`** として提供する (effectful / polysemy の流儀)。関数の型の形は変わらないので `.hs` とも共存できる。

```haskell
{-# LANGUAGE CirkaEffects #-}

data State s :: Effect where
  Get :: State s m s
  Put :: s -> State s m ()

counter :: (State Int :> es, Console :> es) => Eff es ()
counter = do
  n <- send Get
  send (Put (n + 1))
  send (Print (show n))

main :: IO ()
main = runEff . runConsole . evalState 0 $ counter
```

- 効果の列 `es :: [Effect]` は DataKinds の型レベルリスト (H5)。所属制約 `e :> es` は **組み込みのソルバ** で解き、重複インスタンスに頼らない。
- ハンドラは **evidence passing** でコンパイルする。CirkaLang v0.0.7 (FEAT-0261) で実装する共通 Core 上の変換を再利用し、
  末尾再開形のハンドラ (State・Reader・Writer の多く) は通常の関数呼び出しと同じコストにする。
- 線形な資源と効果の相互作用 (ハンドラが継続を複数回呼ぶ場合の線形値) は CirkaLang の評価結果に従って制限する (継続の多重呼び出しを ω の効果に限定する等)。

### 4.3 セッション型

`Cirka.Session` (線形チャネル + GADTs + DataKinds)。aCHC の並行性 (`forkIO` / `MVar`、共通基盤 FEAT-0045 の上: FEAT-0163) を前提にする。

## 5. 引き続き対象外

- Hackage パッケージの移植と GHC testsuite の合格率目標 (計測は行う)
- Template Haskell、GHCi、非同期例外
- GHC の全拡張の網羅 (CirkaLang の検証に対応するもの、および差分テストに必要なものに限る)
