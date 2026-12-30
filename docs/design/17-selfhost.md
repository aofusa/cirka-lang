# 17. セルフホストコンパイラ (Phase 3A)

> **注 (2026-12-28)**: この文書の「v2 の部分集合だけを受け付ける」方針 (§1、ADR-293 とそれに続く ADR) は、Phase 7 (FEAT-0349、[11-roadmap.md](11-roadmap.md) §5.4、ADR-409) で改める。
> Phase 7 のセルフホストは、`cirka` の全コマンドと言語の全体 (トレイト・依存型・証明・線形性・効果・FFI・最適化・クロスビルド) を受け付け、`lib/cirkalang` をそのまま読み、Rust のコードをすべて置き換える。
> 部分集合の方針・`selfhost/lib` (ADR-294)・「Stage 0 を置き換えない」という方針は、Phase 7 の 7A-1 で改める。それまでは、この文書が今の状態を述べている。
> Phase 7 は 4 つの段 (7A・7B-1・7B-2・7C) に分かれ、7A の小段階は 7A-1〜7A-8 である。段と順番は [24-selfhost-evolution.md](24-selfhost-evolution.md) (ADR-418〜420)。

Phase 3A (FEAT-0314〜0318) で、CirkaLang の v2 構文 (v0.1.0) で書くコンパイラ `selfhost/` を作り、自分自身をコンパイルできるようにする。
Rust のコンパイラ `cirka` を **Stage 0** と呼ぶ。Stage 0 が `selfhost/` をビルドしたものが **Stage 1**、Stage 1 がビルドしたものが **Stage 2**、Stage 2 がビルドしたものが **Stage 3** である。

到達点は次の 2 つ。

1. **固定点。** Stage 1・Stage 2・Stage 3 が `selfhost/` から出力する LLVM IR がバイト単位で一致する。
2. **同じ意味。** 共通のテスト (§10.1) の各プログラムで、Stage 0 と Stage 1 の標準出力と終了コードが一致し、リークが 0 である。

セルフホストは Stage 0 を置き換えない。v2 の部分集合だけを受け付け、検証 (依存型・洗練型・全域性) はしない。
目的は、言語とライブラリと共通基盤 (ランタイム・MIR の形式) を、大きな実用のプログラムで試すことである。

設計判断は [00-overview.md](00-overview.md) の ADR-293〜ADR-299、ADR-313・ADR-314、ADR-323〜ADR-326、ADR-329〜ADR-340、ADR-342〜ADR-344 と ADR-347・ADR-348。

## 1. 受け付ける言語 (ADR-293)

### 1.1 方針

セルフホストが受け付けるのは v2 の **部分集合** で、セルフホスト自身もその中で書く。部分集合の各プログラムは v2 のプログラムでもあり、Stage 0 で同じ意味を持つ。
部分集合の外の形は、セルフホストでは位置付きの誤り (「not supported by the selfhost compiler」) になる。

部分集合は、コンパイラを書くのに要る最小のものにする。次の 3 つを外すのが要点である。

- **トレイト。** 推論とインスタンスの解決が型検査の大部分になる。代わりに、比較の演算子だけを基本の型で多重定義する (§1.4)。
- **依存型・洗練型・全域性・契約。** 型は Hindley-Milner の範囲にし、型の注釈は `Type` の種だけにする。
- **多重度 `lin`・`many` と一意性。** 所有権は Perceus (§6) が参照数で扱う。利用者の書く線形性はない。

### 1.2 文法 (spec-v0.1.0.md §3 の部分集合)

```ebnf
module      = [ "module" ModName ";" ] { import } { decl } ;
import      = "import" ModName [ "as" ModName ] [ "(" [ importName { "," importName } ] ")" ] ";" ;
importName  = LName | UName | "(" Op ")" ;

decl        = [ "private" ] declBody ;
declBody    = fnDecl | dataDecl
            | ( "infix" | "infixl" | "infixr" ) Int fixOp { "," fixOp } ";"
            | libDecl ;                          (* §2 のライブラリのモジュールだけ *)
libDecl     = "prim" ( LName | UName | "(" Op ")" ) ":" expr ";"
            | "extern" "\"cirka\"" "{" { "fn" LName "(" [ expr { "," expr } ] ")" "->" expr ";" } "}" ;

fnDecl      = "fn" fnName [ "[" [ tbind { "," tbind } ] "]" ] "(" [ param { "," param } ] ")" "->" expr body ;
fnName      = LName | "(" Op ")" ;
tbind       = "implicit" LName ":" "Type" ;
param       = [ "erased" ] binder ":" expr ;
binder      = LName | "_" ;

dataDecl    = "data" UName [ "(" [ LName { "," LName } ] ")" ] "{" { con } "}" ;
con         = conName { atom } ";" ;
conName     = UName | "(" ConOp ")" ;

expr        = lambda | forall | arrow ;          (* 型も式の形で書く *)
forall      = "[" tbind { "," tbind } "]" "->" expr ;   (* `prim` の型の頭だけ (§2) *)
lambda      = "\" lamBinder { "," lamBinder } "=>" expr ;
lamBinder   = binder | "(" binder ":" expr ")" ;
arrow       = opExpr [ "->" expr ] ;
opExpr      = [ "-" ] operand { BinOp operand } ;
operand     = app | closed | lambda ;
closed      = block | doBlock
            | "if" "(" expr ")" body { "else" "if" "(" expr ")" body } "else" body
            | "match" opExpr "{" [ alt { ";" alt } [ ";" ] ] "}" ;
alt         = pat "=>" expr ;
body        = block | doBlock ;
block       = "{" { "let" LName [ ":" expr ] "=" expr ";" } expr [ ";" ] "}" ;
doBlock     = "do" "{" stmt { ";" stmt } [ ";" ] "}" ;
stmt        = LName "<-" expr | "let" LName [ ":" expr ] "=" expr | expr ;
app         = atom { atom } ;
atom        = QName | literal | "_" | "Type"
            | "(" ")" | "(" expr ")" | "(" expr ":" expr ")" | "(" expr "," expr { "," expr } ")"
            | "(" Op ")" | "(" BinOp opExpr ")" | "(" expr BinOp ")"
            | "[" [ expr { "," expr } ] "]" ;
literal     = Int | Char | String ;
BinOp       = Op | "`" QName "`" ;
fixOp       = Op | "`" LName "`" ;

pat         = conPat { ConOp conPat } ;
conPat      = QUName { apat } | apat ;
apat        = LName | "_" | QUName | literal | "-" Int
            | "(" ")" | "(" pat ")" | "(" pat "," pat { "," pat } ")"
            | "[" [ pat { "," pat } ] "]" ;
```

ソースの `test "名前" … { … }` と `tests { … }` は、中を見ずに読み飛ばす (ADR-313)。`cirka build` も構文解析の直後に捨てるので、セルフホストのソースに単体テストを置ける。

字句 (spec §2) は全体を読む (浮動小数のリテラル・ホール・`===` もトークンにする)。部分集合の外の形は構文解析か名前解決で報告する。

### 1.3 型

| 入れるもの | 内容 |
|------------|------|
| 基本の型 | `Int` (64 ビット、桁あふれは折り返す)・`Char`・`String`・`Bool`・`()` |
| データ型 | `data T(a, b) { C a (List b); D; }` (フィールドの形だけ)。再帰と型の仮引数を持てる |
| 組 | 2 個と 3 個の組 `(a, b)`・`(a, b, c)` |
| 関数の型 | `a -> b`。部分適用と、関数を値として渡すこと |
| 多相 | トップレベルの `fn` の `[implicit a : Type, …]` (ランク 1)。局所の束縛は単相 |
| `IO a` | `do` のブロックと、§2 のライブラリの入出力の関数 |
| 能力 | `Cap k` (`k` は `Capability` の構築子)。値は実行時に `()` で表す。`erased` の仮引数なら消す (§4.1、ADR-342) |

外すもの: トレイト・`impl`・`deriving`・効果・依存型 (型の中の値は `Cap` の構築子だけ)・`refined`・`===`・`requires`/`ensures`/`decreasing`/`invariant`・
`total`/`partial`/`covering`/`trusted`・`lin`/`many`・`Unique`/`LType`/`IO1`・`borrow`・ホール・`rewrite`/`with`・`do` の `?` と `p <- e | q => h`・
`extern "C"`・`Float`/`UInt`・`struct`/`union`/`enum`・型の形の構築子 `C : A -> T`・`private` の構築子・高階の種 (`Type -> Type`)。

規則:

- 本体のある `fn` は、v2 と同じくすべての仮引数と結果に型を書く。局所の推論は単一化で行う (注釈のないラムダ・`let`)。
- 整数のリテラルは `Int` だけ。範囲は `0`〜`9223372036854775807` (大きいリテラルは誤り)。
- 前置の `-` は演算子の列の先頭にだけ書け、Stage 0 と同じく優先順位 6 の `negate` (`Int`) になる (`-a * b` は `-(a * b)`、`-a + b` は `(-a) + b`)。
  `(- e)` は符号反転で、右の切断ではない。列の途中の負の数は括弧で囲む (`x == (-1)`)。
- `match` は網羅的でなければならない。Stage 0 は網羅的でない `match` を E1230 で拒むので、セルフホストもパターンの照合を翻訳するときに
  覆われない場合を調べて誤りにする (FEAT-0316。§5)。
- **トップレベルの名前は、本物の `Prelude` の名前と重ならない。** Stage 0 は利用者の定義と Prelude の名前の重なりを、使う所で曖昧
  (E1102) にしうる (`cirkalang-resolve` の Prelude の扱い)。セルフホストは本物の Prelude の公開の名前の一覧
  (`selfhost/lib/Prelude.names`、1 行に 1 つ) を持ち、それと同じ名前のトップレベルの定義を誤りにする。Stage 0 より厳しいが安全である。
  一覧が `lib/cirkalang/core/Prelude.cirka` とずれたら落ちるテストを置く (名前解決と同じ単位、Rust のテストで `parse_v2` の結果と比べる)。
