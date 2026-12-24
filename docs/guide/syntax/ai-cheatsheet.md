# 早見表 (AI エージェントと利用者向け)

[目次 (README)](../README.md) | 前: [legacy-vs-v2.md](legacy-vs-v2.md) | 次: [../achc/01-hs-and-chs.md](../achc/01-hs-and-chs.md)

v2 の構文 (v0.1.0) の 1 ページの早見表です。詳しくは、各行の章を見てください。コードを書くときの約束は、次の 8 つです。

1. 関数の呼び出しは**並置**: `f x y` (`f(x, y)` は誤り)。
2. ブロックで終わらない宣言と項目は `;` で終える (`fn … { … }`・`data … { … }` などブロックで終わる宣言には付けない)。宣言のブロック (`data`・`trait`・`impl`・`effect`・`extern`・`tests`) の最後の項目の `;` だけは省ける。トップレベルの `;` は省けない。
3. ブロック `{ let x = e; e }` は**純粋**。動作の並びは `do { a; b }`。
4. `if (c) { a } else { b }`: 括弧と `else` は必須。
5. 型の中の小文字の名前は**宣言する**: `[implicit a : Type]`。
6. 制約は角括弧の中に: `[Show a]`。`=>` で書かない。
7. 本体のある `fn` の仮引数は、すべて `名前 : 型` (使わないものは `_ : A`)。ただし `impl` のメソッドは名前だけを書く (`fn show(b) { … }`。型を書くと `E1005`)。
8. 字下げ・タブに意味はない (タブは書けない)。コメントは `--` だけ。

## 骨格

```text
module Main;
import Data.Array as A;

data Shape { Circle Int; Rect Int Int; }

trait Describe(a : Type) { fn describe(a) -> String; }
impl Describe Shape {
  fn describe(s) { match s { Circle _ => "circle"; Rect _ _ => "rect"; } }
}

fn area(s : Shape) -> Int { match s { Circle r => 3 * r * r; Rect w h => w * h; } }

fn main() -> IO () do {
  printInt (area (Circle 2));
  putStrLn (describe (Rect 1 1))
}
```

動く完全な例は、[../book/02-data-and-traits.md](../book/02-data-and-traits.md) にあります。

## 宣言

| やりたいこと | 書き方 | 章 |
|--------------|--------|----|
| 関数 | `fn f(x : A, y : B) -> R { e }` | [01](../book/01-basics.md) |
| 型変数・制約つきの関数 | `fn f[implicit a : Type, Show a](x : a) -> String { e }` | [02](../book/02-data-and-traits.md) |
| データ型 | `data T(a : Type) { C a; D; }` | [02](../book/02-data-and-traits.md) |
| 型の形のデータ型 | `data Vect -> (erased n : Nat) -> (a : Type) -> Type { VNil : [implicit a : Type] -> Vect Z a; }` (構築子を `C : 型;` と書く) | [04](../book/04-dependent-types-and-proofs.md) |
| 導出 | `data T deriving (Eq, Ord, Show) { … }` | [02](../book/02-data-and-traits.md) |
| トレイト | `trait Ord[Eq a](a : Type) { fn lt(a, a) -> Bool; }` | [02](../book/02-data-and-traits.md) |
| インスタンス | `impl[implicit a : Type, Show a] Show (Box a) { fn show(b) { … } }` | [02](../book/02-data-and-traits.md) |
| 非公開 | `private fn …` | [01](../book/01-basics.md) |
| 全域・部分 | `total fn …`・`partial fn …`・`covering fn …` | [04](../book/04-dependent-types-and-proofs.md) |
| 演算子の優先順位 | `infixl 6 <+>;` | [01](../book/01-basics.md) |
| テスト | `test "name" { … }`・`tests { … }` | [07](../book/07-testing-and-debugging.md) |
| C の関数 | `extern "C" link "m" { fn f(A) -> R; }` | [06](../book/06-ffi-and-interop.md) |
| 効果 | `effect E { fn op(by : Int) -> (); }` | [05](../book/05-effects-caps-sessions.md) |

## 式

| やりたいこと | 書き方 |
|--------------|--------|
| 場合分け | `match e { P => a; Q => b; }` (網羅する) |
| 変数の組の照合 | `match (x, y) { (P, Q) => a; _ => b; }` |
| 局所の束縛 | `{ let x = a; let y = b; e }` |
| ラムダ | `\x, y => e`・`\(x : Int) => e` |
| リスト・組 | `[1, 2, 3]`・`x :: xs`・`(a, b)` |
| 型注釈 | `(e : T)` |
| 動作 | `do { x <- act; let y = e; act2; pure y }` |
| 失敗で早期に戻る | `x <- act?;` (`IO` の `do` の中で、ブロックの結果が `Result` のとき。`Err` で戻る。誤りは `E1260`) |
| ホール | `?name` (目標の型を診断で見る) |
| 修飾名 | `A.size arr`・`import Data.Array as A;` |

## 多重度・所有権