- `if` の条件と `&&`・`||` は `Bool`。`&&`・`||` は Stage 0 と同じく、2 つの引数に適用したときは `if` として扱い
  (`a && b` は `if (a) { b } else { False }`、`a || b` は `if (a) { True } else { b }`)、2 つ目の引数は値を決めるときだけ評価する。
  関数の値として使うときは Prelude のふつうの関数である。
- `do` は `IO` だけ。`pure`・`>>=`・`>>` も `IO` だけの関数である。
- 型変数はすべて `[implicit a : Type]` で宣言する (v2 の規則のまま)。型の注釈の中の `_` は書けない。
- `erased` の仮引数は型検査の後に消す。実行時の位置 (消去されない引数・構築子のフィールド・結果) には使えない。
  使えるのは、`erased` の仮引数を持つ大域の関数の、その仮引数に当たる引数の中だけである (ADR-325)。

型検査 (FEAT-0315、`Types.cirka`・`Typecheck.cirka`) で決めた規則:

- **検査の順。** すべてのモジュールの型と構築子を先に集め、次にすべての関数・`prim`・`extern "cirka"` の型を作り、最後に本体を
  依存の順に検査する (ライブラリの本体も検査する)。本体は署名の型に対して双方向に検査し、局所の型は単一化で推論する。
  大域の名前を使うたびに `[implicit a : Type]` を新しいメタ変数で置き換える。
- **型の注釈。** `()` は `Unit` と同じ型。組は 2 個と 3 個だけ。型の構築子の引数の数は宣言と同じでなければならない (`List` だけは誤り)。
  型変数を引数に適用できない (高階の種はない)。`Cap` の引数は `Capability` の構築子 1 つ。`prim T : Type -> Type` の形の `prim` は型の宣言である。
- **局所の名前と型変数。** 仮引数・`let`・ラムダの束縛子・パターンの変数は、同じ名前の型変数を、その後ろの型の注釈から隠す
  (Stage 0 と同じく、その名前は値を指す)。`fn f[implicit a : Type](a : Int, y : a) -> a` の `y : a` は「`a` is not a type」。
- **`main`。** プログラムのモジュール (入口) が `main` を定義すれば、その型は `Cap k1 -> … -> Cap kn -> IO ()` (n ≥ 0) で、型変数を
  持たない (Stage 0 の E1200 と同じ。「`main` must have type `IO ()`, after the capabilities it receives」と ``  note: its type is `T` ``)。
  `main` のないモジュールは `check` では誤りにしない (Stage 0 の `cirka check` と同じ)。プログラムを作るコマンド (`build`・`run`・
  `emit-mir`・`emit-ll`) は、Stage 0 の E1107 と同じく `main` のないことを誤りにする (``module `M` has no `main` ``、`Typecheck.requireMain`)。
- **トップレベルの定義の終わり** (ADR-323)。本体を検査し終えた後で、(1) 比較の演算子を使う所ごとに引数の型が `Int`・`Char`・`String` の
  どれかでなければならない (型変数・メタ変数・ほかの型は「cannot compare values of type …」)。(2) 解けないメタ変数が残れば誤り
  (既定の型は入れない。Stage 0 の E1210 と同じ範囲)。位置はそのメタ変数を作った所 (大域の名前の使用・注釈のないラムダの束縛子・
  リストのリテラル・`do` の文) で、作った順に最初のものを報告する。
- **`erased` の仮引数の使用。** 実行時の位置 (式の値・消えない仮引数への引数・構築子のフィールド・結果) に使うと
  「the erased parameter `x` is used at run time」。降ろす段はその変数を作らないので、どの経路でも参照してはならない。
- **関数の適用。** `erased` の仮引数を持つ大域の関数は、最後の `erased` の仮引数までの引数を必ず直接与える (関数の値として渡せない。
  Stage 0 より厳しい)。だから降ろす段は、適用の頭の名前だけを見て消す引数を決められる (ADR-325)。
- **`do`。** 型は `IO r` でなければならない (「a `do` block must have an `IO` type」)。途中の文 `e` と `x <- e` の `e` は `IO a`、
  最後の文は式で `IO r`。
- **パターン。** 構築子のパターンの引数の数は構築子のフィールドの数と同じ。1 つのパターンで同じ変数を 2 回束縛できない。
  網羅性は FEAT-0316 が調べる。
- **診断。** 型の食い違いは `path:line:col: error: type mismatch` と ``  note: expected `T`, found `U` `` の 2 行 (`if` の条件は
  「the condition of `if` must be a `Bool`」)。メタ変数は `?a`・`?b`… と、その診断の中で現れた順に名前を付ける (§8.1)。

### 1.4 比較の演算子

トレイトの代わりに、`==`・`/=`・`<`・`<=`・`>`・`>=` だけを基本の型で多重定義する。セルフホストのライブラリでは
`prim (==) : [implicit a : Type] -> a -> a -> Bool;` のように宣言し、型検査は使う所ごとに型の引数が `Int`・`Char`・`String` のどれかに決まることを求める
(決まらなければ「cannot compare values of type …」)。降ろす段は型で関数を選ぶ。

| 演算子 | `Int` | `Char` | `String` |
|--------|-------|--------|----------|
| `==` `/=` | `primEqInt` | `ord` で `Int` に | `primStrEq` |
| `<` `<=` `>` `>=` | `primLtInt`・`primLeInt` | `ord` で `Int` に | バイトの辞書順 (Prelude の `compare` と同じ) |

`Bool` やデータ型の比較は `match` で書く。Stage 0 では同じ式が `Eq`・`Ord` のインスタンスに解決され、同じ値になる。

### 1.5 Stage 0 の制限に合わせた書き方

Stage 0 は長い式の推敲と Core への変換が超線形で (BUG-0069・BUG-0071・BUG-0129)、入れ子は 256 段まで (E1010) である。セルフホストのソースは次を守る。

- 関数と式を短くする。演算子の列は 8 個程度まで、`else if` の連なりは 8 段程度まで、リストのリテラルは 16 要素程度まで。
- 予約語の表のような長い表は、先頭の文字などで分けた小さな関数か `match` にする。
- ループは末尾再帰で書く (Stage 0 も自分も末尾呼び出しをジャンプにする)。
- 文字列を入力の長さだけ繰り返し連結しない。部分はリストに逆順に集め、最後に `Data.String.concat` で 1 回つなぐ。

## 2. ライブラリの境界 (ADR-294)

Stage 0 は常に本物の `Prelude` を読み、本物のライブラリ (`lib/cirkalang`) はトレイトと依存型を使う。セルフホストはそれを読めない。
そこで、セルフホストは **自分のライブラリ `selfhost/lib/`** を読む。部分集合で書いた小さなモジュールで、本物のライブラリの名前の一部を、
**同じ名前・同じ型 (トレイトと洗練を除いたもの)・同じ振る舞い** で定める。

- 部分集合のプログラムが使えるライブラリの名前は、下の表のものだけである。セルフホストのソース (`selfhost/src/`) も同じ。
  Stage 0 はそれを本物のライブラリで解決し、セルフホストは `selfhost/lib/` で解決する。
- `selfhost/lib/` の中だけで `prim` と `extern "cirka"` を書ける。プリミティブはこの 2 つだけで、コード生成が直接扱う (§7)。
  それ以外の名前 (`map`・`readFile`・`args` …) は、部分集合のふつうの関数として本物の定義を写す。線形の型を使う本物の定義
  (`Std.Process.run` など) は、同じランタイムの関数を呼ぶ線形でない定義に書き直す。
- 表に名前を足すときは、本物の定義と振る舞いが同じであることを共通のテスト (§10.1) で示す。
- ライブラリのディレクトリは `--lib DIR` で渡す (既定はない。ないときは誤り)。環境変数は増やさない。`Prelude` は暗黙に import する。

本物の `lib/cirkalang` をセルフホストで読む案は採らない。トレイト・依存型・洗練型を受け付けることになり、部分集合が v2 の全体に近づく。
名前と型を Cirka のコードの中の表で持つ案も採らない。長いリストのリテラルや `match` は Stage 0 で遅く (§1.5)、ふつうの関数の本体も別に書くことになる。

### 2.1 名前の表

| モジュール | 名前 |
|------------|------|
| `Prelude` (型と構築子) | `Int` `Char` `String` `IO` `Bool(False, True)` `Unit(MkUnit)`・`()` `List(Nil, ::)` `Maybe(Nothing, Just)` `Result(Err, Ok)` `Capability(FileSystem, Network, Clock, Random, Process, Environment)` `Cap` |
| `Prelude` (演算子) | `+` `-` `*` `/` `%` `negate` (`Int`)、`==` `/=` `<` `<=` `>` `>=` (§1.4)、`&&` `\|\|` `not`、`++`、`.` `$` |
| `Prelude` (関数) | `strLength` `strEq` `primStrIndex` `argCount` `getArg` `showInt` `showChar` `ord` `chr` `isDigit` `parseInt`、`putStr` `putStrLn` `printInt` `exit` `panic` `pure` `>>=` `>>`、`id` `const` `flip` `fst` `snd` `isJust` `isNothing` `fromMaybe`、`map` `filter` `foldl` `foldr` `length` `reverse` `append` `concatMap` `range` |
| `Data.String` (`as S` で使う) | `Str` `toStr` `fromStr` `length` `slice` `isEmpty` `startsWith` `endsWith` `concat` `intercalate` `unlines` (`MkStr` の不変条件と洗練は書かない。`concat` は線形の `Unique` を使わず、隣どうしを組にして何回かに分けてつなぐので、バイト列は `log2 n` 回ほどコピーされる) |
| `Std.IO` | `IOError` `message` `ePutStr` `ePutStrLn` `getContents` |
| `Std.Fs` | `readFile` `writeFile` |
| `Std.Env` | `args` |
| `Std.Process` | `exitWith` `Command` `command` `run` `ExitStatus(Exited, Signaled)` (`run` は本物の `spawn` と `wait` を 1 つにしたもので、子のプロセスの値を持たない) |

- `/` と `%` の 0 での除算は、Stage 0 と同じメッセージで止まる (終了コード 1)。最小の `Int` を -1 で割ると折り返す (Stage 0 と同じ)。
- 文字列のプリミティブ (`primStrConcat` など) は、Stage 0 の降ろし方と同じく、ランタイムの支援の関数 (`cirka$bytes_concat` など、`support.core`) を呼ぶ。
- `extern "cirka"` の関数は、ポインタの引数を借用する (呼び出しの後も呼び出し側が持ち、`drop` する)。結果は所有。
- `primStrIndex s i` は Prelude の公開のプリミティブで、`i` のバイト (0〜255) を返す。範囲の外は Stage 0 と同じく止まる。
- `Prelude.length` (リスト) と `S.length` (文字列の見え方) は修飾で区別する。
- `argCount`・`getArg` は本物の Prelude の公開のプリミティブで、`Std.Env.args` の本体が使う (名前と型は同じ)。表に足した。
- `selfhost/lib/` の各モジュールが公開する名前は、本物の対応するモジュールの公開の名前の部分集合である。`tests/selfhost.rs` が、各ファイルが本物の構文解析器で誤りなく読めることと合わせて確かめる。
- `prim` の型の頭には `[implicit a : Type, …] ->` を書ける (ADR-314)。

### 2.2 名前解決の規則 (Resolve)

`cirkalang-resolve` に合わせた規則。診断の文だけが違う。

- **モジュールの読み込み。** 入力のファイル (`.cirka`) と同じディレクトリ、次に `--lib DIR` で、`A.B` を `A/B.cirka` として探す。入力が `.cirka` で終わらなければ、パッケージのディレクトリで `src/Main.cirka` が入口。
  入口のモジュール名は `module` 行の名前 (なければ `Main`)。どのモジュールも `Prelude` を暗黙に import する (`Prelude` 自身を除く)。
  import は書かれた順に深さ優先で読み、完了した順 (import されるものが先) をモジュールの順にする。循環は誤り (`import cycle: A -> B -> A`)。
  `--lib` のディレクトリのモジュールだけが `prim`・`extern "cirka"` を書け、`Prelude.names` との重なりの検査を受けない。
- **名前の表。** 型・構築子・関数・`prim` は 1 つの名前空間で、同じモジュールで二度定義すると誤り。`private` の名前は他のモジュールから見えない。
- **import の形。** `import M` は `M` の名前を修飾なしでも `M.x` でも使える。`import M as A` は `A.x` だけ。`import M (x, y)` は `x` と `y` だけを修飾なしで使え、`M.x` も使える (`as` と併用すると `A.x` も)。
  一覧の名前は存在して公開でなければならない。別名が 2 つのモジュールの別名になる・モジュール自身や import したモジュールの名前になるのは誤り。
- **探す順。** 局所の変数 → そのモジュールの名前 → 修飾なしで見える import 済みのモジュールの名前。最後で 2 つ以上のモジュールが定義していれば曖昧 (E1102 と同じ)。
  修飾した名前は、修飾の部分が別名・import した経路・そのモジュール自身の名前・`Prelude` のどれかであること。`Type` は、定義がなければ組み込みの名前。
- **局所の名前。** 関数の型変数 (`[implicit a : Type]`) と仮引数は、後ろの仮引数の型・結果の型・本体から見える。`data T(a)` の `a` は構築子のフィールドの型から見える。
  `let` は後ろの `let` と本体から見え、自分自身の値からは見えない。ラムダの束縛は本体と後ろの束縛の型から見える。
- **演算子。** 結合は Haskell 2010 §10.6 の方法 (Stage 0 と同じ)。優先順位と結合の宣言は、読み込んだすべてのモジュールの `infix` から名前ごとに集める (同じ名前で食い違えば誤り)。宣言のない演算子は `infixl 9`。
  列の先頭の `-` は優先順位 6 の左結合の演算子として `negate` を適用する。`(op e)` は `\sec$行_列 => op sec$行_列 e` に、`(e op)` は `op e` にする。
  同じ優先順位で結合が違う、または非結合の連なり (`a == b == c`) は誤りで、位置は 2 つ目の演算子。
- **結果。** 構文木 (`Ast`) と同じ形で、大域の名前は定義したモジュールの名前を修飾に持ち (`Prelude.map`)、局所の名前は修飾が空。演算子の列は関数の適用の木になる。
  `resolve` の出力は、`--lib` のモジュールを除くモジュールの結果を、依存の順に `Ast.showModule` で書いたもの。

## 3. モジュールとパッケージ (ADR-295)

`selfhost/` はパッケージで、`cirka.toml` は次のとおり。依存はない。

```toml
[package]
name = "selfhost"
version = "0.1.0"
edition = "0.1.0"
```

モジュール名は言語の規則 (1 ファイル 1 モジュール、`src/A.cirka` が `A`) に従う。指示書のファイル名との対応と、予定の行数:

| 指示書の名前 | モジュール (`selfhost/src/`) | 内容 | 予定の行数 | チケット |
|--------------|------------------------------|------|-----------:|----------|
| `main.cirka` | `Main.cirka` | 引数の解釈・サブコマンドの振り分け・ファイルの読み書き | 300 (作った: 約 290) | 0314 |
| — | `Diag.cirka` | 位置と診断の表示 | 40 | 0314 |
| — | `Text.cirka` | 文字列の部品 (逆順の部品の連結・エスケープ・数の表示) | 100 | 0314 |
| `lexer.cirka` | `Lexer.cirka` | 字句解析とトークンの出力 | 870 (作った) | 0314 |
| `parser.cirka` | `Ast.cirka`・`Parser.cirka` | AST・構文解析 (最初の誤りで止まる)・AST の出力 | 150 + 1100 | 0314 |
| — | `Map.cirka` | 文字列をキーにする平衡木 (AVL) と単体テスト | 150 (作った: 約 255) | 0314 |
| `resolve.cirka` | `Resolve.cirka` | モジュールの読み込み・名前解決・演算子の結合・Prelude の名前との重なりの検査 | 750 (作った: 約 1,280 (テスト約 70 を含む)) | 0314 |
| `typecheck.cirka` | `Types.cirka`・`Typecheck.cirka` | 型の項と単一化・型検査 | 350 + 1000 (作った: 約 340 (テスト約 70 を含む) + 約 1,260) | 0315 |
| `lower.cirka` | `ToMir.cirka` | 型付きの木から MIR へ (パターンの照合の翻訳と網羅の検査・クロージャ変換) | 900 | 0316 |
| (同) | `Perceus.cirka`・`MirCheck.cirka` | dup/drop・検証器 | 450 + 250 | 0316 |
| — | `Mir.cirka`・`MirRead.cirka` | MIR とその出力 (§5)・テストの入力のための MIR のテキストの読み込み (ADR-329) | 300 + 600 (作った: 約 380 + 約 990 (どちらもテストを含む)) | 0317 |
| `codegen.cirka` | `Codegen.cirka`・`Link.cirka`・`Build.cirka` | LLVM IR のテキスト・clang の呼び出し・`emit-ll`/`build`/`run` | 1100 + 100 (作った: 約 1,100 + 約 70 + 約 250) | 0317 |
| — | `selfhost/lib/**` | セルフホストのライブラリ (§2) と `Prelude.names` | 500 | 0314〜0317 |

合計で約 8,500 行。各チケット (約 100 ターン) の分は、0314 が約 3,500 行 (2 単位に分ける: 設計と字句、構文と名前解決)、
0315 が約 1,350 行、0316 が約 1,900 行、0317 が約 1,200 行と自分自身のコンパイルの修正、0318 がブートストラップのスクリプトと計測である。
0316 を収めるため、別の Core を作らず型付きの木から直接 MIR に降ろし、構文解析とその後の段は最初の誤りだけを報告する (ADR-297)。

その他のディレクトリ:

| パス | 内容 |
|------|------|
| `selfhost/lib/` | セルフホストのライブラリ (`Prelude.cirka`・`Data/String.cirka`・`Std/IO.cirka` …)。Stage 0 はこれを読まない |
| `selfhost/tests/cases/` | 実行のテスト (18-apps.md §1.2 の形式) |
| `selfhost/tests/inputs/` | テストの入力のソース (整形と lint の対象外。誤りを含むものもある) |
| `selfhost/tests/run/` | 共通のテストのプログラム (§10.1) |
| `bootstrap/build.sh` | Stage 0〜3 のビルドと比較 (§10.2) |

## 4. 値の表現とランタイムとの境界 (ADR-296・ADR-342)

ランタイムは Stage 0 と同じ `libcirka_rt.a` を使う (05-runtime.md §1・§2・§7)。生成するコードは、Stage 0 のコードと同じオブジェクトの形を守る。

### 4.1 一様な表現

**すべての値を `ptr` (ヒープか静的なオブジェクト) で表す。** 型による表現の違いを作らないので、多相の位置での箱詰めと箱出しの変換がいらない。