| 書き方 | 意味 | 章 |
|--------|------|----|
| `erased x : A` (`[implicit a : K]`) | 多重度 0。実行時に存在しない | [03](../book/03-ownership-and-borrowing.md) |
| `lin x : A` | 多くて 1 回使う | [03](../book/03-ownership-and-borrowing.md) |
| `many x : A` (何も書かないときの既定。ただし型が `Type` などの宇宙なら `erased` と同じ 0) | 値なら何回でも使える | [03](../book/03-ownership-and-borrowing.md) |
| `Unique a` / `freeze u` / `unique x` | 一意な値 (その場更新)・共有できる値に戻す・一意にする | [03](../book/03-ownership-and-borrowing.md) |
| `data B -> LType { … }` | 線形な型 | [03](../book/03-ownership-and-borrowing.md) |
| `borrow x as a in r do { … }` | 借用 (結果は `(所有者, 結果)`) | [03](../book/03-ownership-and-borrowing.md) |
| `borrowIO f as h do { … }` | `IO` の中の借用 | [03](../book/03-ownership-and-borrowing.md) |
| `impl Drop T { fn drop(x) { … } }` / `Release` | 後始末 | [03](../book/03-ownership-and-borrowing.md) |
| `withRegion (\r, reg => …)` | リージョン | [03](../book/03-ownership-and-borrowing.md) |

## 証明・契約

| 書き方 | 意味 |
|--------|------|
| `refined(x : Int \| x > 0)` | 洗練型 (仮引数・結果・フィールドに書く) |
| `fn f(…) -> R requires (p) ensures (r => q) decreasing (m) { … }` | 事前条件・事後条件・尺度 |
| `MkT : (a : Int) -> T invariant (p);` | データ型の不変条件 |
| `a === b` / `Refl` / `sym` / `cong f p` | 命題の等式と、その証明 |
| `rewrite p { e }` | 型の中の `a` を `b` に書き換える (`p : a === b`) |
| `erased prf : So (cond)` / `Oh` | `Bool` の条件の証拠 |
| `total fn …` | 網羅的・停止・`panic` しない |

示された義務の証明は消去されるので、実行時の費用はかかりません (示せず実行時に検査する義務だけが費用になります。[../book/04-dependent-types-and-proofs.md](../book/04-dependent-types-and-proofs.md))。

## 能力・効果・セッション

| 書き方 | 意味 |
|--------|------|
| `fn main(fs : Cap FileSystem, erased clk : Cap Clock) -> IO () do { … }` | 能力は `main` が受け取る |
| `fn f[implicit es : List Type, Has E es](x : A) -> Eff es a` | 効果 `E` を使う計算 |
| `handleWith (\cx => MkE (\n => runIn cx …)) m` | ハンドラ (`handle (MkE …) m`) |
| `runEff (runState 0 m)` | 効果を処理して `IO` で実行する |
| `S.Channel session` / `S.send` / `S.recv` | セッション型の通信路 |

## コマンド

| コマンド | 内容 |
|----------|------|
| `cirka run f.cirka [-- args]` | 実行 |
| `cirka check f.cirka` | 検査 (型・所有権・全域性・証明) |
| `cirka test f.cirka [--filter=S]` | `test` の実行 |
| `cirka run --interp[=fast\|safe] f.cirka` | ビルドなしで実行 (`safe` は解放後の使用・リークを調べる)。`test` にも付く。`--watch` で保存のたびにやり直す |
| `cirka repl [f.cirka]` | 対話的な REPL (`:type`・`:check`・`:load`・`:reload`・`:stats`・`:help`・`:quit`、`:{ … :}` で複数行) |
| `cirka fmt [--check] [--to-v2] f.cirka` | 整形・legacy から v2 への変換 |
| `cirka lint [--fix] f.cirka` | 警告 |
| `cirka build f.cirka -o out` | 実行ファイル |
| `--error-format=json` | 診断を JSON の行で (修正案つき) |
| `--contracts=verify\|check\|off` | 契約の扱い |
| `achc run Main.hs` | aCHC で Haskell を実行 |
| `achc run --interp Main.hs`・`achc repl` | aCHC のビルドなしの実行・REPL |

## 診断のコードの早見表

| コード | 意味 | 直し方 |
|--------|------|--------|
| `E1101` | 見つからない名前 (宣言のない型変数を含む) | `[implicit a : Type]` で宣言する、`import` する |
| `E1200` | 型の不一致 | 型・引数の数・括弧の呼び出し `f(x, y)` (組への適用。`f x y` と書く) を見直す |
| `E1230` | `match` が網羅的でない | 欠けた場合を書く |
| `E1253` | トレイトのインスタンスがない | `impl` を書く、`deriving` する |
| `E0301` | 線形な型を `many` で束縛した | `lin` にする |
| `E0302` | 線形な値を使っていない | 使う、`Drop` / `Release` を実装する |
| `E0303` | 線形な値を 2 回使った | 使い方を 1 回にする |
| `E0304` | 消去された値を実行時に使った | `many` にする、実行時の値を渡す |
| `E0305` | 線形な値を何回も使われうる値が捕らえた | 線形な値の使い方を見直す |
| `E0501` | 洗練・事前条件を示せない (反例つき) | 条件を `if` で調べる、`requires` を付ける、引数を直す |
| `E0502` | 停止を示せない | `decreasing (m)` を書く |
| `E0504`・`E0506` | `total` / 証明が全域でない | 再帰・`partial` を直す |
| `E1011` | 構文のモードが違うファイル | `--syntax=` か `cirka.toml` の `syntax` を直す |
| `E1262` | 効果が処理されていない | ハンドラを付ける、行に加える |

---

[目次 (README)](../README.md) | 前: [legacy-vs-v2.md](legacy-vs-v2.md) | 次: [../achc/01-hs-and-chs.md](../achc/01-hs-and-chs.md)