| 値 | 表現 |
|----|------|
| `Int`・`Char` | CON (タグ 0、ポインタのフィールド 0、`i64` のフィールド 1 つ。16 バイト)。演算は箱から出して計算し、結果を新しい箱に入れる |
| 構築子 | CON。タグは宣言の順の番号、フィールドはすべてポインタ (`nptr` = フィールドの数)。フィールドのない構築子は RC 0 の静的なオブジェクト |
| `Bool`・`()` | フィールドのない構築子 (`False` = 0、`True` = 1) |
| `String` | BYTES (長さとバイト列)。リテラルは RC 0 の静的なオブジェクト |
| 関数の値 | FUN (コードのポインタ・引数の数・捕捉した変数) と PAP。未知の関数の呼び出しは `cirka_apply_N` |
| `IO a` | 世界のトークン (`()`) を 1 つ取る関数 (Stage 0 の Core と同じ考え方、06-ir.md §1.6)。`do` は、そのトークンを渡して順に呼ぶ直線のコードになる |
| 型・`erased` の仮引数とその引数 | 実行時に存在しない (消去する) |
| `Cap k` の値 | `()` (フィールドのない構築子)。`erased` の仮引数なら消す。消すかどうかは `erased` の印だけで決め、型では決めない (ADR-342) |

箱の `Int` は確保と解放が多い。性能は第一の目標ではなく (固定点と同じ意味が先)、Stage 0 との比較を FEAT-0318 で記録する。
単相の位置の `Int` を箱から出す最適化は、固定点の後の課題とする。

### 4.2 オブジェクトと記号

- ヘッダは 8 バイト (`rc:i32`・`tag:u16`・`nptr:u8`・`kind:u8`)、フィールドは 8 バイトずつ。確保は `cirka_alloc(size)` を呼び、ヘッダを書く。
- 参照数は `cirka_dup`・`cirka_drop` を呼ぶ (Stage 0 のように速い道を展開するのは後の最適化)。
- 文字列の操作はランタイムの関数 (`cirka_bytes_*`) を、Stage 0 の降ろし方 (`cirkalang-lower` のプリミティブの表) と同じ形で呼ぶ。
- 生成するモジュールは `i64 @cirka_main()`・`@cirka_caf_roots` (空の配列)・`@cirka_caf_count` (0)・`@cirka_call_1` を定義する。
  引数のないトップレベルの関数は CAF にせず、使うたびに呼ぶ (純粋なので意味は同じ)。だから CAF の根は空である。
- `main` の終了コードは Stage 0 と同じ (正常に返れば 0、`exit n`、止まれば 1)。
- **`exit` と `panic` もリークの検査をする** (ランタイムの終わりの手順 `finish`)。そのとき呼び出し側で生きている値はリークと数えられる。
  だからセルフホストの `main` は、終了コードを値として返す関数を呼び、ほかのすべてを捨てた後の最後の動作として `exit` を 1 回だけ呼ぶ
  (0 なら呼ばずに返る)。止まる (`panic` する) プログラムは共通のテストに入れない。

### 4.3 リンク

Stage 0 と同じコマンドでリンクする (07-backend.md §4):

```sh
CLANG -O2 --target=x86_64-unknown-linux-gnu -Wno-override-module OUT.ll \
  RUNTIME_LIB -lm -lpthread -Wl,--gc-sections -o OUT
```

- 道具の場所はコマンドラインで渡す。テストの仕組みは環境を空にし、CI の clang は `clang-23` なので、環境変数には頼らない。
  - `--clang PATH`: clang のコマンド (既定 `clang`)。
  - `--runtime-dir DIR`: ランタイムを置いたディレクトリ。テストの仕組みの `${RUNTIME_DIR}` (`CIRKA_RUNTIME_DIR`) と同じ形で、リリースのランタイムは
    `DIR/libcirka_rt.a`、デバッグのランタイム (リークの検査) は `DIR/debug/libcirka_rt.a` (`RUNTIME_LIB`。ADR-332)。`--runtime=debug|release` (既定 `release`) で選ぶ。`build`・`run` には必須で、ないときは使い方の誤り。
- テストの仕組みは、引数の中の `${CLANG}` と `${RUNTIME_DIR}` を、CI の clang と、上の形のランタイムのディレクトリに置き換える。
- `build -o OUT` は `OUT.ll` を書いてから `OUT` にリンクする。`--build-dir DIR` (既にあるディレクトリ) を渡すと、中間の `.ll` をそこに置く。
  ディレクトリは作らないので、ライブラリにディレクトリを作る関数はいらない。

## 5. 中間表現 (ADR-297)

```
ソース → トークン → AST → 名前解決した木 → 型付きの木 → MIR → (Perceus) → MIR → LLVM IR
```

- **別の Core は作らない** (ADR-297)。型付きの木から直接 MIR に降ろす (`ToMir`)。その中で、入れ子のパターンを `switch` の木に翻訳し
  (覆われない場合は誤り、§1.3)、ラムダを持ち上げてクロージャにし、`do` を世界のトークンを渡す直線のコードにする。
- **MIR**: 06-ir.md §2 の MIR の部分集合 (`let`・`alloc`・`proj`・`call`・`apply`・`mkclosure`・`prim`・`extern`・`dup`/`drop`・
  `switch`・`jump`・`ret`・`tailcall`・`panic`)。サンク (`mkthunk`・`force`)・再利用・例外は使わない。
- **型検査が降ろす段に渡すもの** (ADR-324、`Typecheck.Checked`)。型付きの木は作らず、名前解決した木 (`Resolved` のリスト) をそのまま渡し、
  次の表を添える。値の表現が一様 (§4.1) なので、降ろす段が型を要るのは比較の演算子だけである。
  - 比較の演算子を使う所ごとの型 (`Int`・`Char`・`String`)。キーは `モジュール:行:列` (演算子の名前の位置。`comparisonAt`)。
  - 構築子ごとのデータ型・タグ (宣言の順の番号、0 から)・フィールドの数。キーは修飾した名前 (`Prelude.Just`。`constructorOf`)。
  - `erased` の仮引数を持つ関数ごとの、仮引数が消えるかどうかの列 (`erasedParams`)。適用の頭がその関数なら、その位置の引数を捨てる。
- **MIR の形** (`Mir.cirka`、ADR-330)。値の表現は `ptr` と `i64` の 2 つだけ。`i64` は箱の中身と、`prim` とランタイムの関数の引数・結果である。
  - 箱の `Int`・`Char` は、`i64` のフィールド 1 つの構築子を持つ型として宣言する (`type Int { I = 0 { v: i64 } }`)。算術は
    `proj` で中身を出し、`prim` で計算し、`alloc` で新しい箱に入れる。だから同じ MIR を `cirka-mir` がそのまま動かせる。
  - `prim` は `add` `sub` `mul` `div` `rem` `neg` `and` `or` `xor` `shl` `shr` `eq` `ne` `lt` `le` `gt` `ge` (`i64`) と、文字列の
    `bytes_new` `bytes_len` `bytes_get` `bytes_set` だけ。文字列の連結などは、Stage 0 の支援の関数と同じく MIR の関数で書く (`extern cirka_bytes_copy` など)。
  - 仮引数の `ptr` はすべて所有 (`@owned`)。結果は 1 つ。入口は `fn main() -> i64` で、結果が終了コードになる (`cirka-mir interp` と同じ)。
  - `mkclosure f(…)` の `f` は、仮引数と結果がすべて `ptr` で、捕捉の後に 1〜8 個の引数が残る関数。
  - 外すもの: `global`・`mkthunk`・`force`・`drop_reuse`・`reuse`・`set`・`catch`・`raise`・`unreachable`・組の結果・`cold`・
    `i32`/`i8`/`f64`・浮動小数のリテラル・`extern` の C の型の指定 (`as c(…)`)。
- **MIR の読み込み** (`MirRead.cirka`、ADR-329)。テストの入力のためだけにあり、コンパイラ自身の道は使わない。`--mir FILE` で
  `emit-ll`・`build`・`run` に手で書いた MIR を渡し、降ろす段 (FEAT-0316) の前に LLVM IR の生成を試せる。同じファイルを
  `cirka-mir check`・`interp` に通して、MIR と期待する出力が正しいことを別に確かめる (`tests/selfhost.rs`)。
  - 部分集合の外の形は「… is not supported by the selfhost compiler」の位置付きの誤りにし、最初の誤りで止まる。
  - 構築子の名前 (`Type.Ctor`) は、その前に宣言した型から分け方を探す (型は関数より前に書く。出力の順と同じ)。
  - 読んだ後に、関数ごとに変数・ブロック・関数・`extern` の定義と引数の数を確かめる (位置は関数の名前)。
  - 文字列の `\xHH` は `\x7f` まで (セルフホストの文字列は任意のバイトを 1 つずつは作れない)。UTF-8 のバイトはそのまま書く。
  - 整数のリテラルは `Int` の範囲 (`-9223372036854775808`〜`9223372036854775807`) だけ。外は位置付きの誤り (`cirka-mir` と同じ)。
  - 確かめるのは名前だけである。型 (`ptr`/`i64`)・支配 (使う前の定義)・入口のブロックの引数・末尾呼び出しの結果の型は確かめない。
    テストの入力なので、それは `cirka-mir check` に任せる。`--mir` の入力には FEAT-0316 の `MirCheck` も通す予定。
- `emit-mir` は MIR を **06-ir.md §2.1 のテキストの形式** で出す。Perceus の前 (`dup`/`drop` なし) と後 (`--perceus`) を選べる。

### 5.1 MIR への降ろし方 (`ToMir`、FEAT-0316)

降ろす段は 4 つのモジュールに分ける: `MirBuild` (降ろす間に引き回す状態: 新しい名前・作っている関数のブロック・持ち上げた関数・最初の誤り)、
`MatchTree` (パターンの照合)、`MirSupport` (ランタイムの関数を呼ぶ補助の関数)、`ToMir` (式と定義)。

- **型の宣言** (ADR-333)。`Int` と `Char` は `type Int { I = 0 { v: i64 } }`・`type Char { C = 0 { v: i64 } }`、組は `Tuple2 { T2 }`・
  `Tuple3 { T3 }` (フィールド `f0`…)。利用者のデータ型は `type M.T { C = タグ { f0: ptr, … } }` (構築子の名前は型の中で修飾しない)。
  モジュールに入れる型と `extern` は、残った関数が使うものだけにする。
- **パターン** (ADR-334)。`match` の腕を行とする行列を、左の列から分ける (構築子は `switch` の木、`Int`・`Char` のリテラルは箱から出した
  `i64` の `switch`、文字列のリテラルは `cirka$bytes_eq` の比較の鎖)。構築子が 1 つの型は `switch` を作らない。腕の本体は、その腕で束縛した
  変数を引数に取るブロックで、葉はそこへ `jump` する (腕の本体を写さない)。どの行も合わない値が残れば、`match` の位置で
  ``this `match` does not cover every value`` の誤りにする。`note` には覆われない値を Stage 0 (E1230) と同じ形で書く
  (フィールドのある構築子は括弧に入れ、入れ子も書く。``no pattern matches `(:: _ (:: _ _))` ``)。誤りのない
  プログラムでは、その葉は `panic "non-exhaustive match"` になる (到達しない)。
  どの経路も届かない腕の本体も、Stage 0 と同じく検査する (誤りを見るためだけに降ろし、書いたブロックは捨てる)。
- **関数と呼び出し** (ADR-335)。トップレベルの関数 `M.f` は、`erased` の仮引数を除いた仮引数を取る。結果が `IO` の関数は最後に世界の
  トークン `world%` を取る。飽和した既知の呼び出しは `call` (末尾の位置なら `tailcall`)、足りない既知の呼び出しと構築子・プリミティブ・
  `extern` の値は、それを包む関数 (`M.C`・`Prelude.==$Int` など) の `mkclosure`、未知の関数は `apply`。ラムダは自由変数を前に置いた
  仮引数で `含む関数$l番号` (§8.1) に持ち上げる。本体が動作なら世界のトークンの仮引数を足す。値として使う `do` は、仮引数のない動作の
  ラムダとして持ち上げる。`>>=`・`>>`・`pure`・`$` は、飽和していれば呼び出しを作らずに展開する。新しい名前は `base%N` で、ソースの
  変数 (`%` を含まない) と重ならない。
- **`main`** (ADR-336)。MIR の入口 `fn main() -> i64` は、入口のモジュールの `main` の仮引数 (`Cap` の能力) ごとと世界のトークンに
  `()` を確保して呼び、`ret 0` する。`exit` は `cirka_exit` の呼び出しで、§4.2 のとおり最後に 1 回だけ使う。関数は `main` から届くもの
  だけを残す。入口のモジュールが `main` を定義することは、降ろす前に `requireMain` で確かめる (Stage 0 の E1107 と同じ。ないときは
  ``module `M` has no `main` `` の誤り)。
- **比較**。比較の演算子の型は `comparisonAt` で引き、`Int`・`Char` は箱から出した `prim lt` など、`String` は `cirka$bytes_cmp` にする。
  `if` の条件が比較なら、`Bool` を作らずにその `i64` で分ける。
- **`&&`・`||`**。2 つの引数に適用したものは §1.3 のとおり `if` に書き換えてから降ろすので、2 つ目の引数の呼び出しは末尾の位置に残る
  (`j == k || hasInt k rest` の `hasInt` は `tailcall`)。`if` の条件の中では `Bool` を作らずに分岐の鎖にする。

Rust の `cirka-mir` (`check`・`interp`・`build --perceus`) は、このテキストをそのまま読める。テストではこれを **独立した判定役** に使う:

1. Perceus の前の MIR を `cirka-mir interp --perceus` で動かした出力と、セルフホストのネイティブの実行の出力を比べる。
   `interp` は標準入力を空にするので、標準入力を使うテストは `cirka-mir exec --mode=safe --perceus` で動かす。
   FEAT-0316 の判定役 (`tests/selfhost.rs`) は同じことを `cirka-mir` のライブラリで行う: `selfhost/tests/run/` の各プログラムを
   Stage 0 (`cirka run --runtime=debug`、リークの検査) で動かし、`cirkas emit-mir` の MIR を読んで Rust の Perceus と所有権の検証器を通し、
   参照のインタプリタ (安全な実行、標準入力と引数を渡す) で動かす。両方の出力と終了コードが期待するものと一致し、リークがないこと。
   リークは `exit` で終わる実行でも数える (`exit` は最後の動作で、そのとき生きている値は静的なものだけ、§4.2)。
   また、セルフホスト自身の `emit-mir` の出力を同じ Perceus と検証器に通す。
2. セルフホストの Perceus の後の MIR を `cirka-mir check` (所有権の検証器) に通す。

セルフホストのビルドの道 (`build`) は、Rust の道具を使わず、自分の Perceus と自分の LLVM IR の生成を通る。

## 6. Perceus と MIR の検証器 (ADR-298・ADR-337・ADR-338)

- 仮引数はすべて所有 (owned) で渡す (最初の版。借用の推論は後の最適化)。`proj` の結果は借用で、使う前に `dup` する。
- 変数を使うたびに、それが最後の使用でなければ `dup` を入れる。使わない変数と、ある枝で使わない変数は、その枝の頭で `drop` する。
  `switch` の後に照合した値を使わないなら、腕の頭でフィールドを `dup` してから値を `drop` する。
- 再利用 (`drop_reuse`) は最初の版では入れない。

`Perceus.cirka` で決めたこと (ADR-337)。`cirka-mir` の `insert_rc` から、借用の推論・再利用・融合と BUG-0036 の `free_sources` を除いた形である。

- **変数の種類。** `i64` と静的なオブジェクトは数えない。静的なのは、文字列 (`lit "…"`)・フィールドのない構築子の `alloc`・
  すべての `jump` からそれらだけを受け取るブロックの引数である (`cirka-mir` の `static_vars` と同じ。ループのため、引数は静的と仮定して
  始め、ほかの値を受け取るものを外していく)。関数とブロックの `ptr` の仮引数と、`proj` 以外の `let` の結果は所有である。
  `proj` の結果は借用で、その使用は元の変数の借用の使用と数える (元の変数は、射影を使い終わるまで生きる)。どこかで消費される
  `proj` の結果は eager にする: `proj` の直後に `dup` し、その後は所有として扱う (Koka の順)。だから照合した値はフィールドを読んだ直後に死ねる。
- **値の表現。** 変数ごとの `ptr`・`i64` は、ブロックの順によらずに決める (コード生成と同じ): 関数とブロックの仮引数を先に入れ、
  各 `let` を右辺から決め、`lit x` は `x` の定義をどこにあってもたどる。
- **`let _` の結果。** 所有のオブジェクトを返す右辺 (`i64`・静的なオブジェクト・`proj` 以外) の `let _` には、関数のどの変数とも重ならない
  新しい名前 `_<k>` (`k` は 0 から順に空いている番号) を付ける。使われない結果なので、直後に `drop` が入る。`ToMir` が `ptr` を返す呼び出しの
  結果を捨てる所である。
- **使い方。** `call`・`tailcall`・`apply` (関数と引数)・`mkclosure`・`alloc`・`jump`・`ret`・`lit x` は消費する。`extern` (ランタイムの関数。
  `ptr` の仮引数は借用、06-ir.md §2.1)・`prim`・`proj`・`switch` は借用する。
- **生存解析。** ブロックごとに後ろから、変わらなくなるまで繰り返す (表は `Map`)。変数は 1 回だけ定義され、定義の後で使われるので、
  ブロックの頭で生きている所有の変数は「そのブロックが使う変数と、後で生きている変数から、そのブロックが定義する変数を除いたもの」である。
  命令ごとの「後で生きているか」は、ブロックを後ろからたどりながら使う変数を足していく 1 つの集合で答える (命令ごとに集合を写さない)。
  時間はおおよそ関数の大きさ × 繰り返しの回数 (ループの入れ子の深さ + 2) で、各段に `Map` の対数がかかる。
- **置く場所。**
  - 消費する使用は、その後も変数が生きているか、同じ命令が同じ変数を借用もするなら、消費の数だけ前に `dup` する。最後の使用なら 1 つ少ない。
  - 借用だけの最後の使用 (または消費と借用を両方する最後の使用) の後に `drop` する。使われない `let` の結果は直後に `drop` する。
  - 使われない仮引数 (関数のは最初のブロック、ブロックの引数はそのブロック) は頭で `drop` する。
  - `switch` の前に生きている所有の変数のうち、腕の先のブロックの頭で生きていないものは、そのブロックの頭で `drop` する。そのブロックへの
    道がその腕だけでなければ (同じ `switch` のほかの腕・ほかの先行ブロック・最初のブロック)、辺に新しいブロック `<ラベル>.e<k>` を作り、
    `drop` してから飛ぶ (`k` は関数の中で作った順の番号)。
  - `ret`・`tailcall`・`panic` の後には何も生きていないので、所有の変数はそれまでに最後の使用か頭の `drop` で消費されている。`panic` の
    前もすべて解放する (ランタイムは `panic` のときに生きているオブジェクトをリークと数える、§4.2)。
  - `dup` か `drop` を既に持つ関数は変えない (`cirka-mir` と同じ)。
- **順** (§8.1)。ブロックの頭は、`switch` の辺からの `drop` (変数の名前のバイト順)、使わない仮引数の `drop` (仮引数の順)。
  命令ごとに、`dup` (その命令で最初に使う順。同じ変数は続けて)、命令、eager の射影の `dup`、使わない結果の `drop`、最後の使用の `drop`
  (最初に使う順)。終端の前は `dup`、`drop` の順。辺に作ったブロックは関数の終わりに、作った順に置く。
- **リークのない理由**: 所有の変数は、どの経路でもちょうど 1 回だけ消費される (返す・所有の引数に渡す・フィールドに入れる・`drop`)。
  `let _` で捨てる所有の結果にも名前を付けて `drop` する。ループのブロックの仮引数は、`jump` が定義し直す前に消費されている。
  `dup` は、消費の後も使う回数だけ参照を増やす。借用の射影は元の変数が生きている間だけ使われ、eager の射影は自分の参照を持つ。
  一様な表現で循環はできない (データは変更されず、遅延もない) ので、参照数が 0 になれば必ず解放される。`panic` の前にもすべてを解放する。
  この性質は `MirCheck` が毎回確かめ、`cirka-mir` の検証器とインタプリタが判定役として別に確かめる (§10.1)。

**検証器** (`MirCheck.cirka`、ADR-338): 06-ir.md §2.3 の規則 (所有の変数の消費がすべての経路で 1 回、消費の後の使用がない、借用を消費しない、
定義されていない変数を使わない) を、Perceus の後の MIR に毎回かける (AGENTS.md §8)。

- 状態は、参照を持つ変数ごとの所有の数 (定義で所有は 1、借用・静的・`i64` は 0。`dup` で 1 増え、消費で 1 減る。ブロックの頭の状態は
  0 を除く)。借用の変数は、数が 0 なら元の変数が生きている間だけ使える。0 の所有の変数の消費は「2 回目の消費」、0 の借用の変数の消費は
  「`dup` のない消費」である。
- 変数が定義されているかは、支配木で決める: 同じブロックの前で定義されたか、定義したブロックが今のブロックを支配する (変数は 1 回だけ
  定義されるので、「入口からのすべての経路で定義されている」と同じ)。支配木は逆後順の上で Cooper・Harvey・Kennedy の方法で求め、
  木をたどった区間で「支配する」を定数の時間で答える。深さ優先のたどりは、明示のスタックを使う末尾再帰である。
- ブロックは逆後順に 1 回だけ調べる。各ブロックへのどの道も、同じ状態 (所有の数) を持ってこなければならない。状態は 0 を除くので、
  比べる時間はそこで生きている所有の変数の数に比例する。
- `jump` は行き先のブロックの仮引数を定義し直す。そのときまだ所有の数が残る仮引数があれば誤り (古い値がリークする)。
- `ret`・`tailcall`・`panic` の後に所有の数が残れば誤り (`panic` の前も求めるのは、`cirka-mir` が巻き戻すモジュールでだけ求めるのより厳しい)。
  `let _` で所有のオブジェクトを捨てること、`i64` の `dup`/`drop`、`switch` の先のブロックの引数、最初のブロックの引数も誤りにする。
- `--perceus` の入力は、Perceus の前に、参照を数えない規則 (すべての経路での定義、ブロックの引数) で調べ、`dup`・`drop` を持たないことを
  確かめる (`MirCheck.checkInput`)。その誤りは入力の誤りで、関数の名前の位置の診断 (終了コード 1) にする。
- Perceus の後の違反は内部の誤り (`cirkas: internal error: in `f`, block `b`: …`、終了コード 3) で、何も出さない。
  `--perceus` のない `--mir` の入力 (既に `dup`/`drop` を持つ) の違反は入力の誤りで、関数の名前の位置の診断 (終了コード 1) にする。
- **ライブラリの形** (ADR-339)。`Perceus.perceus : Module -> Module`、`MirCheck.checkModule : Module -> Maybe (String, String)`
  (関数の名前と文)、`MirCheck.checkInput` (Perceus の入力の検査) と、その 3 つをつないだ `MirCheck.perceusChecked : Module -> Result CheckError Module`
  (`InputError`・`PerceusError`)。降ろす段は `ToMir → Perceus → MirCheck → Codegen` をそのまま呼べる。

## 7. コード生成 (ADR-298)

- LLVM IR のテキスト (不透明ポインタ、LLVM 15 以降) を出す。`target triple = "x86_64-unknown-linux-gnu"`。
- 生成する関数はすべて `internal tailcc`。既知の飽和した呼び出しは直接の `call tailcc`、末尾の位置の呼び出しは `musttail call tailcc`
  (自分自身でも別の関数でも)。コンパイラは深く再帰するので、末尾呼び出しはスタックを使わない。末尾でない再帰は
  ランタイムの大きなスタック (既定 512 MB、05-runtime.md) で受ける。
- 未知の呼び出しは、生成する `cirka_apply_1`〜`cirka_apply_4` (引数の数が合えば直接、違えば PAP を作るか余りを適用する) で行う。
  クロージャの引数は 8 個まで (06-ir.md §2 と同じ規則で分ける)。
- プリミティブ (`prim` の宣言) と `extern "cirka"` の関数は、Stage 0 と同じ MIR の命令とランタイムの関数に降ろす。
- clang は §4.3 のコマンドで呼ぶ (`Std.Process.run`)。

`Codegen.cirka` で決めたこと (ADR-331):

- **名前。** MIR の関数 `f` は `@"f.<f>"` (ランタイムの `main` や `cirka_*` と重ならない)、変数は `%"v.<x>"`、ブロックは `"b.<l>"`。
  名前の `"`・`\`・32〜126 の外のバイトは LLVM の `\HH` にする。クロージャの入口は `@"k.<捕捉の数>.<f>"`、フィールドのない構築子の静的な
  オブジェクトは `@"c.<型>:<構築子>"`、文字列は `@"s.<番号>"` (モジュールの中で現れた順)。
- **ブロックの引数** は、関数の入口の `alloca` の場所に `jump` が書き、ブロックの頭で読む (`phi` を作らない)。clang の `-O2` がレジスタにする。
  入口は生成する `entry` のブロックで、MIR の最初のブロックへ飛ぶ。
- **オブジェクト。** 確保は `cirka_alloc` の後にヘッダを `i64` 1 つで書く。フィールドはポインタを先に並べる (05-runtime.md §1)。
  フィールドのない構築子と文字列は RC 0 の静的な定数 (BYTES は長さ・バイト列)。`dup`/`drop` は `cirka_dup`・`cirka_drop` を呼ぶ。
- **検査。** `div`・`rem` の 0 は `divide by zero`、`bytes_get`・`bytes_set` の範囲の外は `index out of bounds` で止まる (`cirka_panic`)。
  最小の `Int` を -1 で割ると折り返す。`panic "msg"` は `cirka_panic` (終了コード 1、`<プログラム>: msg`)。
- **クロージャ。** FUN はヘッダの `tag` に残りの引数の数、語 0 に入口、続けて捕捉した値。入口 `(closure, 引数…)` は捕捉した値を `dup` し、
  クロージャを `drop` して `f` を `musttail` で呼ぶ。`apply` は 4 個ずつ `cirka_apply_1`〜`4` で行う。各 `cirka_apply_N` は、
  FUN の引数の数が合えば入口を呼び、少なければ呼んだ結果に残りを適用し、多ければ `cirka_mk_pap` で PAP を作る。
  PAP は、足りない数が `N` なら持つ引数を取り出して (一意ならメモリだけ解放、共有なら `dup` して `drop`) 関数の入口を直接呼び、
  `N` より多ければ新しい PAP を作り、少なければ飽和させた結果に残りを適用する。だから `cirka_apply_5`〜`8` はいらない (引数は合わせて 8 個まで)。
- **末尾呼び出し** (ADR-347)。`tailcall` のほか、ブロックの最後が `let r = call f(…)` か `let r = apply k(…)` で、終端が `ret r` のとき、
  その呼び出しを `musttail` にする (Stage 0 と同じ)。`call` は `f` の結果が関数の結果と同じ表現 (`ptr`/`i64`) のとき、`apply` は関数の結果が `ptr` のとき。
  引数が 5 個以上の `apply` は、最後の `cirka_apply_N` だけが `musttail`。MIR に `apply` の末尾の形はないので、継続渡しの形のコード
  (読み込みの `bindP` など) がスタックを伸ばさないための約束である。
- **変数の表現** は、関数の仮引数とブロックの引数を先に、次に各 `let` の右辺から決める。`lit y` は `y` の定義をたどる。だからブロックの順に依らない。
- **`switch` の腕。** 同じ値の腕 (同じタグの構築子も) は最初の腕を取る (`cirka-mir` と同じ)。LLVM の `switch` に同じ値を 2 度書かない。
- **制限** (ADR-348)。構築子のタグは 0〜65535、ポインタのフィールドは 255 個まで (ヘッダの `tag`・`nptr`)。クロージャの捕捉は 255 個まで、
  関数は仮引数と結果がすべて `ptr` で、捕捉の後に 1〜8 個の引数が残る。`apply` は引数を 1 個以上持つ。`emitModule` はこれを確かめ、
  破る MIR には LLVM IR を作らず内部の誤り (`FILE: internal error: …`、終了コード 3) にする。降ろす段が守るべき約束なので、利用者の誤りではない。
- **入口。** `i64 @cirka_main()` は `main` の結果を返す。`@cirka_caf_roots` (空)・`@cirka_caf_count` (0)・`@cirka_call_1` を定義する。

## 8. 決定性と診断 (ADR-299)

### 8.1 決定性

出力 (トークン・AST・MIR・LLVM IR) は入力だけで決まる。

- 名前は、モジュールの名前と元の名前から作る (`Lexer.lexFrom` → `@"f.Lexer.lexFrom"`、§7)。局所の関数 (ラムダを持ち上げたもの) は、
  含む関数の名前と、その関数の中で現れた順の番号 (`Lexer.lexFrom$l3`)。文字列のリテラルは、モジュールの中で現れた順の番号。
- モジュールは import を深さ優先でたどった順 (import の書かれた順) に、宣言は書かれた順に処理する。
- 表は、キーの順に並ぶ平衡木 (`Map`) だけを使う。アドレス・時刻・乱数は出力に出さない。
- ファイルのパスは、コマンドラインで渡されたものと、そこから作るものだけを使う。

- 再帰の深さ。名前解決の演算子の結合 (`assocRest`)・型検査の適用 (`inferApp`)・木を歩く各段は、右結合の演算子の列の長さと入れ子の深さに
  比例する深さで再帰する (`1 :: 2 :: … :: Nil` の n 要素なら n 段)。大きなスタック (§7、既定 512 MB) で受け、反復には書き換えない。
  部分集合のプログラムは §1.5 の長さ (演算子の列 8 個程度・リストのリテラル 16 要素程度) を守るので、実際の深さは小さい。

### 8.2 診断

- 形は `path:line:col: error: message` (1 行)。`path` は渡されたパス、`line` と `col` は 1 から数え、`col` は文字 (UTF-8 の符号点) で数える。
  続きの行が要るときは `  note: …` を付ける。標準エラーに出す。
- 誤りがあれば終了コード 1。使い方の誤り (知らないサブコマンド・引数の不足) と、まだ作っていない段は終了コード 2。内部の誤りは 3
  (文が `internal error:` で始まる診断。`Diag.isInternal`)。
- 利用者の入力で異常終了しない。字句の誤りは回復して読み続け、位置の順にまとめて報告する。構文解析とその後の段は、最初の誤りだけを
  報告して止まる (ADR-297。回復の仕組みを持たないぶん小さくなる)。
- 診断の文は Stage 0 と同じである必要はない (コードも付けない)。同じなのは「どの入力が誤りか」の範囲の中の扱いだけである。

## 9. コマンド (ADR-295)

```
cirkas check    [--types] --lib DIR FILE|DIR...    (型検査。--types は型の出力)
cirkas build    --lib DIR|--mir [--perceus] --runtime-dir DIR [--runtime=debug|release] [--clang PATH] [--build-dir DIR] -o OUT FILE|DIR
cirkas run      --lib DIR|--mir [--perceus] --runtime-dir DIR [--runtime=debug|release] [--clang PATH] [--build-dir DIR] FILE|DIR [-- ARGS…]
cirkas emit-mir --lib DIR|--mir [--perceus] [-o OUT] FILE|DIR
cirkas emit-ll  --lib DIR|--mir [--perceus] [-o OUT] FILE|DIR
cirkas lex      [--check] FILE…         (トークンの出力。--check は誤りだけ)
cirkas parse    [--check] FILE…         (AST の出力)
cirkas resolve  [--check] --lib DIR FILE|DIR...   (名前解決の結果の出力。--check は誤りだけ)
```

- 実行ファイルの名前は `cirkas` (各段の `stageN/cirkas`)。引数のないとき・`--help` は使い方を出す。
- `DIR` は `cirka.toml` のあるパッケージ (`src/Main.cirka` が入口)。`FILE` は単一のファイルで、同じディレクトリのモジュールを import できる。
- `resolve` は入力ごとに独立に解決する (入力が複数のときは `-- path` の行を付ける)。`--lib` は必須で、ないときは使い方の誤り (終了コード 2)。入力は §2.2 の形。
- トークンの出力は 1 行に 1 つ: `line:col 種類 値`。種類は `lower` `upper` `op` (修飾は `A.B.x` の形で値に含める)・`int` (10 進)・
  `float` (書かれた数字、`_` を除く)・`char` (符号点の 10 進)・`str` (`"` で囲み、`\"` `\\` `\n` `\t` `\r` と制御文字を `\xHH` に逃がす)・
  `hole`・`kw`・`sym`、最後に `eof`。
- `check` は `resolve` と同じく入力ごとに独立に検査し、誤りだけを報告する。`--types` を付けると、ライブラリを除くモジュールごとに
  `module M` の行、関数ごとに `名前 : 型` の行 (多相なら `[a, b] 型`、演算子は `(+)`)、その下にその関数の局所の `let` ごとに
  `  let x : 型` の行 (現れた順) を出す (ADR-326)。`do` の `x <- e` とラムダの束縛子は出さない。
- `run` は `--build-dir` (既定は今のディレクトリ) に実行ファイル `<名前>` と `<名前>.ll` を作って動かし、その終了コードで終わる。
  `<名前>` は入力のファイルの名前から拡張子を除いたもの。ただし、その名前が入力そのものか、その隣の LLVM IR になるとき
  (拡張子のない `prog`、`prog.ll`) は、入力の名前に `.out` を足す (`prog.out`)。入力を上書きしないため (ADR-348)。
  シグナルで終われば 128 + シグナルの番号。
- `build -o OUT` は、`OUT` か `OUT.ll` (`--build-dir` のときはその中の `.ll`) が入力のパスと同じなら、使い方の誤りにする (終了コード 2)。
  比べる前に、パスから `.` の部分と重なった `/` を除く (`./prog.mir` と `prog.mir` は同じ)。シンボリックリンクや `..` は解かない。
- `build`・`run` のリンクが失敗したときは、書いた LLVM IR のファイル (`OUT.ll` など) を消す。誤りで終わったコマンドは出力のファイルを残さない。
- `emit-mir`・`emit-ll`・`build`・`run` の入力は、ソースのプログラム (`--lib DIR` と 1 つの `FILE` か `DIR`) か、`--mir` の MIR のテキストの
  ファイル 1 つ (ADR-343)。ソースの入力は、名前解決・型検査・`requireMain` (`main` のないモジュールは誤り)、`ToMir`・Perceus・`MirCheck`、
  LLVM IR の生成・リンクの順に通る。どこかの段の誤りは §8.2 の形で報告して終了コード 1 で、出力のファイルは書かない。Perceus の後の
  `MirCheck` の違反は内部の誤り (終了コード 3)。`--lib` も `--mir` もないときは使い方の誤り (``` `build` needs `--lib DIR` ```、終了コード 2)。
- コマンドに合わない指定は使い方の誤り (終了コード 2): `--lib` と `--mir` を両方付ける、`emit-mir`・`emit-ll` に `--runtime-dir`・`--runtime=…`・
  `--clang`・`--build-dir` を付ける、`run` に `-o` を付ける、`run` 以外で `--` の後に引数を書く、`emit-ll`・`build`・`run` のソースの入力に
  `--perceus` を付ける (ソースには必ず Perceus をかけるので、`--perceus` は `--mir` とだけ使う)。
- `--mir` を付けると、入力は 1 つの MIR のテキストのファイル (§5、ADR-329)。手で書いたテストの入力のために残す。`emit-ll` は `-o` がなければ標準出力に書く。
- `emit-mir --mir FILE` は読んだ MIR をそのまま出し、`emit-mir --mir --perceus FILE` は `dup`/`drop` のない MIR (`ToMir` の出力の形) に
  Perceus をかけ、`MirCheck` を通した MIR を出す (`-o` がなければ標準出力。ADR-339)。
- `emit-ll`・`build`・`run` の `--mir` に `--perceus` を付けると、LLVM IR の生成の前に入力に Perceus をかける。付けなければ入力は
  `dup`/`drop` を持つ MIR で、`MirCheck` の違反は入力の誤りになる (§6)。付けたときは、入力を Perceus の前に調べ、その誤りも入力の誤り
  (終了コード 1) にする。Perceus の出力の違反だけが内部の誤り (終了コード 3) である。ソースの入力には `--perceus` がなくても必ず Perceus をかける。
  Perceus の前後の `MirCheck` の違反は、どちらも内部の誤り (終了コード 3) である (入力は `ToMir` が作ったもの)。
- ソースの `emit-mir` は、名前解決と型検査と `main` の有無の確認を通してから降ろし、`-o` があれば
  そのファイルに、なければ標準出力に出す。降ろす段の誤り (覆われない `match`) は §8.2 の形で、最初に誤りのあるモジュールの
  トップレベルの関数ごとに最初のものを、書かれた順に報告して終了コード 1。`--perceus` を付けると、降ろした MIR に Perceus をかけ、
  `MirCheck` を通してから出す (`--mir` の入力と同じ)。
  - 1 つの関数の中の「最初」は、降ろす順で決まる。`match` の照合の木を、腕の本体より先に調べるので、
    `match xs { Nil => match b { True => 1 }; }` では外の `match` を報告する。Stage 0 は内の `match` を先に報告する。§8.2 は誤りの順と数が
    Stage 0 と違うことを許す。
  - 覆われない値は Stage 0 と同じ形で書く: 構築子とフィールドは括弧で囲み (`(Just _)`、`(:: _ (:: _ _))`)、組の成分は括弧なしで、
    組の中の演算子の構築子はフィールドの間に置く (`(Just _, _)`、`(_ :: _, _)`)。

## 10. テストとブートストラップ (ADR-299・ADR-349〜352)

### 10.1 テスト

| 種類 | 場所 | 内容 | 動かす段 |
|------|------|------|----------|
| 段ごとのテスト | `selfhost/tests/cases/` | トークン・AST・名前解決・型の出力と、各段の誤りの診断 (18-apps.md §1.2 の形式。引数で `${PROJECT}/tests/inputs/…` を渡す) | Stage 0 でビルドしたセルフホスト (CI) |
| 単体テスト | `selfhost/src` の `tests { … }` と `test "…"` | `Map` (挿入・検索・順序・平衡)、演算子の結合 (`Resolve`) | `cirka test selfhost` |
| 自分自身の読み込み | 同 | `selfhost/src` と `selfhost/lib` の全ファイルが字句・構文・名前解決・型検査を誤りなく通る | 同 |
| 共通のテスト | `selfhost/tests/run/*.cirka` (+ `.stdout`・`.stdin`・`.exitcode`・`.args`) | 部分集合のプログラム (止まるものは除く、§4.2)。期待する出力は 1 つで、どの段もそれに一致する。`bench_*` の 3 つは計測にも使う (§10.3) | Stage 0 (`cirka run --runtime=debug`)、Stage 1 と Stage 2 (`cirkas run --runtime=debug`) |
| Stage 0 と Stage 1 | `tests/selfhost.rs` の `stage1_runs_the_common_tests` | Stage 1 で共通のテストを動かし、期待する出力に一致する。同じプログラムを Stage 0 でもネイティブにビルドして動かし (`cirka run`)、標準出力と終了コードが Stage 1 と一致する (ADR-352) | Stage 0 とセルフホスト (CI) |
| ブートストラップ | `tests/selfhost.rs` の `bootstrap_reaches_a_fixed_point` | `bootstrap/build.sh` (§10.2) で Stage 2・Stage 3 を作り、固定点を確かめる。Stage 2 で共通のテストを動かす (ADR-350) | 同 |
| ソースの入力のコマンド | `selfhost/tests/cases/src_*`・`mir_perceus` | 小さいプログラムの `run`・`build`、型の誤り・`main` のない入力・`--lib` のない `build`、ソースの `emit-mir --perceus` | 同 |
| 判定役 | `selfhost/tests/run/` の各プログラム | `emit-mir` の MIR を `cirka-mir` で検査・実行し、ネイティブの出力と比べる (§5) | Stage 1 と `cirka-mir` |
| Perceus と検証器 | `selfhost/tests/cases/perceus_*` (入力は `tests/inputs/perceus/`・`tests/inputs/mircheck/`) と `tests/selfhost.rs` | `emit-mir --mir --perceus` の出力、`run --mir --perceus` の実行 (リーク 0)、`MirCheck` の誤り。判定役は、`perceus_run_*` の入力ごとに (a) `cirka-mir` の Perceus とインタプリタが期待する出力を出し、(b) セルフホストの Perceus の出力が `cirka-mir` の検証器を通り同じ出力・リーク 0 で動くことを確かめる (ADR-340。セルフホストは `CIRKA_STAGE1_OPT`、既定 `-O2` でビルド) | Stage 0 でビルドしたセルフホストと `cirka-mir` |

- 共通のテストの Stage 0 の側は、判定役のテスト `selfhost_mir_runs_the_common_tests_as_stage0` が走らせる。Stage 1 の側は
  `stage1_runs_the_common_tests` で、プログラムごとに `cirkas run --lib selfhost/lib --runtime-dir DIR --runtime=debug --clang PATH --build-dir DIR x.cirka -- 引数`
  を `CIRKA_LEAK_CHECK=1` で動かし、標準出力・終了コードを期待するファイルと比べ、リーク 0 を求める (標準入力は `.stdin`)。
- `stage1_runs_the_common_tests` は、プログラムごとに Stage 0 の `cirka run --runtime=debug --build-dir=DIR x.cirka -- 引数` も
  `CIRKA_LEAK_CHECK=1` で動かし、リーク 0 と、標準出力・終了コードが Stage 1 と同じことを求める (ADR-352)。実行ファイルはテストごとの作業
  ディレクトリに置く (`_build/<名前>` は並行に走る別のテストも書くため)。
- `bootstrap_reaches_a_fixed_point` は、テストのバイナリの Stage 0・共有の Stage 1・ランタイム・clang を変数で渡して `bootstrap/build.sh` を動かし、
  終了コード 0 と要約の `result: fixed point` を求める。その後、Stage 2 で共通のテストを動かす。各段の時間 (スクリプトの出力と要約) をテストの
  出力に書く。全体を 30 分で打ち切る (`apps` のシャードの上限 60 分より十分短い)。遅いときは上限を上げずに、2 乗で遅い段を探す (ADR-350)。
  FEAT-0317 の `stage1_compiles_the_selfhost` はこのテストに畳んだ (段を 2 回ビルドしないため)。
- セルフホスト (Stage 1) は `CIRKA_STAGE1_OPT` (既定 `-O2`) でビルドする。BUG-0255 (Stage 0 の CPR の段が `-O2` のセルフホストで長くかかる) の
  ような Stage 0 の問題を避けるときは `-O0` にする。テストのバイナリごとに 1 回だけビルドし、並行に走るテストで共有する。
- すべての実行は `CIRKA_LEAK_CHECK=1` とデバッグのランタイムで、リーク 0 を求める。
- 指示書の「共通テストスイート (`tests/cirkalang/run/` のセルフホスト対象サブセット)」は、そのテストがトレイト (`show`・`print`) を使うので、
  部分集合に書き直したものを `selfhost/tests/run/` に置く。

### 10.2 `bootstrap/build.sh` (ADR-349)

```
1. Stage 0: cirka build $CIRKA_STAGE1_OPT --runtime=release -o cirkas selfhost        (stage1/ で)
2. Stage 1: stage1/cirkas build --lib selfhost/lib --runtime=release -o cirkas selfhost  (stage2/ で。stage2/cirkas.ll は Stage 1 の IR)
3. Stage 2: 同じく stage3/ で stage3/cirkas と stage3/cirkas.ll (Stage 2 の IR)
4. Stage 3: stage3/cirkas emit-ll --lib selfhost/lib -o ir/stage3.ll selfhost
5. 固定点: cmp ir/stage2.ll ir/stage3.ll、cmp stage2/cirkas stage3/cirkas。あわせて cmp ir/stage1.ll ir/stage2.ll
```

- 入口は `bootstrap/build.sh` (引数なし。設定は環境変数)。Stage 0 は `CIRKA_STAGE0` (空なら `cargo build --release -p cirka` の
  `target/release/cirka`)、ランタイムは `CIRKA_RUNTIME_DIR` (空なら `scripts/build-runtime.sh` のものを出力のディレクトリに集める)、
  clang は `CIRKA_CLANG` (`cirkas` は PATH を探さないので、絶対パスにして渡す)。`CIRKA_BOOTSTRAP_STAGE1` があれば、手順 1 の代わりにその
  実行ファイルを写す (テストの共有の Stage 1)。Stage 0 も同じランタイムでリンクする。変数は `.env.sample` に書く。
- 各段は、自分のディレクトリで相対の `-o cirkas` でビルドする。入力 (`selfhost/`・`selfhost/lib`) は、どの段にも同じ絶対パスで渡す。clang は
  IR のファイルの名前を実行ファイルの記号表に書くので、名前をそろえないと、同じ IR からでも実行ファイルが違う。
- Stage 1 と Stage 2 は同じソースのプログラムなので、正しければ同じ IR を出す。だから `ir/stage1.ll` と `ir/stage2.ll` の一致も確かめる
  (Stage 0 がセルフホストを正しくコンパイルしたことの検査になる)。Stage 2 と Stage 3 の IR が同じなら、同じ clang の出力である実行ファイルも同じになる。
- 違うときは、最初に違う行 (IR) か最初に違うバイト (実行ファイル) を出して終了コード 1。使い方・道具・ビルドの誤りは終了コード 2 (失敗した段の
  出力の最後の部分を出す)。
- 各段の壁時計の時間を出力に書き、`summary.txt` (コミット・Stage 0・`CIRKA_STAGE1_OPT`・結果・段ごとの秒数) を書く。
- 出力は `CIRKA_BOOTSTRAP_OUT` (既定 `_build/bootstrap/`) にだけ書き、始めに中の段のディレクトリを消す (古い段を新しい段と取り違えないため)。
  例外は、Stage 0 とランタイムを与えないときの cargo のビルド (cargo の target ディレクトリ) である。
- Docker のイメージ (CI のコンテナも同じ) で動く。Linux だけ。

### 10.3 Stage 0 と Stage 1 の計測 (ADR-351)

`bootstrap/measure.sh` が、リリースビルドの Stage 0 (`cirka`) と Stage 1 (`cirkas`) を比べる。CI では、ジョブ `bench` が先頭のコミットの
制御行 `ci-bootstrap-measure: 1` のときに動かす (`ci-bench` があればその比較の後、なければこれだけ)。報告は成果物 `bootstrap-measure` と
ジョブの要約に出る。

1. Stage 0 は cargo のリリースビルド、ランタイムはリリース。`bootstrap/build.sh` を動かし、段ごとの時間 (1 回) と固定点を得る。
2. セルフホストのコンパイル時間: Stage 0 (`cirka build $CIRKA_STAGE1_OPT`)、Stage 1・Stage 2 (`cirkas build`)。どれも実行ファイルまで
   (`cirkas` は clang の `-O2` を含む)。hyperfine で `CIRKA_MEASURE_SELF_RUNS` 回 (既定 3)。
3. 共通のテストのコンパイル時間: `selfhost/tests/run/*.cirka` のすべてを 1 つのコマンドでビルドする。Stage 0 は `-O2`。`CIRKA_MEASURE_RUNS` 回 (既定 5)。
4. 生成したコードの実行時間: `bench_trees 18`・`bench_loop 1000000`・`bench_strings 100000` を各段でビルドし、1 回ずつ動かして出力が同じことを
   確かめてから、hyperfine (準備 2 回・10 回以上) で 2 つを 1 度に測る。
5. `report.md` に中央値と比 (Stage 1 / Stage 0) を書き、hyperfine の JSON を残す (`CIRKA_MEASURE_OUT`、既定 `docs/artifacts/bootstrap-measure`)。

- 普段の CI のテストに入れないのは、リリースビルドと hyperfine の時間 (1 時間ほど) をどの実行にも足さないためである。`bench` のジョブは
  イメージ・リリースビルド・hyperfine をすでに持つので、制御行 1 つで足せる。数値は FEAT-0318 のチケットに記録する。
