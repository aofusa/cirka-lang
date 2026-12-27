# CirkaLang v0.1.0 言語仕様

- 版: v0.1.0 (第二段階の最初の版。v1.0.0 で仕様を固定するまでは、版間の互換性を保証しない)
- チケット: FEAT-0303 (構文の設計)、FEAT-0304 (v2 のパーサ)、FEAT-0305 (名前解決・推敲・契約)、FEAT-0306 (診断・整形・変換・bindgen)、
  FEAT-0307 (健全性の修正・ライブラリとテストの v2 への移行・版上げ)。BUG-0050・BUG-0072〜BUG-0076・BUG-0080〜BUG-0086・BUG-0111・
  BUG-0114・BUG-0117・BUG-0120〜BUG-0123 を直した。Phase 1-4 で起票して v0.1.X に残したバグは BUG-0112 (Core の `let x = e in x`)・BUG-0113 (積の合流の欄)・
  BUG-0115 (注釈のないラムダの仮引数が基の型になる)・BUG-0116 (終わらない型の計算が E1220 になるのが遅い)・BUG-0124 (消去された変数での場合分けが E0304 を 2 回報告する)。
- 位置づけ: [12-cirkalang.md](../12-cirkalang.md) §9.1 の「v0.1.0 の構文」と、その設計判断・未決事項の結論を確定したもの。
  設計判断は [00-overview.md](../00-overview.md) の ADR-151〜ADR-179 (Phase 1-4 の判断は ADR-169〜ADR-179。設計判断の本文は §9.1 の設計判断 34〜45)。

> v0.1.0 のリリースの後の追加 (`export "C" fn`) は、差分として [spec-v0.1.1.md](spec-v0.1.1.md) に書く。

v0.1.0 は CirkaLang の第二段階の最初の版である。目的は二つある。

1. **表層構文を v2 の構文 (AI-First 構文) にし、既定にする。** ブロックは `{ … }`、並びは `;` で区切り、字下げは意味を持たない。
   予約語と記号は意味ごとに分ける (`fn`・`match`・`erased`/`lin`/`many`・`[implicit a : K]`・`refined(x : A | p)`・`===`)。
   人と AI が、字下げや記号を読み違えずにコードを読み書き (生成・修正) できることをねらう。
2. **洗練型と契約の健全性を確定する。** 関数の値・データ型の引数・トレイトの多相・型の別名を通して、示していない洗練が通る穴を
   ふさぎ (§4.8)、事前条件の扱いを決める (§4.9)。

意味 (型システム・評価・メモリ管理) は第一段階の最後の版 v0.0.7 の言語を引き継ぎ、v0.0.7 の構文は legacy のモードで読める (§9)。
この文書は v0.1.0 の言語を単独で定める。規則はここに書き、ライブラリの API の一覧などの細部だけを各版の仕様書 ([spec-v0.0.1.md](spec-v0.0.1.md)
〜 [spec-v0.0.7.md](spec-v0.0.7.md)) に委ねる。例は v2 の構文で書く。この文書が定めるのはコード・位置・規則で、診断の文言ではない (文言は版の間で改めることがある。v2 のファイルの
文と案内は v2 の言葉で書く: §7.5)。

## 0. 変更の一覧

v0.0.7 の言語に対する変更。「非互換」は v0.0.7 で通ったプログラムが通らなくなりうるもの。

| 節 | 内容 | チケット |
|----|------|----------|
| §1.2 | 構文のモード `--syntax=legacy\|v2` と `cirka.toml` の `syntax`。**既定は v2** (非互換: v0.0.7 のソースは `syntax = "legacy"` が要る) | FEAT-0303・0307 |
| §1.3・§1.4 | `edition = "0.1.0"` (完全一致)。ライブラリを v2 で書く | FEAT-0307 |
| §2〜§4.4 | v2 の字句と文法。v2 では型変数をすべて宣言し、`impl` の `implicit` の変数は多重度 0 (実行時に渡す変数は `many`) | FEAT-0304・0305・0306、BUG-0072 |
| §4.5 | 変数の組への `match` は節と同じ多列の照合。`partial` な関数の `match` の欠けた場合は `panic` (非互換: 型の推論が変わる場合がある) | FEAT-0305 |
| §4.8 | 洗練の比べ方: 関数の型の中は厳密、データ型と `IO` などの引数は変性、トレイトの制約の型変数は基の型、型の別名は展開 (自身の洗練に展開されつづける別名は E1220)、関数の値には強制子 (非互換: 示していない洗練を通していたプログラムが E1200・E0501 になる) | BUG-0074・0080・0081・0082 |
| §4.8.2 | 洗練はインスタンスの解決に関わらない。インスタンスを選ぶ型の洗練は E1263 (非互換) | BUG-0114・BUG-0121 |
| §4.7・§4.9 | v2 の `requires` は関数全体の事前条件。尺度の検査は、示せなければ仮引数の洗練 (事前条件を含む) を、すべての再帰呼び出しがそれを満たすときだけ仮定する (受け付けるプログラムが増える)。関数型の変数の適用は結果の洗練を仮定する。消去される引数の検査を持ち上げる (非互換: 実行されえない印は E0501) | FEAT-0305・0307、BUG-0075 |
| §4.10・§4.11 | 関数の型は宣言の順によらない (E1123)。型を実行時に渡す適用は E1240 (非互換) | FEAT-0305、BUG-0076 |
| §5.3 | `exit` の 0〜255 の外の終了コードは 255 (v0.0.7 は下位 8 ビット) | BUG-0050 |
| §7・§8 | `--error-format=json`、書き誤りの案内、E1011、v2 の表記の診断。`cirka fmt`・`--to-v2`・`cirka bindgen --syntax=v2` | FEAT-0306・0307 |

## 1. ソース・モジュール・パッケージ

### 1.1 ソースとモジュール

- ソースは UTF-8 のテキストで、拡張子は `.cirka`。1 ファイル = 1 モジュール。モジュール `A.B` はソースルートの `A/B.cirka` に置く。
  ソースルートは入力ファイルのあるディレクトリ (パッケージでは `src/`) とライブラリ (§1.4)。
  ファイルのパスは、ソースルートから下の各要素がモジュール名と **大文字と小文字まで完全に一致する** ときだけ一致する。
  **どのファイルシステムでも同じ** で、大文字と小文字を区別しない macOS・Windows でも `linalg.cirka` は `Linalg` ではない (BUG-0179)。
  1 ファイルは 1 モジュール: 同じファイル (正規化したパス) は 1 つのモジュール名でしか読めない (BUG-0179)。
  import の連鎖が、読み込み中のモジュールのファイルに戻れば循環として E1105 (自分自身の import もこれ)。
  循環なしに別の名前で二度たどり着けば (シンボリックリンク、重なったソースルート: 入力のディレクトリ `src/App` と `-L src` が
  `Util` と `App.Util` の両方で同じファイルに届く、など)、「ファイルは既にモジュール `A` として読み込み済みで、`B` にもなれない」として E1105。
  別の型として二重に読むと `Util.T` と `App.Util.T` が食い違うので、拒否する。
  限界: 読み出し権限のないディレクトリ (実行権限だけ) は一覧にできず、その中は大文字と小文字を確かめない。
  名前は Unicode の正規化をせずバイト単位で比べるので、非 ASCII のモジュール名はファイル名と同じ正規化形で書く (BUG-0189)。
- `module A.B;` は最初の宣言 (ほかの宣言の後は E1003)。省略するとファイル名 (入力ファイルは `Main`)。書くならパスと一致する (違えば E1104)。
- `import` は `module` の後、ほかの宣言の前に書く (E1003)。`import A.B;` は公開名をすべて取り込む。`import A.B (x, T, (+), borrow);` は
  並べた名前だけを修飾なしで取り込み (`()` は空の並び。ない名前は E1101、非公開の名前は E1106)、ほかの公開名も `A.B.y` で使える。
  `import A.B as C;` は修飾名 `C.x` だけで見せ (修飾なしと `A.B.y` は隠す。別名の誤りは E1120)、並びと一緒なら並べた名前は修飾なしでも使える。
- 名前の衝突は使った所でだけ曖昧 (E1102) になり、修飾名で区別する。循環 import は E1105。`Prelude` は暗黙に import され、
  `import Prelude (…);` と書くとその並びに限る (`as` を付けると修飾が要る)。
- トップレベルの宣言は既定で公開 (`private` はモジュールの中だけ)。入口は入力ファイルのモジュールの `main` で、型は `IO ()` か、
  能力の引数を並べた `Cap k1 -> … -> Cap kn -> IO ()` (`fn main(fs : Cap FileSystem) -> IO () do { … }`。§4.13)。

### 1.2 構文のモード

コンパイラは v2 (この文書の §2・§3。既定) と legacy (v0.0.7 の構文。§9) の 2 つの構文を読む。構文はモジュールごとに 1 つで、
(1) フロントエンドのフラグ `--syntax=legacy|v2` (ビルドするパッケージか単一のファイルのプログラムのモジュールに効く)、(2) その
パッケージの `cirka.toml` の `[package] syntax`、(3) 既定の `v2` の順に、先のものを優先して決める。

- 依存するパッケージはそれぞれの `cirka.toml` の `syntax` (なければ既定) で読む。`--syntax` は依存に効かない。ライブラリは常に v2。
- ファイルの頭のコメント (`-- syntax: v2` など) は読まない (テストの仕組みだけが使う)。
- 2 つの構文は同じ AST を作る。推敲 (型検査) 以降の段は構文を知らず、同じプログラムを同じ Core・MIR・LLVM IR にする。構文で変わるのは、
  名前解決の 2 点 (型の中の束縛されていない小文字の名前を暗黙引数にするか報告するか (§4.4)、`impl` の変数の多重度と見える範囲
  (§4.2)) と、診断の表記と案内の文言 (§7.3・§7.5) だけである。読むモードと違う構文のファイルは E1011 (§7.4)。

### 1.3 パッケージ (`cirka.toml`)

```toml
[package]
name = "hello"
version = "0.1.0"
edition = "0.1.0"
syntax = "v2"                  # 省略すると v2。v0.0.7 の構文のソースは "legacy"

[dependencies]
util = { path = "../util" }
```

- `cirka build|run|check|test` にディレクトリか `cirka.toml` を渡すとパッケージとしてビルドする。ソースは `src/`、入口は `src/Main.cirka`。
  `src/Main.cirka` のないパッケージはライブラリで、`check`・`test` は `src/` のすべてのモジュールを対象にし、`build`・`run` は E1107。
- `name` と `edition` は必須。`edition` は `"0.1.0"` と完全に一致しなければならない。ほかの値は「edition `0.0.7` is not supported
  (this compiler implements `0.1.0`)」(E1001) で、案内は `edition = "0.1.0"` に改めることと、v0.0.7 の構文のソースなら `syntax = "legacy"` を
  加えることを示す。`syntax` は `"legacy"` か `"v2"`。`version` は記録するだけ。ほかのキーと節は誤り。
  `cirka.toml` の誤りは E1001 で、メッセージの頭にそのパスを付ける (読めなければ E1104)。
- 名前空間はパッケージ名のパスカルケース (`math-tools` → `MathTools`)。依存されるパッケージのモジュールはその下に置き
  (`src/Util/Strings.cirka` は `Util.Strings`)、外のモジュールはほかのパッケージから見えない。`import` できるのは自分のパッケージ・
  `[dependencies]` のパッケージ・ライブラリだけ (依存の依存は E1119)。依存の循環・名前の不一致・同名の別のパッケージは E1118。

### 1.4 ライブラリ

コンパイラに付属するライブラリ `lib/cirkalang/` は v2 で書き、利用者のモードによらず v2 で読む (`LIBRARY_SYNTAX = V2`)。v0.0.7 の
legacy のライブラリは `cirka fmt --to-v2` で変換し (§8.3)、bindgen の出力の `Vulkan.Sys` は `cirka bindgen --syntax=v2` で作り直した (§8.4)。
モジュール (28 ファイル) は `Prelude`・`Foreign`・`Data.*` (`Nat` `Fin` `Vect` `Array` `Array.Unboxed` `Vec` `String` `Borrow` `Region`
`Lazy`)・`Std.*` (`IO` `Fs` `Env` `Process` `Time` `Thread` `Async` `Net` `Os` `Math` `Random` `Effect` `Session`)・`Linalg`・`Vulkan`・`Vulkan.Sys`。

- `prim` 宣言と `trusted` はライブラリの中だけで書ける (ほかは E1009)。
- ライブラリの証明義務はライブラリのテストで示し、利用者のコンパイルでは調べない (`--libraries=trust`、既定)。`--libraries=verify` で
  調べる (`trusted` の結果の義務を除く)。`total` の宣言と型の中の関数の全域性は利用者のコンパイルでも調べる。
- Prelude の `show` (`String` と `List`) は出力の長さに比例する時間で動く (BUG-0111、v2 の Prelude で直した)。
- `String` は UTF-8 であることを保証しない (`IO.getLine` は行のバイトをそのまま返す)。`String` の `show` は UTF-8 の正しい符号点を
  そのまま (`"` `\` と改行・タブ・復帰はエスケープして) 書き、正しくない列は、その最大の部分 (正しい列の始まりになる最長のバイト列。
  少なくとも 1 バイト) ごとに U+FFFD を 1 つ書いて、続くバイトから読み直す (BUG-0123。Unicode の推奨の方法で、Rust の
  `String::from_utf8_lossy` と同じ)。正しくないのは、どの列も始めないバイト (継続バイト 80〜BF と C0・C1・F5〜FF)、足りないか文字列の終わりで切れた継続バイト、
  冗長な形 (E0 80〜9F・F0 80〜8F)、サロゲート (ED A0〜BF)、U+10FFFF より大きい値 (F4 90〜BF)。リテラルは任意のバイトを
  書けない (`\xNN` は U+00NN) ので、書き戻せる形にはしない。`putStr` などほかの操作はバイトをそのまま扱う。

## 2. 字句

v2 のソースは ASCII の記号だけで書く。

| 種類 | 規則 |
|------|------|
| 空白・改行 | トークンの区切りだけ。字下げは意味を持たない |
| タブ | E1001「tabs are not allowed in the v2 syntax」(コメントとリテラルの中も。ファイルに 1 つだけ報告し、最初のタブの並びを示して、ほかの並びの数を注に書く) |
| コメント | `--` から行末 (`-->` のように記号が続くものは演算子)。ブロックコメントはない: `{-` 〜 `-}` と `/*` 〜 `*/` は、それぞれ 1 つの E1001 として読み飛ばす (`{-1}` は負の数のブロック) |
| 識別子 | 小文字 `[a-z_][A-Za-z0-9_']*` (単独の `_` は除く)、大文字 `[A-Z][A-Za-z0-9_']*` (型・構築子・モジュール)、修飾名 `A.B.x`・`A.B.C`・`A.B.+` |
| 演算子 | `[!#$%&*+./<=>?@\^\|\-~:]+` のうち予約記号でないもの。`:` で始まる演算子は構築子。`/*` か `*/` を含む演算子は E1001 (ADR-164) |
| 予約記号 | `:` `=` `=>` `->` `\` `\|` `<-` `@` `?` `===`、`(` `)` `[` `]` `{` `}` `,` `;` `` ` `` |
| `ω` | E1001 (`many` と読んで続ける) |
| 数のリテラル | 整数 `123`・`1_000`・`0xFF`・`0b1010`・`0o17`、浮動小数 `1.5`・`2e10`・`1.0e-3` (小数点の両側に数字が要る) |
| 文字・文字列 | `'a'`・`"…"`。エスケープは `\n` `\t` `\r` `\0` `\\` `\'` `\"` `\x41` `\u{3042}` |
| ホール | `?name` (目標の型と文脈を示して止まる。E1211) |

### 2.1 予約語

| 種類 | 語 |
|------|----|
| 予約語 (両方の構文) | `module` `import` `data` `where` `let` `in` `case` `of` `if` `then` `else` `do` `private` `infix` `infixl` `infixr` `prim` `total` `partial` `covering` `trusted` `trait` `impl` `mutual` `deriving` `decreasing` `rewrite` `requires` `ensures` `invariant` `with` |
| 予約語 (v2 だけ) | `fn` `match` `erased` `lin` `many` `implicit` `refined` `effect` `extern` `struct` `union` `enum` `borrow` `borrowIO` |
| 文脈の語 (ほかの所では名前) | `as` (`import` と借用)、`link` `type` `const` `packed` (`extern` のブロック)、`test` `tests` (宣言の頭) |

- `where` `case` `of` `then` は v2 の文法に現れないが、予約して legacy の書き方を案内する (§7.3)。
- `borrow`・`borrowIO` は `fn` の宣言の名前と `import` の並びの名前にも書ける (ADR-168)。修飾名 `M.borrow` は予約語でない。
- 宣言する名前に予約語を書くと E1002 (案内「`match` is a keyword of the v2 syntax: choose another name (for example `matchOf`)」)。

## 3. 構文 (EBNF)

記法: `{ x }` は 0 回以上、`[ x ]` は省略可、`"…"` は字句、`(* … *)` は注。`UName`・`LName`・`ModName`・`QName` (修飾名を含む
識別子)・`QUName`・`Op`・`ConOp` (`:` で始まる演算子)・`Int`・`Float`・`Char`・`String`・`Hole` は §2 のトークン。
単独の `;` はどこでも読み飛ばす。

```ebnf
(* モジュール *)
module      = [ "module" ModName ";" ] { import } { decl } ;
import      = "import" ModName [ "as" ModName ] [ "(" [ importName { "," importName } ] ")" ] ";" ;
importName  = LName | UName | "(" Op ")" | "borrow" | "borrowIO" ;

(* 宣言 *)
decl        = { modifier } declBody ;
modifier    = "private" | "total" | "partial" | "covering" | "trusted" ;
declBody    = fnDecl | dataDecl | traitDecl | implDecl | effectDecl | externBlock | testDecl
            | "tests" "{" { decl } "}"
            | ( "infix" | "infixl" | "infixr" ) Int fixOp { "," fixOp } ";"
            | "prim" ( LName | UName | "(" Op ")" ) ":" expr ";" ;

fnDecl      = "fn" fnName [ "[" [ bitems ] "]" ] "(" [ params ] ")" [ "->" expr ]
              { "requires" "(" expr ")" | "ensures" "(" ensuresArg ")" | "decreasing" "(" expr ")" }
              ( body | ";" ) ;
fnName      = LName | "(" Op ")" | "borrow" | "borrowIO" ;
params      = param { "," param } ;
param       = [ mult ] binder ":" expr          (* 名前の付いた仮引数 *)
            | binder                            (* impl のメソッドの仮引数 (型はトレイトから) *)
            | [ mult ] expr                     (* 型だけの仮引数: 本体のない fn (名前だけなら型と読む) *)
            | "..." ;                           (* extern の関数の可変長部 *)
ensuresArg  = binder "=>" expr | expr ;
bitems      = bitem { "," bitem } ;
bitem       = ( "implicit" | mult ) binder ":" expr
            | opExpr ;                          (* 制約 *)
mult        = "erased" | "lin" | "many" ;
binder      = LName | "_" ;

dataDecl    = "data" UName [ "(" [ tparams ] ")" ] [ "->" expr ]
              [ "deriving" "(" [ QUName { "," QUName } ] ")" ] "{" { con } "}" ;
tparams     = tparam { "," tparam } ;
tparam      = mult LName ":" expr | LName [ ":" expr ] ;
con         = [ "private" ] conName { "," conName } ":" expr { "invariant" "(" expr ")" } ";"
            | [ "private" ] conName { atom } ";" ;
conName     = UName | "(" ConOp ")" ;

traitDecl   = "trait" UName [ "[" [ bitems ] "]" ] [ "(" [ tparams ] ")" ] "{" { decl } "}" ;
implDecl    = "impl" [ "[" [ bitems ] "]" ] opExpr "{" { decl } "}" ;
effectDecl  = "effect" UName [ "(" [ tparams ] ")" ] "{" { decl } "}" ;
testDecl    = "test" String [ "(" [ params ] ")" ] body ;

externBlock = "extern" String { "link" String } "{" { externItem } "}" ;
externItem  = "fn" LName [ "[" [ bitems ] "]" ] "(" [ params ] ")" "->" expr [ "=" String ] ";"
            | "type" UName [ "=" expr ] ";"
            | "const" UName ":" expr "=" ( [ "-" ] ( Int | Float ) | String ) ";"
            | "enum" UName ":" opExpr "{" { UName "=" [ "-" ] Int ";" } "}"
            | [ "packed" ] "struct" UName "{" { LName ":" expr ";" } "}"
            | "union" UName "{" { LName ":" expr ";" } "}" ;

(* 式。型も式である *)
expr        = lambda
            | "[" [ bitems ] "]" "->" expr      (* 暗黙の仮引数とインスタンス引数 *)
            | "(" [ mult ] binder ":" expr ")" "->" expr
            | arrow ;
lambda      = "\" lamBinder { "," lamBinder } "=>" expr ;
arrow       = opExpr [ "===" opExpr ] [ "->" expr ] ;
opExpr      = [ "-" ] operand { BinOp operand } ;
operand     = app | closed | lambda ;           (* lambda は列の最後のオペランド *)
closed      = block
            | doBlock
            | "if" "(" expr ")" body { "else" "if" "(" expr ")" body } "else" body
            | ( "match" | "with" ) opExpr "{" [ alt { ";" alt } [ ";" ] ] "}"
            | "rewrite" opExpr block
            | ( "borrow" | "borrowIO" ) atom "as" LName [ "in" LName ] body ;
alt         = pat "=>" expr ;
body        = block | doBlock ;
block       = "{" { "let" letBind ";" } expr [ ";" ] "}" ;
letBind     = [ mult ] LName [ ":" expr ] "=" expr ;
doBlock     = "do" "{" stmt { ";" stmt } [ ";" ] "}" ;
stmt        = LName "<-" expr [ "?" ]
            | pat "<-" expr { "|" pat "=>" expr }
            | "let" letBind
            | expr [ "?" ] ;
app         = atom { atom } ;
atom        = QName | literal | Hole | "_" | "Type" | "LType"
            | "(" ")" | "(" expr ")" | "(" expr ":" expr ")" | "(" expr "," expr { "," expr } ")"
            | "(" Op ")" | "(" BinOp opExpr ")" | "(" expr BinOp ")"
            | "[" [ expr { "," expr } ] "]"
            | "refined" "(" LName ":" expr "|" expr ")" ;
lamBinder   = binder | "(" [ mult ] binder ":" expr ")" ;
literal     = Int | Float | Char | String ;
BinOp       = Op | "`" QName "`" ;
fixOp       = Op | "`" ( LName | UName ) "`" ;

(* パターン *)
pat         = conPat { ( ConOp | "`" QUName "`" ) conPat } ;
conPat      = QUName { apat } | apat ;
apat        = LName | "_" | QUName | literal | "-" ( Int | Float )
            | "(" ")" | "(" pat ")" | "(" pat "," pat { "," pat } ")"
            | "[" [ pat { "," pat } ] "]" ;
```

- `[` で始まる式は、`[` の次が `implicit`・多重度の語か、対応する `]` の直後が `->` のとき暗黙の仮引数の並び、ほかはリスト。
- `(` と多重度の語と `x :` で始まる形は、`)` の後に `->` があれば依存関数型の束縛子、なければ注釈 `(x : A)` (多重度を書いた注釈は E1002)。
- `(- e)` は符号反転で、右の切断ではない。`(-)` は演算子そのもの。
- 仮引数の `refined(x : A | p)` は名前が `x` の仮引数になる。型の中の `refined(x : A | p) -> B` も `B` で `x` を束縛する。
- `}` で閉じる形 (`closed`) は演算子のオペランドにはなれるが、適用の引数にはなれない (括弧で囲む)。

### 3.1 演算子の優先順位

| 優先順位 | 演算子 | 結合 |
|----------|--------|------|
| (最も強い) | 適用 `f x` | 左 |
| 9 | `.` / `!` (`Data.Array`) | 右 / 左 |
| 7 | `*` `/` `%` `*.` `/.` | 左 |
| 6 | `+` `-` `+.` `-.` `++`、前置の `-` (`negate`) | 左 |
| 5 | `::` | 右 |
| 4 | `==` `/=` `<` `<=` `>` `>=` `==.` `<.` `<=.` `>.` `>=.` | なし |
| 3 | `&&` | 右 |
| 2 | `\|\|` | 右 |
| 1 | `>>=` `>>` | 左 |
| 0 | `$` | 右 |
| — | `===` | なし (連ならない) |
| (最も弱い) | `->` | 右 |

- 優先順位 (0〜9) と結合は `infix`・`infixl`・`infixr` の宣言で決まる (表は `Prelude` と `Data.Array` の宣言)。宣言のない演算子は `infixl 9`。
- `===` (命題の等しさ) はすべての演算子より弱く、`->` より強い (Lean 4 の `=` と同じ位置)。両辺は演算子の列。`a === b === c` は
  E1002「`===` does not chain」。`=` は定義と束縛だけに使う (述語や型の中の `=` は E1002 で `===` を案内する)。
- ラムダは右にできるだけ伸び、演算子の列の最後のオペランドになる (`m >>= \x => f x >>= g` の `\x` の本体は `f x >>= g`)。

### 3.2 AST との対応

v2 のパーサは legacy のパーサと同じ AST を作る。次の表の左右は同じ AST になる (右は legacy の構文での書き方)。

| v2 | legacy の同じ形 |
|----|-----------------|
| `fn f[implicit a : T, C a](x : A, lin y : B) -> R { e }` | `f : {a : T} -> C a => (x : A) -> (1 y : B) -> R` と `f x y = e` |
| `fn n() -> Int { 1 }` | `n : Int` と `n = 1` |
| `fn f(x : A) -> R requires (p) { e }` | legacy に同じ形はない (AST は消去される暗黙の仮引数 `requires$ : {u$ : () \| p}` を持つ。§4.9.1) |
| `ensures (r => q)`・`decreasing (m)` | `ensures \r => q`・節の後の `decreasing m` |
| `{ let x = a; let y = b; e }`・`match e { P => a; Q => b }` | `let x = a; y = b in e`・`case e of { P => a; Q => b }` |
| `borrow x as a { e }`・`borrow x as a in r { e }` | `borrow x (\_, a => e)`・`borrow x (\r, a => e)` |
| `refined(x : A \| p)`・`a === b` | `{x : A \| p}`・`a = b` |
| `[implicit a : Type, C a] -> B` | `{a : Type} -> C a => B` |
| `(erased x : A) -> B`・`(lin x : A) -> B`・`(many x : A) -> B` | `(0 x : A) -> B`・`(1 x : A) -> B`・`(ω x : A) -> B` |
| `data T(a) { C a; D; }`・`data T(a : Type) -> Type { C : a -> T a; }` | `data T a = C a \| D`・`data T (a : Type) : Type where C : a -> T a` |
| `trait Ord[Eq a](a : Type) { … }` | `trait Eq a => Ord (a : Type) where …` |
| `impl[implicit a : Type, Show a] Show (List a) { … }` | `impl {a : Type} -> Show a => Show (List a) where …` (多重度は §4.2) |
| `extern "C" link "m" { fn f(A, ...) -> R = "sym"; }` | `extern "C" link "m" where "sym" f : A -> ... -> R` |

### 3.3 構文の規則

1. **適用は並置。** `f(x, y)` は `f` を組に適用する (E1200 で `f x y` を案内)。括弧の仮引数の並びは宣言の頭にだけある。`impl` の頭は型の式。
2. **`;`。** ブロックで終わらない宣言と項目は `;` で終える。宣言のブロック (`data`・`trait`・`impl`・`effect`・`extern`・`tests`) では
   最後の項目の `;` を省ける (`data T { A; B }`)。トップレベルでは省けない。項目の間の `;` がなければ E1002。
3. **仮引数。** 本体のある `fn` の仮引数にはすべて名前と型を書く (使わない仮引数は `_ : A`。名前か型だけなら E1005)。本体のない `fn`
   (トレイトのメソッド・`effect` の操作・extern の関数) は型だけでもよく、名前だけの仮引数は型と読む (`lin a` は `(lin _ : a)`)。
   `impl` のメソッドは型も多重度も書かない (`fn drop(x) { e }`。型はトレイトから): 仮引数に型・多重度・角括弧を書くと E1005、
   結果の型を書くと E1006。`-> R` のない `fn` は `impl` のメソッドだけ (ほかは E1005)。
4. **角括弧。** `fn` と型の角括弧には束縛子 `implicit x : K` (`erased`・`lin`・`many` も) と制約 `C a` を書く (`x : A` だけは E1002)。`[]` は空。
   `trait` の角括弧はスーパートレイトの制約だけ (束縛子は E1006)。`impl` の角括弧は変数と制約で、`lin` は E1006。最後の `,` は E1002。
5. **ブロックは純粋。** `{ let …; e }` の値は最後の項目で、ほかの項目は `let` だけ (E1002)。動作の並びは `do { … }`。本体が 1 つの `do`
   なら外側のブロックを省く (`fn main() -> IO () do { … }`。テスト・借用・`if` の枝も同じ)。`let` は変数だけを束縛し (局所の関数は
   `let f = \x => e;`)、`let mut` は E1002。
6. **`if (c)`** の括弧と `else` は必須 (E1002)。条件が `===` なら E1002 (`==` を案内)。
7. **`data`。** `deriving (…)` は頭に、構築子のブロックの前に書く。構築子はフィールドの形 `C a b;` か型の形 `C : A -> T;` で、`C, D : T;` も
   書ける。`->` の型がなく全部がフィールドの形なら、宇宙を推論する短い形。型の形と混ぜるとフィールドの形は `C : a -> b -> T p1 … pn` に
   なる。添字のある `data` (`-> (erased n : Nat) -> Type`) のフィールドの形は構築子ごとに E1002。`invariant (p)` は型の形の構築子の
   最後のフィールドを洗練する。
8. **extern。** シンボル名は `= "sym"`、可変長部 `...` は仮引数の並びの最後。extern の関数は結果の型を書き、本体を持たない (E1007)。
9. **修飾子** は順序を問わない。同じものを 2 度書くこと、全域性の語を 2 つ書くこと (`total partial`) は E1005。`total`・`partial`・
   `covering`・`trusted` は `fn` にだけ付く (E1005)。`impl` は `private` にできない (E1006)。`module`・`import`・結合の宣言・`prim` は `;` で終える。
10. **入れ子は 256 段まで** (E1010)。誤りは宣言とブロックの項目ごとに回復して読み続ける。ブロックの中の宣言は E1003。
11. **`match` の選択肢** は `P => e` を `;` で区切る。`->` は E1002 (`=>` を案内)、`y : ys` は E1002 (`::` を案内)。
12. **借用** `borrow x as a { e }`・`borrow x as a in r { e }` の領域 `r` は多重度 0 (§4.12)。`in _` は E1002。モジュールが `fn borrow` を
    定義するか import すると、そのモジュールの糖衣はその関数を呼ぶ (ADR-168)。
13. **`ensures (r => p)`** は結果を `r` と名付ける (`ensures (\r => p)`・`ensures (isSorted)` も書ける)。結果の型は `\(r : R) => p` で書き
    (固定の名前 `result` はない)、`ensures ((r : R) => p)` は E1002。`requires (p)`・`invariant (p)` は束縛子のない `Bool` の述語。
    `decreasing` は関数に 1 つで、本体のない関数には書けない (E1005)。
14. **制約の記法は角括弧だけ** (未決事項 8)。型の中の `C a => T`・`(C a, D b) => T` (左辺が大文字の名前の適用かその組) は E1002 (制約は角括弧で書く) で、書き換えた `[C a] -> T` を案内し提案する (提案を当てると同じ AST になる)。
    小文字の `x => e` は `\x => e` を案内する。スーパートレイトは `trait Ord[Eq a](a : Type)`。
15. **`effect` の操作** は角括弧を取らない (E1122)。仮引数の名前はラベルで型に入らず、後の型で使うと E1122。本体、仮引数の多重度と
    `refined(…)`、操作に付けた `private` (`private effect` は書ける)・`total`・`partial`・`covering`・`trusted`、名前の重なる操作も E1122。

### 3.4 導入しない形

| 形 | 扱い |
|----|------|
| 括弧の呼び出し `f(x, y)` | 組への適用のまま (E1200 で `f x y` を案内) |
| 単一の式の関数 `fn f(x : A) -> B = e;`・`fn … = do { … }` | E1002「the body of a function is a block」・`=` を除く案内 |
| 複数の名前の仮引数 `fn f(x, y : A)`・`fn f(x y : A)` | E1005 (「the parameter `x` needs a type」・「a parameter names one variable」) |
| 型の中の複数の束縛子 `(x y : A) -> B`・`(x : A, y : B) -> C`・`[implicit a b : Type]` | E1002 (`(x : A) -> (y : B) -> C` を案内) |
| 型変数の略記 `[implicit a]` (未決事項 19) | E1002 (案内「write `implicit a : Type`, or `implicit a : _` to infer the sort」。`erased a`・`many a` も同じ) |
| 複数の名前のシグネチャ `fn put, replace(…)` | E1002「a `fn` declares one function」 |
| 等式の並び (複数の節) | `match` で書く (§4.5) |
| ブロックコメント | E1001「block comments are not part of the v2 syntax」(`--` の行コメントへの書き換えを提案する) |
| `\x -> e`・`\|x\| e`、`mutual`、局所の `where` | E1002 (ラムダは `\x, y => e`)、E1004、E1002 (`let` を案内) |

## 4. 型システム

### 4.1 内部表現 TT と型検査

推敲器 (エラボレータ) は AST を依存型付きの内部言語 **TT** にして検査する。

```
t, A, B ::= x | c (大域名・構築子・データ型) | Type | LType
          | (π x : A) -> B | \(π x : A) => t | t u | let π x : A = t in u
          | case t as x return B of { C ys => u; … ; _ => u } | literal | prim op | ?m (メタ変数)
π       ::= 0 | 1 | ω
```

- 定義的等価性は NbE で判定する (δ・β・ι・ζ とリテラルのプリミティブ演算。η は関数型だけ)。大域定義は要るときにだけ展開し、
  単一化は高さの高い定義から展開する (ADR-155)。検査は双方向で、暗黙引数と `_` はメタ変数をパターン単一化で解く (解けなければ E1210)。
- 型検査中の評価は燃料 (1,000,000 ステップ) で打ち切る (E1220)。ホール `?x` は E1211 で目標の型と文脈を示す。
  燃料は定義ごとに与え、大域定義の展開 1 回に 1 使う (場合分けの選択とリテラルのプリミティブ演算は数えない)。
- 型検査は、型が依存する計算だけを行う (BUG-0250、ADR-322)。推敲器は `let` の値・`match` の被検査項・依存型の関数の引数を評価し、
  TT Lint はすべての引数を評価するが、そこで大域定義かプリミティブを頭に持つ被検査項に出会った場合分けは、被検査項を簡約せずに止まった
  まま残す。簡約するのは、型が要求する所 (変換 (定義的等価性の判定)・弱頭部正規形・洗練の探索・パターン照合の添字・全域性と洗練の検査器の評価) で、
  そこでは止まった場合分けも被検査項を展開して選び、展開の中は以前と同じに評価する。だから、テストや `main` の閉じた引数の呼び出し
  (`if (play g 400 == g)`、閉じた値の `a && b`) は型検査中に走らず、検査の費用は開いた引数の同じ呼び出しと変わらない。型が依存する計算は
  以前と同じに行い、燃料を超えれば E1220 になる。
- 定義的等価性 (単一化が等しいとする値の組) は以前と同じである。展開の外の評価が以前と違う値を作るのは、閉じた呼び出しの上で止まった
  場合分けだけで、値を比べたり形を調べたりする所はどれも、比べる前にそれを選んで以前の値にする: 弱頭部正規形と展開 (単一化の遅延 δ 簡約)、
  一つの変数の上で止まった二つの場合分けの比較 (選択肢を要求のもとで読み戻し、中の閉じた場合分けを選ぶ)、メタ変数の解の読み戻し、
  `rewrite`・`with` の部分項の探索 (`normalize_folded`)、前提条件の認識 (`{0 r : if c then {u : () | p} else ()}`) である
  (BUG-0250 の第 2 回)。同じ閉じた呼び出しの上で止まった二つの場合分けも、選択肢を比べずに先に選ぶ。選択肢を比べるのは変数の上で止まった
  場合分けだけなので、閉じた呼び出しが選ばない選択肢は以前と同じに評価しない (第 3 回)。値を項に読み戻す所 (`Ev::quote`: 推論した暗黙の引数とインスタンスの引数の解をプログラムに入れる所・型と条件の表示・鍵) も、
  止まった場合分けを選んでから読み戻す (第 4 回)。だから、出力のプログラムと診断の文面は BUG-0250 の前と同じで、診断は閉じた条件を
  評価した形 (`False`、`65536 <= 65535`) で示す。ただし値の鍵 (検査器が同じ値に同じ SMT の項を使うための表) は、燃料を使わず
  止まった場合分けをそのまま読み戻して作り、読み戻しが値の位置に `Error` を含む値は共有しない (第 5・6 回。燃料が尽きて `Error` になった別々の値を
  同じ項にしない)。
- 宇宙は `Type` と `LType` で、`Type : Type`・`LType : Type`・`Type ⊑ LType`。宇宙の階層はない (§12)。

### 4.2 多重度 (QTT) と暗黙引数

多重度は半環 {0, 1, ω} (`0 + π = π`、`1 + 1 = ω`、`0 · π = 0`、`1 · π = π`、`ω · ω = ω`) で、v2 では `erased` (0。消去され実行時に
存在しない)・`lin` (1。ちょうど 1 回使う)・`many` (ω) と書く。

| 書き方 | 多重度 | 渡し方 |
|--------|--------|--------|
| `(x : A)` | ω (`A` が宇宙 `Type`・`LType`・`… -> Type` なら 0) | 明示 |
| `(erased x : A)`・`(lin x : A)`・`(many x : A)` | 0・1・ω | 明示 |
| `[implicit a : K]`・`[erased a : K]` | 0 | 暗黙 (単一化で解く) |
| `[lin x : K]`・`[many n : K]` | 1・ω | 暗黙。実行時に値を渡す (`lin` は 1 回だけ使う) |
| `[C a]` | ω | インスタンス引数 (辞書。§4.6) |
| `let x = e` | `e` の型が `LType` なら 1、そうでなければ ω (`let erased`・`let lin`・`let many` で明示) | — |

- 変数の出現は 1 と数える。`f a` で `f : (π x : A) -> B` なら `a` の使用量を π 倍する。型の位置の出現は 0。構築子の引数は、構築した値の
  使用量で数える。束縛子 `π x` の本体での使用量 ρ は、π が 0 か 1 なら ρ = π、ω なら任意。消去された変数を実行時に使うと E0304。
- **資源を持たない型** (`Int` `UInt` `Float` `Char` `String` と、実行時のフィールドがすべて資源を持たない `Type` のデータ型) の値は、
  ω の引数でも 1 倍と数え、線形な束縛子でも何回使ってもよい。
- π = 1 で ρ = 0 は、捨ててよい型 (§4.3) なら許す (Weaken-Drop)。分岐ごとに使用量の違う線形な変数は、少ない枝で捨てられるときだけ
  許す (E0306)。ラムダが捕らえる変数の使用量はラムダの使用量倍になる (E0305)。型を書かないラムダの束縛子 (`\x => e`) は ω で、
  その型が線形になれば E0301 (`\(lin x : A) => e` と書く)。
- **`impl` の変数** (BUG-0072・BUG-0120、未決事項 19): v2 では `implicit a : K` と `erased a : K` は 0 (種によらない。`erased` と同じ意味)、
  `many n : K` は ω (実行時に値として渡す。`impl[many n : Int, implicit a : Type, Storable a] Storable (CArray n a) { … }`)。`lin` は E1006。
  種が型の変数に `many` を書くと E1240 (宣言の所。種を `_` と書いても、頭から種が分かれば同じ)。消去される変数をメソッドが実行時に使うと
  E0304 で、案内は `many` での宣言の仕方を示す。消去された変数から推論した、実行時に渡す暗黙の引数 (`[many k : Int]`) も同じ E0304
  (内部エラーにしない。BUG-0120)。legacy は種で決める (§9)。
- **型変数の宣言の略記はない** (未決事項 19): `[implicit a]` (`erased`・`lin`・`many` も) は E1002 で、`implicit a : Type` か `implicit a : _`
  (種を推論する) を案内する (§3.4)。

### 4.3 宇宙・一意性・所有権

- `Type` は共有できる値の型、`LType` は線形にしか使えない値の型。多重度 ω の束縛 (引数・`let`・ω で使う値のフィールド) の型は `Type`
  でなければならない (U-Bind。E0301)。型変数は既定で `Type` を範囲とし、`[implicit a : LType]` と書けば線形な型でも具体化できる。
- 型を書かないデータ型の仮引数 (`data Box(a) { MkBox a; }`) は `LType` を範囲とし、線形性を伝える (`Box File` は線形)。型の形の宇宙は
  宣言 (`-> Type`・`-> LType`) に従い、`Type` と宣言した型の `LType` のフィールドは E1203。`Unique : Type -> LType`・`unique`・`freeze`。
- **保持者**: 部分適用・動作・クロージャは、作るときに渡された線形な値を保持する。保持者を 2 回使うと E0303、ω の位置かトップレベルの
  値に置くと E0305。型が線形なトップレベルの値は E0301。
- **終了処理**: `trait Drop(a : LType) { fn drop(lin x : a) -> (); }` (純粋) と `trait Release(a : LType) { fn release(lin x : a) -> IO (); }`。
  `impl` は線形な型にだけ書け (共有できる型は E1258)、`deriving (Drop)`・`deriving (Release)` で導出できる。線形な値を使わずに捨てると、
  メモリだけの型は何もせず (Perceus が解放する)、終了処理を持つ型はコンパイラが終了処理を挿入する (動作ならパスの終わりに後で
  束縛したものから、純粋な式ならパスの先頭で `drop`)。解決できなければ E0302・E0306、`Release` しか持たない値を純粋な式で捨てると
  E0307。終了処理を持つ値を保持する束縛子を使わなければ W0308 (リーク)。
- **`IO1 a`** は結果が線形な動作 (`IO a` の結果は ω で束縛する)。`do` は文の動作とブロックの型から `primBind`・`primBind1`・`primBindTo1`・
  `primBind11` を選び、線形な値を捕らえられる。**`Ur a`** は線形な文脈で共有できる値を包む。

### 4.4 型変数の宣言 (v2、ADR-154)

```
fn fromMaybe[implicit a : Type](d : a, m : Maybe a) -> a {
  match m { Just x => x; Nothing => d; }
}
```

- v2 のモジュールでは、型の中の束縛されていない小文字の名前は暗黙引数にならず E1101 になる。宣言 1 つにつき名前ごとに 1 回報告し
  (主のラベル「not in scope」、ほかの使用は「also used here」)、似た名前 (``did you mean `Nat`?``) と宣言の書き方
  (``if `x` is a type variable, declare it: …``) を案内する。
- 宣言する所: `fn` と extern の関数の角括弧、型の中の角括弧 (構築子 `C : [implicit m : Nat] -> …`・`data` の `->` の型・`prim` の型)、
  `data` の仮引数、`impl` の角括弧。宣言はその型の中の洗練型と契約にも見えるが、関数の本体からは見えない (§11 の項目 18)。
- `[implicit x : _]` は legacy の自動の束縛と同じ (種を推論する。`impl` でも多重度 0。`--to-v2` は `impl` では `erased x : _` と書く)。
  `impl` の角括弧の変数は後の種と頭で見え、同じ名前の大域の名前を隠す。`deriving` と `effect` が作る宣言は自分の変数を宣言する。
  legacy は自動で束縛する (§9)。

### 4.5 データ型とパターン照合

- 照合は網羅的でなければならない (E1230。欠けた場合の例を示す)。到達しない選択肢は W1231。`partial` な関数では、節と同じく `match` の
  欠けた場合に来ると `panic` する (「`f`: missing case `…`」)。型の中と消去される値の中の照合は `partial` でも E1230。
- 依存パターン照合は構築子の添字と単一化して型を精密化する (できなければ E1232)。分解する変数に依存する `match` の結果の型は推論
  しないので、注釈で与える (`(match n { … } : Vect n Int)`)。
- **変数の組への `match`** (ADR-153): `match (x1, …, xk) { … }` (k ≥ 2) は、`xi` が相異なる変数 (仮引数・ラムダ・パターンが束縛したもの。
  `let` の変数と外側の照合で精密化した変数は除く) で、選択肢がどれも k 個の成分の組のパターンか `_` なら、節と同じ多列の照合にする。
  分解する `xi` を選択肢ごとに精密化し、ほかの変数の型と結果の型も精密化する (ありえない組み合わせの選択肢は不要。書くと W1231)。
  停止性・尺度・洗練の義務の経路の条件もその変数についての条件になる。組は作らない (MIR と LLVM IR は節と同じ)。欠けた場合は組で
  示す (``missing case: `(Red, Green)` ``)。分解する変数には結果の型が依存できないので、組を作っていた legacy の `case (x, y) of` が
  E1200 になりうる (非互換)。ほかの組への `match` は組を作って照合する。
- 構築子に `private` を付けると、ほかのモジュールの式とパターンで使えない (E1106)。`deriving (Eq, Ord, Show, Drop, Release)` は
  構文として `impl` を作り (ほかは E1116)、各仮引数 `a` に `C a` を要求する。

### 4.6 トレイト

- トレイトの仮引数の既定の種は `Type` (`trait Functor(f : Type -> Type)` のように高階にできる)。項目はメソッドのシグネチャと既定の定義
  だけ (ほかと `trusted` は E1006)。メソッドはトップレベルの関数として見え、最初のインスタンス引数がトレイトの辞書である。
- `impl` は頭 (型の式) とメソッドの定義だけを持つ (ほかは E1006)。トレイトにないメソッドは E1115、定義も既定もないメソッドは E1255。
- スーパートレイトは角括弧に書く (`trait Ord[Eq a](a : Type)`)。`Ord a` があれば `Eq a` も使える。循環は E1257。
- 解決: 制約は推敲の最後まで保留でき、局所の制約 (インスタンス引数とそのスーパートレイト)、次に `impl` の頭との一致の順に調べる。
  頭はパターンで、文脈は一致した後の副目標 (頭にない型変数は E1256)。解決できなければ E1253、型が決まらなければ E1254、
  制約がトレイトでなければ E1250。
- 一貫性: `impl` はトレイトか頭に現れる型の定義モジュールにだけ書ける (孤児は E1251)。頭が重なる `impl` は E1252。
- 整数リテラルは文脈の型 (`Int`・`UInt`・`Nat`・`Float` は直接、ほかは `Num` の `fromInt`) で、決まらなければ `Int`。`do` は `Monad` の
  `(>>=)` (期待する型の頭が `IO`・`IO1` なら §4.3 の束縛)。標準のトレイトは `Eq`・`Ord`・`Show`・`Num`・`Div`・`Functor`・`Monad` など。
- `Send` (v0.0.5) は値を別のスレッドへ渡せることを表す。コンパイラが型の構造から解き、`impl` は書けない (E1259)。渡せない値は E1261。

### 4.7 依存型・証明・全域性

- `a === b` は Prelude の `Equal` で、証明は `Refl`。`sym`・`trans`・`cong`・`Void`・`absurd`・`Dec`・`So`・`Oh`・`soTrue` を使える。
  `rewrite p { e }` は `p : a === b` で目標の `a` を `b` に置き換える (`p` が等式でなければ E1250、`a` が目標になければ E1251)。
  `with e { … }` は式の値で照合して目標の中の `e` も精密化する (線形な値は E1252)。
- 全域性: `fn` に `covering` (既定。照合が網羅的、停止は問わない)・`total` (網羅的で、止まり、`panic` しない。使う関数もすべて全域。
  違反は E0504)・`partial` (欠けた場合は `panic`) を付ける。全域性は推論し、`total` と書かない関数も全域なら `total` な関数から呼べる。
  プリミティブ (`panic` を除く) と extern の関数は全域とみなす。
- 停止は size-change 原理で示す (照合で分解したフィールドは構造的に小さい)。正でないデータ型の構築子を使う関数は全域でない。
- 尺度 `decreasing (m)` (`Int` か `Nat` の式) は、自身を呼ぶどの所でも、経路の条件のもとで呼び出しの `m` が仮引数の `m` より小さく、
  `Int` の尺度では仮引数の `m` が 0 以上であることを Z3 で示す。`decreasing` がなければ `Int`・`Nat` の仮引数を 1 つずつ尺度として試す。
  **経路の条件だけで示せなければ、仮引数の洗練 (事前条件 (`requires`) を含む) も仮定してもう一度調べる** (未決事項 25。両方の構文。legacy の
  `requires` も仮引数の洗練として仮定される)。ただし、すべての再帰呼び出しの引数が、同じ仮定と経路の条件の下でその洗練を持つことも示せたときだけ
  で、`let` やパターンの変数など局所の束縛子の洗練は仮定しない。実行時の検査 (`--contracts=check` の W0507) は全域性の根拠にならない (証明として
  使う関数は実行されない)。示せなければ E0502 で報告する (仮定したときの呼び出しの検査が失敗すればその失敗の反例、`meets` が示せないときと仮定する洗練がないときは仮定しないときの失敗の反例を示す。反例の変数名は、同じ名前の変数がいくつか
  あるとき仮引数をそのままの名前にする)。相互再帰は size-change 原理で示し、トレイトのメソッドには書けない (E1004)。尺度は実行時に残らない。

  ```
  total fn down(n : refined(k : Int | k >= 0)) -> Int {      -- 受け付ける
    if (n == 0) { 0 } else { 2 + down (n - 1) }              -- n - 1 >= 0 は n >= 0 と n /= 0 から示せる
  }

  total fn fall(n : refined(k : Int | k >= 0)) -> Int {      -- E0502 (呼び出しの所に E0501 も)
    if (n == 0) { 0 } else { fall (n - 2) }                  -- n = 1 のとき n - 2 は洗練を満たさない
  }
  ```

  `fall` は `n` が減るが、`n - 2` が `n >= 0` を満たすとは限らないので、仮定が帰納的に成り立たず E0502 になる (`verify` は呼び出し `fall (n - 2)` の洗練も
  示せず E0501 を出す)。同じ理由で、`fn boom(n : refined(k : Int | k >= 0)) -> Void { boom (n - 1) }` は全域な証明にならない (E0506。呼び出し `boom (n - 1)` に
  E0501 も)。事前条件も同じ: `total fn count(n : Int) -> Int
  requires (n >= 0) { if (n == 0) { 0 } else { 1 + count (n - 1) } }` は受け付ける。

- 型の中で使う関数は全域でなければならない (E0505)。証明 (結果が等式か `Void` の関数) も全域 (E0506)。消去される値で全域でない
  関数・`panic`・実行時に束縛した関数・制約で受け取った実装を使うと E0507。

### 4.8 洗練型

- `refined(x : A | p)` は「`p` が成り立つ `A` の値」の型。`p` は `Bool` の式で、`x` と外側の束縛を使える。`A` は `Type` の型に限り、
  `p` で使う関数は全域 (E0505)。`refined(x : A | p)` は `subsetOf A (\x => p)` で **`A` に簡約される**。表現は `A` と同じで変換の費用はない。
- 推論した型からは洗練を外す (`x : refined(x : Int | x > 0)` でも `x + x` は `Int`)。洗練は書いた所にだけ効く。
- 型の別名の洗練型 (`fn nz() -> Type { refined(d : Int | d /= 0) }`) は、洗練を探すすべての所 (値の照合・仮定・単一化・関数の型の比較)
  で別名を展開する (BUG-0082)。展開するのは結果が `Type`・`LType` の定義 (仮引数を取る別名を含む。`prim` とデータ型は除く)。
  展開は型検査の燃料 (§4.1) の内で行い、入れ子の洗練は 64 段まで調べる。自身の洗練に展開されつづける別名
  (`fn t() -> Type { refined(x : t | True) }`、`fn u(n : Int) -> Type { refined(x : u (n + 1) | True) }`) と、64 層を超えて入れ子になる別名の鎖は、その宣言で
  E1220 (洗練が 64 層以内に終わらない) になり、本体は誤りの項になる。洗練を探す途中でスタックの予算が尽きた型も燃料切れ (E1220) として報告する
  (印のないまま通さない)。使う所で 64 層を超えた型は一般の燃料切れの E1220 になる。
- 別名を展開して比べるので、同じ洗練の別名 (`hs = gs`) は通り、違う洗練の別名だけが E1200 になる。別名の洗練に値を照合すると直接書いた洗練と同じ
  E0501 になる。`small = refined(x : nz | x < 100)` のような別名の別名の洗練は、2 つの層をどちらも仮定する。

**証明義務。** 値を洗練型と照合する所 (引数・本体の結果・`let x : T = e`・構築子の引数・注釈など、型の分かる位置) で、推敲器は値に
印 `primRefine {A} p 番号 e` を付ける (分岐は枝ごと)。推敲の後、`cirkalang-check` が各印で `p e` を示す。

1. 評価して `True` なら成り立つ。条件なしに `False` なら E0501。
2. そうでなければ Z3 に問う (`CIRKA_Z3`。資源の上限 `CIRKA_VERIFY_RLIMIT` 既定 500000、`CIRKA_VERIFY_TIMEOUT` 既定 60000 ミリ秒。結果は
   `_build/<名前>/verify/` に記録して再利用し、同じ入力に同じ結果を返す)。`Int` は 64 ビットの 2 の補数で、`+` `-` `*` `/` と符号反転は
   ラップする。`Nat` は 0 以上の整数。定義は展開し、展開できない式は値の分からない変数にする。
3. 示せなければ E0501 に反例を添える。Z3 がなければ E0501。Z3 が決められなければ W0503 (§4.9.3 のとおり実行時に検査する)。

**仮定。** 印の位置で次を仮定する: 経路の条件 (`match` で合った構築子・リテラル、`if` の条件)。仮引数・ラムダ・パターンの変数の
洗練 `q x` (事前条件も同じ)。結果が洗練型 `refined(r : B | q)` の適用 `f a` の `q (f a)` (本体は見ない)。`f` は大域の関数に限らず、型の
分かるどの頭でもよい: 局所の関数型の変数 `g : Int -> refined(r : Int | r > 0)` の `g x` も仮定する (未決事項 29。`divNZ 100 (g x)` が示せる)。
`size arr`・`strLength s` は 0 以上。型が `So e` の変数なら `e`、`x === y` の変数なら `x = y`。

**手動の証明。** 結果が `refined(u : () | P)` の全域な関数は `P` の証明である。再帰呼び出しの結果を `let` で束縛すると帰納法の仮定になる
(`total fn fibNonNeg(n : Nat) -> refined(u : () | fib n >= 0)` の各選択肢で `let a = fibNonNeg k;` と書く)。

#### 4.8.1 洗練の比べ方

洗練だけが違う 2 つの型の比べ方は位置で決まる。洗練の含意 (`x > 1` なら `x > 0`) による部分型付けはない (未決事項 23)。

| 位置 | 比べ方 |
|------|--------|
| 一階の位置 (引数・結果・注釈・`let` の型・構築子の引数) | 期待する型の洗練を義務にし (印)、値の側の洗練は仮定にする |
| 関数の型の仮引数と結果 | **厳密** (ADR-158): 両方が洗練なら述語を単一化し、片方だけなら E1200。関数の値には強制子を置く |
| データ型・プリミティブの型 (`IO` など) の引数 | **変性** で比べる (BUG-0080) |
| トレイトの制約がかかる型変数 | 基の型で具体化する (BUG-0081) |

**関数の値の強制子** (ADR-157): 洗練された仮引数・結果を持つ関数の値を、洗練の違う関数の型の所 (引数・定義の本体・注釈・`let` の型、
束縛子に洗練を書いたラムダ) で使うと、推敲器は強制子 `primCoerce {A} {B} w f` (実行時は `f`) を置く。消去されるラッパー `w` は `f` を
η 展開したもので、期待する型の仮引数に値の型が求める洗練の印を付け、値の結果をその型で束縛して、期待する結果の洗練を印付けする。

```
fn divAll(xs : List Int) -> List Int { map (divNZ 10) xs }
-- E0501: cannot prove the refinement of the parameter `d` of `Prelude.divNZ`: `d /= 0`
--   note: it is used as a value of type `Int -> Int`, whose parameter does not have this refinement
```

- 洗練の一致は定義の終わりに決め、一致すれば何も置かない。洗練だけが解く型の変数は洗練された型を既定にし (トレイトの制約を持つ変数は
  基の型。下の BUG-0081)、そこで型の分からなかった値 (`map (divNZ 10) [5 - 5]` の `5 - 5`) は基の型で型を付けてから印を持つ。
- `check` は示せなかった強制子を `let coerced$ = f in \d => coerced$ (checkContract p msg d)` にする (違反は「contract violated in
  `Main.divAll`: parameter `d` of `Prelude.divNZ`: d /= 0」)。
- 強制子を置けない所 (リストの中の関数など) では、関数の型の洗練が違えば別の型 (E1200。データ型の中なら注「the types differ only in
  the refinements of a function type inside them, which must be the same there」)。v2 の `requires` の違う関数は別の型である (§4.9.1)。

**データ型と `IO` の引数の変性** (BUG-0080、未決事項 27): 推敲器の厳密な比較は、データ型とプリミティブの型の引数の中の洗練を変性で
比べる (検査器・Core Lint・lowering は洗練を無視して比べる)。

- データ型の仮引数の変性は、構築子の型から不動点で求める (関数の型の仮引数の位置で反転、結果の位置で保存、データ型の引数で合成)。
  添字・型の変数の適用の下の引数・洗練の述語の中の引数・判断できないものは不変。
- プリミティブの型: 共変は `IO`・`IO1`・`Lazy`・`Array`・`Unique`・`Thread` と `RIO`・`Eff` の結果の引数。不変は `Ref`・`Borrow`・`BorrowIO`・
  `RefIn`・`In`・`MVar`・`Chan`・`UArray`・`Cell`・`Handle`、リージョン・アリーナ・能力の引数、`Eff` の行、表にないすべてのプリミティブ。
  共変の各項目は、その型の演算が値を共有された値に書き込めないことで確かめた (`IO`・`IO1`・`RIO`・`Eff` は結果を取り出すだけ、`Lazy` は作って取り出すだけ、
  `Thread` は結果を取り出すだけ、`Array` は共有された配列を読むだけで書き込みは `Unique (Array a)` が要る、`Unique` はほかに参照がない)。判断できないものは不変。
- 基の型が同じで洗練だけが違うとき: 共変の位置では洗練を忘れる (`refined(x : A | p)` を `A` の所で使う) のは許し、加えるのは E1200
  (期待する側がメタ変数なら許す)。反変の位置はその逆。不変の位置はどちらも E1200。両方が洗練なら基の型を変性で比べ、述語は同じで
  なければならない。
- 例: `List refined(d : Int | d /= 0)` は `List Int` として使える。`List Int` の値を `List refined(d : Int | d /= 0)` の仮引数に渡すと E1200
  (注はその型の中の洗練を要素 (`IO` なら結果) を検査せずに加えられないことを言い、案内は `map` か `match` で要素ごとに検査すること
  (`IO` なら結果を束縛して `pure x` で返すこと) を示す。反変・不変・述語の違いにはそれぞれ別の注が付く)。
- 頭がメタ変数の適用を剛い頭に合わせるときは頭を先に解く (`pure (pos 3)` を `IO Int` の所で使える)。ラムダの束縛子の注釈は期待する
  型と比べる (`List Int -> …` の所の `\(xs : List refined(d : Int | d /= 0)) => …` は E1200)。
- 結果の型が明示的な仮引数に依存しない関数の適用は、結果を期待する型と先に単一化する: 結果が `IO refined(r : Int | r > 0)` の関数の
  本体 `pure x` は `x` の義務になり、経路の条件のもとの `pure (n + 1)` も示せる。

**トレイトの制約と洗練** (BUG-0081、未決事項 28・30): トレイトの目標の引数に残るメタ変数 (リテラルの目標を除く) は基の型だけにする。
解くときは洗練を外し (別名は展開する)、中のメタ変数も基の型だけにする。不変の位置で基の型だけのメタ変数と洗練型を比べると不一致。

- 洗練型で具体化した多相な関数の結果の洗練は信じない (`Ord a` を取る `maximum`・`sort` のような関数に洗練された要素のリストを
  渡しても、結果は `Int`)。
- すべてのトレイトの制約に当てはまる (`Eq`・`Ord`・`Show`・`Num`・`Has`・`Unbox` も。整数リテラルの `Num` の目標が保留になるときも)。例外は `Send`
  (型の構造から決まり、メソッドを持たないので、洗練を検査しない値を作らない): `newMVar`・`newChan`・`newMutex`・`spawn` は洗練型で使える。
- `both (divNZ 10) (\d => d * 2) 5` (`both : (a -> Int) -> (a -> Int) -> a -> Int`。`*` が `Num a` を要求する) は `verify` で E0501、`check` で
  実行時の検査。ラムダの束縛子に洗練を書けば通る (`\(d : refined(d : Int | d /= 0)) => d * 2`)。関数の値の洗練だけが解く型の変数の既定も、
  印があれば基の型 (洗練をすべて落とした型)。
- 洗練を落とせない所 (不変な型の引数。制約のある関数が作る `Cell nz`・`UArray nz` (`Unbox`)、洗練型のモナドの `do` (`Either nz Int`)、効果の状態
  (`Eff (State nz :: es)`)) では、制約の型に洗練型を使えず E1200 になる (§12)。

#### 4.8.2 洗練とインスタンス (E1263)

洗練はインスタンスの解決に関わらない (BUG-0114・BUG-0121、未決事項 28)。インスタンス (効果のハンドラを含む) を選ぶ型に洗練があると E1263 になる。表示と案内は、報告するファイルの構文の記法 (v2 は `refined(d : Int | p)`、legacy は `{d : Int | p}`) で書く。

| 位置 | 例 |
|------|----|
| `impl` の頭・`impl` の制約 | `impl Consume refined(d : Int \| d /= 0) { … }`、`impl[Consume refined(d : Int \| d /= 0)] … { … }` |
| 型に書いた制約・スーパートレイト | `[Consume refined(d : Int \| d /= 0)] -> …`、`trait C[D (List nz)](a : Type)` |
| `Has` の効果の引数 | `Has (Reader refined(d : Int \| d /= 0)) es` |
| `impl` の変数の種 | `impl[many n : refined(x : Int \| x > 0)] Width (Tagged n a)` (実行時に渡す `many` も消去される `erased` も) |
| 使う所 | 探索が基の型の実装を見つけた目標の引数に洗練が残るとき (明示の引数で渡した型 `useAt refined(d : Int \| d /= 0) 5`・制約より前の引数で解けたメタ変数・洗練のある型で使う整数リテラル) |

- 洗練は、直接書いたもの・型の別名 (別名の別名も)・引数の中 (`List refined(d : Int | d /= 0)`)・引数として渡した型の関数の本体の中 (`Wrap nzOf`) の
  どれも同じ。別名は `impl` の頭・スーパートレイト・変数の種にはもともと書けない (E1121)。
- 案内は、基の型を書き、洗練をメソッドの中 (`if`、v2 では `requires` を持つ関数の呼び出し) か値を作る所で検査することを示す (`impl` の変数の種は値を
  作るのではなく型から照合されるので、後者は言わない)。実装のない目標は今までどおり E1253 (整数リテラルなら E1200)。
- `Send` の制約と、値を受け取るだけの `Drop`・`Release` の探索は洗練を拒まない。探索 (`search` など) は変えない: 洗練を落とした基の型だけを比べてよい。
- 洗練の層で照合すること (受け取るだけのトレイトでは洗練を保つ) と、`impl` の変数の種の洗練を使う所で前提条件と同じに証明することは v0.1.X (§11)。
  それまで洗練された値のインスタンスは基の型のものが選ばれ、メソッドの結果は基の型の値になる。

**暗黙の仮引数の洗練** (BUG-0117): 暗黙の引数は単一化で見つかる。本体は暗黙の仮引数の洗練を仮定するので、見つかった引数にも洗練を検査する印を付ける。
検査されるのは、仮引数の種全体の外側の洗練の層 (`[implicit n : refined(x : Int | x > 0)]`。型の別名は展開して探す) で、明示の引数と同じ義務になる:
`verify` で示せなければ E0501、`check` で W0507 と実行時の検査、消去される仮引数なら適用の前で検査する (§4.9.3)。

種の内側の洗練 (`[implicit g : Int -> refined(r : Int | r > 0)]`・`[implicit xs : List refined(d : Int | d /= 0)]`) は、印では検査できず、検査されないまま
本体が仮定することになる。これは E1264「a refinement inside the type of an implicit parameter is not checked」で拒む。注は「an implicit argument is found
by unification, where only the refinements of its whole type are checked: the refinement `refined(d : Int | d /= 0)` would not be」(種全体が関数の型などで洗練が複数ありうるときは「the refinements in `Int -> refined(r : Int | r > 0)` would not be」)、案内は
「make the parameter explicit (in the parentheses of `fn`): an explicit argument is checked against its type where it is given」(legacy は
「(`(x : …) ->`)」)。明示の引数は渡す所で型に照合される。制約 (トレイト) の仮引数の洗練は E1263 の側。見つかった引数の型と比べて検査することは v0.1.X (§11)。

### 4.9 契約

#### 4.9.1 `requires` (事前条件)

- v2 の `requires (p)` は関数全体の事前条件 (ADR-156。例は §13 の `clamp`)。`p` は `Bool` の式で、すべての仮引数を使え、仮引数のない関数にも書ける。
- 意味: `requires` ごとに、消去される暗黙の仮引数 `[erased requires$ : refined(u$ : () | p)]` (表示は `{requires p} ->`) を、`p` が名を挙げる
  最後の仮引数の後で角括弧の仮引数より後に置く (名を挙げなければ角括弧の直後。名前は過大に近似し、後ろに置くだけ)。
- 推敲器はこの仮引数を推論せず、適用ごとに印を付けた `()` を渡す。完全な呼び出し・部分適用 (`map (clamp lo hi) xs`)・仮引数のない
  関数の使用はいずれも義務を持ち、関数の本体は `p` を仮定する。名を挙げる仮引数を渡さない関数の値 (`map clamp …`) は E1200 で
  ラムダを案内する。事前条件の違う関数は別の型である (注「functions with different preconditions have different types」)。
- 診断: E0501「the precondition of `Main.clamp` does not hold: `5 <= 1`」、E0501「cannot prove the precondition of `Main.clamp`:
  `n <= 0`」(案内「check the arguments, add a condition (`if`), or require it of the caller (`requires`)」)、E0501「… cannot be checked at
  run time: it uses the erased `m`」。
- `trait` のメソッド・`effect` の操作・`main` の `requires` は E1008 (名で呼ばれないので誰も示せない)。`impl` のメソッドは契約を書けない。

#### 4.9.2 `ensures`・`invariant`・legacy の `requires`

- `ensures (r => q)` は型の最後の結果 (すべての `->` の後) `R` を `refined(r : R | q)` にする。本体の結果ごとに示し、呼び出す側が仮定する。
  重なった洗練はすべて示し、すべて仮定する。
- `invariant (p)` は構築子の最後のフィールドを洗練し、構築する所で示し、分解した所で仮定する (フィールドのない構築子は E1008)。
- legacy の `requires p` (最後の明示的な仮引数を `{x : A | p}` にする。未決事項 22) は、v2 ではその仮引数の `refined(x : A | p)` と同じ。

#### 4.9.3 `--contracts`

| モード | 動作 | 実行時の費用 |
|--------|------|--------------|
| `verify` (既定) | §4.8 のとおり。示せなければ E0501。Z3 が決められなかった義務 (W0503) は実行時に検査する | 決められなかった義務だけ |
| `check` | 示せなかった義務 (評価で `False` になるものを除く) を W0507 で知らせ、実行時の検査にする | 示せなかった義務だけ |
| `off` | 義務を調べない | なし |

- 実行時の検査は Prelude の `checkContract p msg x` (偽なら `panic msg`。違反は「contract violated in `定義`: 述語」)。事前条件は
  `let pre$ = checkContract {()} p msg () in …` で、メッセージは「contract violated in `caller`: precondition of `f`: p」。
- **ゼロコスト**: `off` と、すべての義務を示した `verify` の生成コード (MIR・LLVM IR) は、洗練型と契約のない同じプログラムと同じ
  (§4.9.4 の関数を除く: 証明を信頼する `verify`・`check` では検査のない演算、`off` では検査のある演算になる)。
  印 `primRefine` と強制子 `primCoerce` は lowering で値そのものになる (-O0 でも)。
- **消去される引数の検査** (BUG-0075): 実行される適用 (頭が強制子を付けた関数の値の適用も) で多重度 0 の仮引数に直接渡す値の示せなかった印は、`check` (と `verify` の W0503
  の義務) では、事前条件と同じく適用の前の正格な `let` に持ち上げて実行時に検査する。持ち上げる値が消去される変数を使うなら E0501。
  実行されえない印 (型の中・消去される `let`・消去される引数の中の分岐・検査されない述語の中) は E0501 (値が消去されるので実行時に検査できない)
  で、W0507 にしない。案内は、証明するか (`if` の条件)、呼び出し側の事前条件にすることを示す。`verify` では今までどおり E0501 (証明できない)。
  示した義務と `off` の生成コードは変わらない (MIR・LLVM IR は洗練のない版と同じ)。既知の制限: 適用の前で検査する引数の値の中の印は、前の検査が
  値を計算するときにも走らない印として扱うので、示せなければ `check` でも E0501 (健全な側)。
- 知らないモードは誤り (`unknown contracts mode`)。述語が呼び出し側の線形な変数を使う検査には §12 の制限がある。

#### 4.9.4 証明による実行時検査の除去と `trusted`

| 関数 | 型 | 除く検査 |
|------|----|----------|
| `Data.Array.index` | `(arr : Array a) -> refined(i : Int \| 0 <= i && i < size arr) -> a` | 境界検査 |
| `divNZ`・`modNZ` (Prelude) | `Int -> refined(d : Int \| d /= 0) -> Int` | ゼロ除算の検査 |
| `unreachable` (Prelude) | `refined(u : () \| False) -> a` | 到達しない分岐 |
| `Sized n a` の `readS`・`writeS`・`modifyS`・`swapS`、`Data.Array.Unboxed.index`、`Data.String` の `index` と繰り返し | 添字の洗練 (spec-v0.0.6.md §5.1・§5.2) | 境界検査 |

- 除けるのは、すべての洗練が示されているか実行時に検査されるときだけ。`off` ではこれらも検査のある演算になる (メモリ安全は保つ)。
  `let` で束縛した適用の結果の洗練を除去の根拠にできるのは、その関数が `total` と宣言されているときだけ。`--runtime=debug` の
  コード生成と MIR インタプリタは除いた検査を残し、失敗をコンパイラの誤りとして報告する。
- `trusted` の関数は、結果の洗練と `total` の宣言を示さずに仮定する (本体のほかの義務は通常どおり)。ライブラリの中だけで書け (E1009)、
  トレイトのメソッドと `impl` の中には書けない (E1006)。信頼の基盤の一部である。

### 4.10 宣言の順と型 (ADR-155)

- 関数の型 (シグネチャ・洗練型・契約) は、プログラムのどこで宣言した関数も使える (両方の構文)。推敲器は関数の型を、型が名を挙げる
  関数の型の後に推敲し (強連結成分の順)、本体も使う定義の後に推敲する。関数の型は関数の定義を計算しない (要るときだけ展開する)。
- 型が互いの関数を使う関数は E1123「signature cycle: `lo` -> `hi` -> `lo`」、型が自身を使う関数は E1123「the type of `fact` uses `fact`
  itself」(循環ごとに 1 度。性質は別の補題に書く)。
- 関数以外の宣言の型の中の関数は E1121 (「`B` is used before its declaration」・「cannot be used in the type of a data type or a type
  alias」・「`f` cannot be used in this type」)。構築子の `invariant` は後の関数も使える。
- `trait` のメソッドと `effect` の操作の洗練と契約で関数とメソッド (`>` など) を使うと E1121 (BUG-0073。§11)。プリミティブだけを使う洗練は
  関数の契約と同じく働く: 呼び出し側の義務 (部分集合型の仮引数・legacy の `requires`・結果)、`impl` のメソッドの仮定、実装の結果の義務、呼び出し側の
  結果の仮定 (`--contracts=check` では示せない義務が実行時の検査になる)。v2 のメソッドは `requires` を持たない (E1008) ので、部分集合型の仮引数で書く。
  `ensures` の E1121 に続く E1200 は出さない (BUG-0073 (a))。legacy の `effect` の操作の `requires` も v2 と同じ E1008 (BUG-0073 (b))。

### 4.11 型を実行時に使う適用 (ADR-159)

多重度 0 でない仮引数に型を渡す適用は E1240 (BUG-0076): 種が型の変数の仮引数 (`h Type Int`)、仮引数の型を引数が解く (`const 1 Int`)、
構築子のフィールド (`[Int] : List Type`) など。「a type is passed at runtime to `Main.h`」・「a type is bound at runtime to `t`」・
「a type is matched at runtime」で、案内は `erased a : …`。

### 4.12 借用・リージョン・遅延

- **借用** (`Data.Borrow`): `borrow x as a { e }` は線形な値 `x` を、名前のない領域 `r` の参照 `a : Ref A r` として計算 `e : Borrow A r b` に
  貸し、終わると `x` (更新されたもの) と結果の組 `(A, b)` を返す (`borrowIO` は `BorrowIO A r b` と `IO1 (A, b)`)。操作は `using`・`update`・
  `usingIO`・`liftIO`。`r` は多重度 0 で結果の型の外で決まるので、参照や `r` の計算を結果にすると E1200 (「リージョン `r` は借用の中に
  しかない」の注)。`in r` は領域に名前を付ける。共有できる値は借用せずに何度でも使える。
- **リージョン** (`Data.Region`): `withRegion : ((erased r : Region) -> Arena r -> RIO r a) -> IO a` は新しいリージョンで計算し、終わると中の
  値をまとめて解放する (`Type` の値だけを置ける)。ハンドル `In r a`・`RefIn r a` は参照数を持たないので、循環する構造も解放される。
- **遅延** (`Data.Lazy`): 評価は正格で、遅延は `Lazy a` (`Type` の値) で明示する (`delay`・`force`・`now`・`mapLazy`。1 度だけ計算する)。
  型が `Lazy` を含むトップレベルの値は W0310。

### 4.13 能力・効果・セッション・スレッド

- **能力** (v0.0.7): `data Capability deriving (Eq, Show) { FileSystem; Network; Clock; Random; Process; Environment; }` と
  `prim Cap : Capability -> Type;`。`Cap k` は構築子を持たず、`main` とテストの引数としてだけ得られる (テストの能力でない引数は E1117、
  `main` の型の誤りは E1200)。共有でき、標準ライブラリの操作は多重度 0 で取る (`readFile : (erased fs : Cap FileSystem) -> String ->
  IO (Result IOError String)`) ので、実行時には渡されない。要る操作の一覧と信頼の境界は [spec-v0.0.7.md](spec-v0.0.7.md) §1。
- **効果** (試作、`Std.Effect`): `Eff es a` は効果の行 `es` (効果の型のリスト。先頭が内側) の操作を使う計算で、`Monad`。
  `effect State(s : Type) { fn get() -> s; fn put(x : s) -> (); }` は効果の型と操作を宣言し、操作は効果の仮引数も暗黙に取る
  (`put : [implicit s : Type, implicit es : List Type, Has (State s) es] -> s -> Eff es ()`)。効果の型の値はハンドラで、構築子 `MkState` に
  各操作の実装 (結果を `IO` にした関数) を宣言の順に渡して作り、`handle`・`handleWith` で置き、`runEff` で実行する。`Has e es` は
  コンパイラが行の形から解く (行にない効果は E1262、決められなければ E1254、`impl` は E1259)。操作は末尾再開形だけで、実行時は証拠
  (ハンドラのリスト) を渡す。API と標準の効果 (`State`・`Reader`・`Writer`) は [spec-v0.0.7.md](spec-v0.0.7.md) §2。v0.1.0 は
  効果とセッション型を試作のまま含める (API は v0.0.7 のまま。効果を標準にするかと標準ライブラリの設計は FEAT-0300・FEAT-0301 で、v0.1.X)。
- **セッション型** (試作、`Std.Session`): プロトコル `Session`・`dual`・`unroll`、線形なチャネル `Channel s` と送受信・選択の操作、
  `connect`・`fork`。終わったチャネルは `Drop` を持つ。API は [spec-v0.0.7.md](spec-v0.0.7.md) §3。
- **スレッド** ([spec-v0.0.5.md](spec-v0.0.5.md)): `Std.Thread` (`MVar`・`Chan`・`Mutex`)・`Std.Async`・`Std.Net`。スレッドへ渡す値は `Send` (§4.6)。

## 5. 評価と実行時

### 5.1 評価

- 評価は正格 (値呼び)。適用は関数と引数 (左から右) を評価してから呼ぶ。多重度 0 の引数は評価しない (存在しない)。`if`・`match` は
  選んだ枝だけを、`&&`・`||` は短絡で評価する。遅延は `Lazy` で明示する (§4.12)。
- トップレベルの値 (仮引数のない `fn`) は初めて使うときに 1 度だけ評価し、共有する。メモリは所有権・精密な参照数 (Perceus)・
  リージョンで管理する。トレーシング GC はない。

### 5.2 `IO` と `do`

- `IO a` は実行すると `a` を返す動作で、入口の `main` が実行する。`IO1 a` は結果が線形な動作 (§4.3)。
- `do { … }` の文: `e;` (実行して結果を捨てる)・`x <- e;` (結果を束縛する)・`p <- e | q => h;` (結果をパターン `p` で受け、合わなければ
  選択肢 `q => h` の値でブロックを終える)・`let x = e;`・`x <- e?;` と `e?;` (結果が `Result` の `Err` なら、その `Err` でブロックを終える。
  誤りは E1260)。最後の文は式である (束縛は E1002)。

### 5.3 終了 (BUG-0050)

| 終わり方 | 終了コード |
|----------|------------|
| `main` が終わる | 0 |
| `exit n` (Prelude の `prim exit : Int -> IO a`)・`exitWith n` (`Std.Process`) | `n` が 0〜255 ならそのまま、ほかは 255 (v0.0.7 は下位 8 ビット) |
| `exitSuccess`・`exitFailure` (`Std.Process`) | 0・1 |
| `panic msg` (0 除算・`partial` な関数の欠けた場合・契約の違反・`assert` の失敗を含む) | `msg` を標準エラーに書いて 1 |

- 終了コードの型は `Int` のままにする。規則はネイティブと MIR インタプリタで同じ (ADR-137、[05-runtime.md](../05-runtime.md) §7)。
- シグナルによる終了 (ランタイムの `cirka_exit_signal`) は標準ライブラリに出さない。終了の型 (`ExitCode`) は FEAT-0301 (v0.1.X)。

### 5.4 プリミティブの型とリテラル

- `Int` は 64 ビットの符号付き整数 (演算はラップする。Core では `I# Int#`)、`UInt` は 64 ビットの符号なし整数 (`W#`)、`Float` は
  倍精度の浮動小数 (`F# Double#`)、`Char` は Unicode のスカラー値 (`C#`)、`String` は UTF-8 のバイト列 (`Bytes`)。
- 整数リテラルの型は文脈で決まる (§4.6)。浮動小数のリテラルは `Float`、文字は `Char`、文字列は `String`。

### 5.5 C との連携 (FFI)

```
import Foreign;

extern "C" link "m" {
  fn cos(Float) -> Float;
  fn strlen(Ptr CChar) -> IO CSize;
  struct Point { x : CInt; y : CInt; }
}
```

- 呼び出し規約は `"C"` (x86_64 System V の C ABI) と、標準ライブラリがランタイムを呼ぶ `"cirka"` (ほかは E1007)。`link "l"` はリンクするライブラリ。
- 結果が `IO R` の関数は動作、ほかは純粋 (純粋かどうかは宣言する側の責任)。extern の関数は全域とみなす。
- 境界を越える型は、整数・浮動小数・`Foreign` の C の型 (`CInt`・`CChar`・`CSize` など)・`Ptr a`・`FunPtr f`・`CArray n a`・構造体と
  共用体 (値渡し)・C の型 1 つを包むデータ型。ほかは E1270。
- 項目は `fn`・`type T;` (不透明)・`type T = A;` (別名)・`const`・`enum`・`[packed] struct`・`union` (アクセサ `T.f`・`T.set_f`・`T.ptr_f`
  を作る)。宣言の誤りは E1272。
- `= "sym"` は C の記号の名前。`= "dynamic"` は関数ポインタを呼び、`= "wrapper"` は関数をコールバックにし、`= "&sym"` は記号の
  アドレスを返す。可変長の関数は仮引数の最後に `...` (誤りは E1273)。同じ記号を違う渡し方で宣言すると E1271。
- 使わない extern の項目は検査しない (`--extern-items=all` で検査する)。詳細は [08-ffi.md](../08-ffi.md)。

### 5.6 テスト

- `test "名前" [(能力の引数)] 本体` の本体は `IO ()` (例は §13)。名前はモジュールの中で一意 (E1112)。能力でない引数は E1117。
- `tests { … }` の中の宣言はテストのビルドにだけある (テストの外から使うと E1113)。テストは同じモジュールの非公開の宣言を使える。
- `cirka build`・`cirka run` はテストを構文解析の直後に捨てる (コストはない)。`cirka check` はテストも検査する。
- `cirka test [--filter=S]` は import でたどれるモジュールのテストを、テストごとに別のプロセスで実行し、失敗があれば終了コード 1
  (Prelude がなければ E1114)。Prelude の `assert`・`assertEqInt`・`assertEq` を使う。

## 6. 共通 Core への変換

推敲以降の段は構文によらず、v2 と legacy で同じプログラムは同じ Core になる。`cirkalang-lower` が検査済みの TT を共通 Core
([06-ir.md](../06-ir.md)) にする。

1. **消去。** 多重度 0 の束縛・仮引数・引数・フィールド・ラムダはすべて消える。型・証明・洗練の述語・事前条件の仮引数 `requires$`・
   能力・借用の領域・尺度は実行時に残らない。
2. **型。** 多重度 0 で型を受け取る引数は Core の `forall` と型の適用になる。データ型の Core の仮引数は型の仮引数だけで、値の添字
   (`Vect` の `n`) は消える。Core の型で表せない型 (値に依存して計算する型) は `Any` にし、型が食い違う所に `cast` を入れる。
3. **正格。** TT の `let` と適用の引数は Core の正格な束縛 `let!` で評価してから使い、構築子のフィールドは正格である。
4. **所有権。** 線形性は TT で検査済みで、終了処理 (`drop`・`release`) は推敲の後に挿入済み (§4.3)。参照数の操作 (`dup`・`drop`) は
   MIR の段で Perceus が入れる。
5. **プリミティブ。** `prim` は Core のトップレベルの関数 (箱を開いて primop を呼ぶ) と、変換の補助関数 (`cirka$…`) になる。
6. **洗練と契約。** 印 `primRefine` と強制子 `primCoerce` は、呼び出しなしに値そのものになる (-O0 でも)。`check` で示せなかった義務は
   `checkContract` の呼び出しに、示せなかった強制子はラッパーのクロージャになる (§4.9.3)。証明による検査の除去 (§4.9.4) は、検査の
   ない演算 (`array_get_unchecked`・`quot_nz`・`rem_nz`・`panic "<unreachable>"` など) を経て、MIR の検査のない演算と `unreachable` に
   なる (`off` では検査のある演算)。
7. **トレイトと効果。** トレイトはデータ型と構築子 `C$Dict`、`impl` は大域の辞書 (文脈があれば辞書を取る関数) になり、既知の型での
   使用は Core の特殊化で辞書が消える。`IO a` は `Unit# -> a` の newtype、`Eff` は証拠 (ハンドラのリスト) を渡す関数になる。
8. **検証。** 生成した Core は Core Lint を通らなければならない (通らなければ内部エラー)。以降は共通の Core の最適化・MIR・Perceus・
   LLVM ([01-architecture.md](../01-architecture.md))。

性能の方針は [16-performance.md](../16-performance.md)。2 つの構文と v2 のライブラリは同じ AST を作るので、ライブラリの v2 への書き換えの前後で
bench の CirkaLang 14 本と run テスト 134 本の `-O2` の LLVM IR は 148 ファイルすべて同じ (差 0 行)。洗練の厳密な比較・変位・別名の展開を加えても、全ライブラリを
import するプログラムの `cirka check` は +1.2% (5 回ずつの交互の中央値 1.384 s と 1.400 s。測定のばらつきの中)。`Vulkan/Sys.cirka` (v2、30,826 行) を
import するプログラムの `cirka check` と、`cirka fmt --check` の時間は §8.4。13 題材の `-O2` のベンチの `main` (v0.0.7) との比は
[bench-report.md](../bench-report.md) の「CirkaLang v0.1.0」。時間の比の最大は 1.322 で、13 題材はすべてゲートを通った。

## 7. 診断

### 7.1 表示

診断はソースの位置 (ファイル・行・桁) とラベル・注・案内を付けて標準エラーに書く。コンパイラは利用者の誤りでパニックしない。
内部の誤りは内部エラー (`ice`) として報告する。

### 7.2 JSON (`--error-format=json`、ADR-161)

`--error-format=human|json` は `cirka` のすべてのコマンド (`build`・`run`・`check`・`test`・`fmt`・`bindgen`) と `achc` が受け付ける。
`json` は標準エラーに JSON Lines (1 行に 1 つのオブジェクト) を書く。`human` (既定) の出力は変わらない。

```
{"type":"diagnostic","code":"E1101","severity":"error","message":"…","labels":[{"file":"src/Main.cirka","line":3,"col":12,"end_line":3,"end_col":15,"byte_start":40,"byte_end":43,"message":"not in scope","primary":true}],"notes":[],"help":["…"],"suggestions":[]}
{"type":"summary","errors":1,"warnings":0}
```

| レコード | フィールド |
|----------|------------|
| `diagnostic` | `code` (文字列か `null`)・`severity` (`error`・`warning`・`note`・`ice`)・`message`・`labels` (各 `file`・`line`・`col`・`end_line`・`end_col`・`byte_start`・`byte_end`・`message`・`primary`)・`notes`・`help` (文字列の配列)・`suggestions` (各ラベルと同じ位置と `replacement`) |
| `timing` | `stage`・`seconds` (`--time-passes` のとき) |
| `summary` | `errors`・`warnings` (コンパイルの最後のレコード) |

- 行と桁は 1 から数え、桁は Unicode のスカラー値で数え、終わりは含まない (人向けの表示と同じ)。`byte_start`・`byte_end` はファイルの
  中のバイトの位置。`suggestions` は機械で当てられる正確な書き換えだけ。
- キーは加えるだけで、名前と型を変えない。読む側は知らないキーとレコードの種類を無視する。

### 7.3 書き誤りの案内 (ADR-162)

よくある書き誤り (ほかの言語・legacy の書き方) にはエラーを 1 つだけ出し、書き換えた例を案内 (`help`) に載せる。例は 60 文字以下の
ソースの引用か `…` の雛形で、機械で当てられるものは `suggestions` にも載せる。案内は受け付けるプログラムを変えない。文言は指す
ファイルの構文で書く。同じコード・主な位置・文言の診断は 1 つにまとめる (BUG-0085)。

| 段 | 案内する書き誤り |
|----|------------------|
| パーサ (v2) | `::` と `:`、選択肢の `->`、`\|x\| e`、述語と型の中の `=`、`ω`、局所の `where`、ブロックコメント、`let mut`・`return`・`x: i32`・`&x`・`Vec<T>`、`fn put, replace(…)`、`(x y : A)`、足りない `;`、名前にした予約語、型の中の `C a => T` |
| 名前解決 | ほかの言語の名前 (`i32`・`Vec`・`println`・`None`・`len`・`!=` など)、`ensures` の書き方、`ensures` の外の `x => e` |
| 推敲 | `f(x, y)`、`zero()`、場合の欠けた照合 (足す選択肢を示す)、事前条件のある関数の値、E1240 (`erased a : …`) |
| 検査 | E0502 の尺度の書き方、関数の値の洗練の E0501 (検査するラムダ `\d => if (d /= 0) { … } else { … }`) |

### 7.4 構文のモードの違い (E1011、ADR-163)

パーサはモジュールを読めなかったときだけ、もう一方の構文で読み直す (legacy での読み直しには上限がある)。読めれば、違いを 1 つの
エラー E1011「this file is in the v2 syntax, but it is read in the legacy syntax」(逆も) にする。案内は構文を選ぶ所 (プログラムは
`--syntax=` か `cirka.toml`、依存するパッケージはその `cirka.toml`) を示し、v2 のモードで legacy のファイルを読んだときは
`cirka fmt --to-v2` での変換も示す。

### 7.5 v2 の表記 (未決事項 34)

主なラベルが v2 のファイルにある診断と `--dump=tt` は、型と式を v2 の表記 (`refined(x : A | p)`・`(erased x : A) ->`・`(lin x : A) ->`・
`[implicit a : K] ->`・`[C a] ->`・`many`・`===`・`match`) で書く。暗黙の束縛子は続くものを 1 つの角括弧にまとめる (`[implicit a : Type, Show a, many k : Int] ->`)。
ほかに、`let` は `{ let x = v; e }` (多重度は `let erased`・`let lin`)、2 つの被演算子に適用していない演算子は `(-) 10` のように括弧に入れ、パターンのフィールドは
`S k`・`y :: ys` で書く。関数の型の中の事前条件 `{requires p} ->`・暗黙のラムダ `\{x} => e`・暗黙のフィールド `{x}` は、どちらの構文にも書き方がないので表示だけの形で、
両方の記法で同じ。legacy のファイルの出力は v0.0.7 と同じ (`{x : A | p}`・`(0 x : A) ->`・`{a : K} ->`・`C a =>`・`ω`・`=`・`case`)。
どの記法かは主ラベルのファイルの構文で決め、v2 のプログラムが import する legacy のモジュールの中の誤りは legacy の記法で書く。位置のない所はプログラムの
(ルートのモジュールの) 構文。`--dump=tt` はプログラムの構文で、v2 のプログラムでは Prelude などの定義も v2 の記法になる。`--contracts=check` の実行時の違反の文も、
検査する所のファイルの記法で洗練を書く。診断の文と案内の言葉 (多重度・束縛子・等しさの例) も、主ラベルが v2 のファイルにあるなら v2 の書き方 (`many`・`lin`・`erased`・`[implicit a : K]`・`x === y`・`let lin x = …;`) で書く (BUG-0122。E0301・E0303〜E0305・E0507・E1200 の能力・E1240・E1250〜E1252、W0310)。legacy のファイルの文と案内は変わらない。

### 7.6 コードの一覧

| コード | 意味 |
|--------|------|
| E0301 | 線形な値を多重度 ω で束縛・使用した。`Type` の型変数を線形な型で具体化した |
| E0302・E0306 | 線形な値を消費していない (`Drop`・`Release` がない)、分岐ごとに使い方が違う |
| E0303・E0304 | 線形な値 (を保持する束縛子) を 2 回以上使った、多重度 0 の変数を実行時に使った |
| E0305・E0307 | 線形な値を ω で使うクロージャ・ω の位置・トップレベルに置いた、`Release` しか持たない値を純粋な式で捨てた |
| W0308・W0310 | 終了処理を持つ値を保持する束縛子を使わなかった (リーク)、型が `Lazy` を含むトップレベルの値 |
| E0501 | 洗練・契約の義務を示せない (反例を示す。`False` になる・Z3 がない・実行時に検査できない場合も) |
| E0502・W0503 | 停止を示せない (尺度が減らない・負になりうる)、Z3 が決められなかった (実行時に検査する) |
| E0504〜E0507 | `total` の関数が全域でない、型の中・証明・消去される値で全域でない関数を使った |
| W0507 | `--contracts=check` で、示せなかった義務を実行時に検査する |
| E1001 | 字句の誤り (v2 ではタブ・`ω`・ブロックコメント・`/*` か `*/` を含む演算子も)、`cirka.toml` の誤り (`edition` の不一致を含む) |
| E1002 | 構文の誤り (legacy とほかの言語の書き方を含む) |
| E1003・E1004 | 宣言の位置の誤り、対応しない宣言 (`mutual`・トレイトのメソッドの尺度) |
| E1005 | 宣言の形の誤り (修飾子・型のない仮引数・複数の名前の仮引数・`-> R` のない `fn`・尺度) |
| E1006 | `trait`・`impl` に書けない宣言と角括弧の項目、`private` な `impl` |
| E1007 | `extern` の誤り (知らない呼び出し規約・本体のある extern の関数・ライブラリの名前でない `link`) |
| E1008 | 契約を書けない所 (`trait` のメソッド・`effect` の操作・`main` の `requires` など) |
| E1009 | ライブラリの外の `prim`・`trusted` |
| E1010・E1011 | v2 の入れ子が深すぎる (256 段を超える)、ファイルの構文が読むモードと違う |
| E1012・E1013 | `cirka fmt --to-v2` が v2 に書けない形、`cirka fmt` に legacy と決まったファイルを渡した |
| E1101 | 定義されていない名前 (v2 の宣言していない型変数を含む) |
| E1102〜E1106 | 曖昧な名前、重複した定義、見つからないモジュール・読めないファイル (`cirka.toml` を含む)・パスと違う `module` の名前、循環 import、非公開の名前 |
| E1107 | シグネチャのない定義、定義のないシグネチャ、`main` がない、ライブラリのパッケージを `build`・`run` した |
| E1108〜E1111 | 構築子でないパターンの頭、パターンの中の重複した変数、結合の宣言の衝突、結合の違う同じ優先順位の演算子 |
| E1112〜E1114・E1117 | テストの名前の重複、`tests` の中の名前をテストの外で使った、Prelude がない、能力でないテストの引数 |
| E1115・E1116 | トレイトにないメソッド、導出できない |
| E1118〜E1120 | 依存の誤り、依存していないパッケージの import、import の別名の誤り |
| E1121〜E1123 | 型の中で使えない名前 (§4.10)、`effect` の宣言の誤り、シグネチャの循環 (§4.10) |
| E1200 | 型の不一致 (正規化して示す) |
| E1201・E1203・E1204 | 不正なデータ型・構築子の宣言、`Type` のデータ型の `LType` のフィールド、関数でない値の適用・多すぎる引数 |
| E1210・E1211・E1220 | 暗黙引数・`_` を推論できない、ホール、型検査中の評価の燃料切れ・終わらない洗練の別名 (BUG-0082) |
| E1230・W1231・E1232 | 網羅的でない照合、到達しない選択肢、添字を単一化できない依存パターン照合 |
| E1240 | 型・宇宙を実行時に使った |
| E1250〜E1252 | 制約がトレイトでない・孤児実装・重なる `impl` (トレイト)。`rewrite` の証明が等式でない・置き換える式が目標にない・`with` で線形な値を調べた (証明) |
| E1253〜E1257 | インスタンスがない・選べない (効果の行を決められない場合を含む)、定義も既定もないメソッド、頭にない型変数、スーパートレイトの循環 |
| E1258・E1259・E1261 | 共有できる型に `Drop`・`Release` を実装・導出した、`Send`・`Has` (コンパイラが解くトレイト) の `impl` を書いた、`Send` でない値を別のスレッドへ渡した |
| E1260・E1262 | `?` の誤り、行にない効果の操作を使った |
| E1263 | 洗練された型でインスタンスを選んだ (`impl` の頭・制約・型に書いた制約・`Has`・スーパートレイト・`impl` の変数の種・使う所。§4.8.2) |
| E1264 | 暗黙の仮引数の型の中に洗練がある (検査されない。外側の層は検査する。§4.8.2。BUG-0117) |
| E1270〜E1273 | 境界を越えられない型、同じ記号の違う渡し方、extern の宣言の誤り、可変長の誤り |

E1250〜E1252 はトレイト (v0.0.2) と証明 (v0.0.4) で同じ番号を使い、メッセージで区別する。v0.1.0 で加えたコードは E1010〜E1013 (v2 の入れ子・構文のモード・
`fmt` の変換)、E1123 (シグネチャの循環)、E1263 (洗練とインスタンス)、E1264 (暗黙の仮引数の洗練)、W0507 の使い方 (`check` の実行時の検査)、W1231 の使い方 (変数の組の
`match`)。E1220 は終わらない洗練の別名にも、E1240 は型を実行時に渡す適用にも使う。

## 8. ツール

### 8.1 `cirka` コマンド

```
cirka <build|run|check|test> [options] FILE.cirka | DIR (cirka.toml のあるディレクトリ) | FILE.core
cirka fmt [--check] [--stdout] [--to-v2 [--no-sorts]] [--syntax=legacy|v2] [--error-format=human|json] [FILES...]
cirka bindgen [options] HEADER.h [-o FILE] [-- CLANG-ARGS...]
cirka --version                # CirkaLang v0.1.0
```

フロントエンドの選択肢は `--syntax=legacy|v2` (§1.2)・`--contracts=verify|check|off` (§4.9.3)・`--libraries=trust|verify` (§1.4)・
`--extern-items=used|all` (§5.5)・`--error-format=human|json` (§7.2)・`--dump=rn,tt` (名前解決したプログラムと TT を書く。TT は
プログラムの構文の表記)・`--time-passes` と、`test` の `--filter=S` (名前に `S` を含むテストだけ)。最適化 (`-O0`〜`-O3`)・ランタイム・
出力などは共通のドライバの選択肢である ([01-architecture.md](../01-architecture.md))。

### 8.2 `cirka fmt` (ADR-165)

`cirka fmt` は v2 のモジュールを 1 つの正規の形に書く (`cirkalang-fmt`)。コメントと仮引数の書き方は、パーサが AST の外に返す表層の
表から読む (ADR-166)。

- 幅 100・字下げ 2。波括弧の並び (ブロック・`match`・`do`・宣言のブロック) は、ソースで 1 行で幅に収まれば 1 行、そうでなければ
  1 項目 1 行。`else if` の連なりは全体で 1 つの並びとして決める。適用・演算子・関数の頭は幅を超えたときに折り返す。
- 適用の最後の引数と演算子の列の最後の項 (閉じた形・本体が閉じた形のラムダ・空でない組とリスト) は、ほかの項とともに 1 行に
  収まればその行から続ける (`f a (\x => do {`)。この選択は幅とほかの項だけで決まり、整形は冪等である。
- 正規の形: 本体が 1 つの `do` は外側のブロックを省いた `do { … }`、`ensures (r => p)`、`else if`、宣言のブロックの項目と `match` の
  選択肢の後の `;` (最後にも)。`do` とブロックの最後の項目の後の `;` は書かない。空行は 1 行にまとめ、リテラルは書いたとおり (`0xFF`・`1_000`)。
- コメントは位置の順にすべて残す。毎回、出力を構文解析し直して、AST (位置を除く)・コメントの並び・ラベルが同じことを確かめ、
  違えばファイルを変えずに内部エラーとして報告する。
- ファイルとディレクトリ (の `*.cirka`) をその場で、変わったときだけ書き換える。FILES がなければ標準入力から標準出力へ。
  `--stdout` は書き換えずに出力する (ファイルは 1 つ)。`--check` は書き換えずに「would reformat: F」を示し、整形の要るファイルが
  あれば 1 で終わる。`--check` と `--stdout` は一緒に使えない。
- ファイルの構文は `--syntax=` → 最も近い `cirka.toml` → 既定 (v2) で決める。legacy と決まったファイルは整形しない: v2 として
  読めれば E1011 (`cirka fmt --syntax=v2` を案内)、そうでなければ E1013「`cirka fmt` formats the v2 syntax, and `F` is read in the legacy
  syntax」(`--to-v2` での変換を案内)。

### 8.3 `cirka fmt --to-v2` (ADR-167)

legacy のモジュールを (テストも) 名前解決し、推敲して、AST を v2 の AST にし、整形して書く。変換は AST が同じになる書き換えと、
次の同値な書き換えだけである。

| legacy | v2 |
|--------|-----|
| 複数の節 | 1 つの `fn` と、変数でない列への `match` (2 列以上は変数の組への `match`。§4.5 で費用 0)。仮引数の名前はシグネチャ・全節で同じ変数・最初の節の変数・`x0`・`x1` … の順に選ぶ |
| 節の尺度 `decreasing m` | 関数の頭の `decreasing (m)` |
| 自動で束縛した型変数 | `implicit x : _` (`impl` は `erased x : _`)。推敲で種が分かれば `Type`・`LType` (`--no-sorts` は `_`) |
| ω になる `impl` の変数 `{n : Int}` | `many n : Int` (§4.2) |
| `requires p` (最後の明示的な仮引数の洗練) | その仮引数の `refined(x : A \| p)`。v2 の `requires` には持ち上げない |
| `let f x = e`・`case` | `let f = \x => e`・`match` |
| `(x, y : A)`・`f, g : T`、定数 `n : Int` | 1 つずつ、`fn n() -> Int` |

- **保証**: 変換した結果を v2 で構文解析し直して変換した AST と同じことと、v2 のモジュールとして名前解決できることを確かめる (できな
  ければ内部エラー)。意味は変わらない (同じ AST・同じ推敲)。
- v2 に書けない形は E1012 で、ファイルを変えずにすべてまとめて報告する: v2 の予約語の名前、演算子 `===` と `/*`・`*/` を含む演算子、
  明示的な仮引数の後の暗黙の仮引数、使われない節、引数の数の違う節、変換できない尺度、`borrow`・`borrowIO` の関数としての使用、
  大域の名前と同じ `impl` の変数、v2 の上限を超える入れ子。
- legacy で読むモジュールのうち v2 としてだけ読めるもの (前に変換したもの) は v2 で読むので、パッケージを 1 ファイルずつ変換できる。
- 2 段で書く: すべてのファイルを変換できたときだけ書き、1 つでも変換できなければ何も書かない (注「no file was written: N of M files
  cannot be converted」)。書いたら `cirka.toml` の `syntax = "v2"` を案内する。`--to-v2 --check` は何も書かず、変換できない形だけを
  報告する。`--to-v2` と `--syntax=v2` は一緒に使えない。

### 8.4 `cirka bindgen` (ADR-160、未決事項 32)

`cirka bindgen` は C のヘッダを libclang で解析して extern の宣言を書く (ほかの選択肢は [08-ffi.md](../08-ffi.md))。

- `--syntax` の既定はコンパイラの既定の構文 (v0.1.0 では v2)。`achc bindgen --syntax` は使い方の誤り (終了コード 2)。
- v2 の出力は `module M;`・`import Foreign;`・`extern "C" link "l" { … }` の中の `type`・`const`・`enum`・`[packed] struct`・`union`・
  `fn f(x : A, B, ...) -> IO R;` で、legacy の出力と同じ宣言になる。関数ポインタの型 `T` には `fn dyn_T(…) = "dynamic";` と
  `fn wrap_T(…) = "wrapper";` を書く。表せない型は `()` にし、行末に `-- unsupported: …` を書く。
- 両方の構文の予約語と v2 だけの予約語を避ける: その名前のフィールドと引数は後ろに `_` を付け、その名前の関数は注釈を書いて飛ばす
  (§11 の項目 33)。C の名前の重なりと CirkaLang の名前にない文字は直す (BUG-0084)。
- **整形** (未決事項 32): `--syntax=v2` の出力は `cirkalang-fmt` で整形する (`cirka-bindgen` は整形器に依存しないので、`cirka` が整形の
  関数を渡す)。整形に失敗したとき (bindgen か整形器の不具合) は、整形していないテキストを書いて警告を出し、終了コードは 0 (宣言は揃っていて、違うのは配置だけ)。
  `--error-format=json` では同じ警告を JSON で書く。legacy と aCHC の出力は整形しない。
- `vulkan_core.h` (VK_HEADER_VERSION 275) の v2 の出力は、整形しないと 21,649 行 (100 桁を超える行 2,502)、整形すると 30,826 行 (194。整形器が分けられない項目: `const`・
  `type`・ビットフィールドの行末の注釈・名前の長い列挙の定数)。生成は整形で約 1.2 秒 (約 2.1 倍) と約 64 MB 増える (Docker のリリースビルド、3 回ずつ交互の中央値:
  整形する 2.30 s・約 152 MB、しない 1.10 s・約 88 MB。4 コアで負荷平均 7.7〜8.9 の中で測ったのでばらつきが大きい)。整形した出力は `cirka fmt --check` を通り
  (0.82 s・約 81 MB)、それを import する `cirka check` は整形しない出力と中央値の比 1.04 (ばらつきの中。約 446 MB)。標準ライブラリの `Vulkan/Sys.cirka` はこの整形した出力。

## 9. legacy のモード

`--syntax=legacy` か `cirka.toml` の `syntax = "legacy"` で、v0.0.7 の構文 (レイアウト規則・`case`・節・`=`・`{a : K}`・`ω`・タブ・
ブロックコメント。[spec-v0.0.1.md](spec-v0.0.1.md) §2〜§3 と各版の追加) を読む。legacy のパッケージも `edition = "0.1.0"` を書く。
legacy のモジュールは v2 と同じ AST になり、同じ規則で推敲・検査する。v0.0.7 のまま残るもの:

- 型の中の束縛されていない小文字の名前は暗黙引数になる。`impl` の変数の多重度は種で決める (値の種なら ω、型の種なら 0。種が `_` の
  変数は頭を推敲した後で決め、種・前の変数・解けない種なら 0、値の種なら ω。BUG-0072)。
- `requires p` は最後の明示的な仮引数の洗練 (§4.9.2)。借用の糖衣は `borrow x as a in e` (`in` の後は本体)。診断は legacy の表記 (§7.5)。

v0.1.0 の変更のうち legacy のモードにも及ぶもの:

| 変更 | 節 |
|------|-----|
| 関数の型は宣言の順によらない (E1123。E1121 の緩和) | §4.10 |
| 変数の組への `case (x, y) of` は節と同じ照合、`partial` な関数の `case` の欠けた場合は `panic` | §4.5 |
| 関数の値の強制子、関数の型の中の厳密な比較、データ型と `IO` の引数の変性、トレイトの制約の型変数は基の型、型の別名の展開 | §4.8 |
| 尺度は、示せなければ仮引数の洗練 (事前条件を含む) を、すべての再帰呼び出しがそれを満たすときだけ仮定する、関数型の変数の適用は結果の洗練を仮定する (受け付けるプログラムが増える) | §4.7・§4.8 |
| 消去される引数の検査の持ち上げ (BUG-0075)、型を実行時に渡す適用は E1240、`exit` の終了コード | §4.9.3・§4.11・§5.3 |
| `effect` の操作の `requires` は E1008 (v2 と同じメッセージ)、`ensures` の E1121 の後の E1200 を出さない (BUG-0073 (a)・(b)) | §4.9.1・§4.10 |
| `--error-format=json`、書き誤りの案内、E1011、診断のまとめ (BUG-0085)、`(\x => 1) 5` の型 (BUG-0083) | §7 |
| `cirka bindgen --syntax=legacy` の名前 (BUG-0084)、libclang の探し方 (BUG-0086) | §8.4 |

## 10. 確定した未決事項

[12-cirkalang.md](../12-cirkalang.md) §9.1 の未決事項のうち、v0.1.0 で確定したもの。

| 項目 | 結論 | 節 |
|------|------|-----|
| 8 | 制約の記法は角括弧だけ。型の中の `C a => T` は E1002 で `[C a] -> T` を案内する。スーパートレイトは `trait Ord[Eq a](a : Type)` | §3.3 |
| 9 | `with`・`rewrite` はブロックの形のまま。`===` は演算子より弱く `->` より強く、連ならない | §3.1 |
| 10 | extern の記号は `= "sym"`。`type`・`const`・`packed`・`link`・`as` は文脈の語 | §2.1 |
| 12 | 既定の構文を v2 にし、同じ版でライブラリを v2 にする。`edition` は `"0.1.0"` の完全一致 | §1.2・§1.3・§1.4 |
| 18・26・33 | v0.1.X に送る (スコープを持つ型変数・関数以外の宣言の型で関数を使うこと・bindgen の名前の付け替え) | §11 |
| 19 | (i) 略記 `[implicit a]` は入れない (E1002)。(ii) v2 の `impl` の `implicit` は多重度 0、実行時に渡す変数は `many n : K` | §3.4・§4.2 |
| 22・35 | legacy の `requires` は最後の明示的な仮引数の洗練のまま。`--to-v2` は `refined(…)` に書く。`--lift-requires` は v0.1.X | §4.9.2・§11 |
| 23 | 洗練の含意による部分型付けは入れない。`ensures` は型の最後の結果を洗練する | §4.8.1・§4.9.2 |
| 25・29 | 尺度の検査は、示せなければ仮引数の洗練 (事前条件を含む) を、すべての再帰呼び出しがそれを満たすときだけ仮定する。関数型の変数の適用は結果の洗練を仮定する | §4.7・§4.8 |
| 27・28・30・31 | 洗練は、データ型とプリミティブの型の引数では変性で比べ (BUG-0080)、トレイトの制約がかかる型変数では基の型で具体化し (既定も基の型。BUG-0081)、型の別名を展開して探す (BUG-0082)。インスタンスの解決に関わらせず、インスタンスを選ぶ型の洗練は E1263 (BUG-0114・BUG-0121) | §4.8 |
| BUG-0073 | プリミティブだけの洗練を使うトレイトのメソッドの契約は関数の契約と同じ。関数やメソッドを使うものは E1121 のまま (v0.1.X)。`ensures` の E1121 の後に E1200 を出さない。legacy の `effect` の `requires` は E1008 | §4.10 |
| BUG-0075 | 消去される引数の示せない洗練は、実行される適用では適用の前に持ち上げて検査し、実行されない所では E0501 | §4.9.3 |
| 32 | `cirka bindgen --syntax=v2` の出力を `cirkalang-fmt` で整形する | §8.4 |
| 34 | 主なラベルが v2 のファイルにある診断と `--dump=tt` は v2 の表記 | §7.5 |
| BUG-0050 | 終了コードは `Int` のまま (0〜255 はそのまま、ほかは 255)。シグナルによる終了は出さない | §5.3 |

## 11. 対象外 (v0.1.X 以降)

v0.1.0 に入れず、v0.1.X 以降で扱うもの。

| 項目 | 内容 |
|------|------|
| 未決事項 18 | スコープを持つ型変数: 角括弧で宣言した型変数を関数の本体 (`let y : a = x;`・ラムダの束縛子の型) で使うこと。今は E1101 |
| 未決事項 26・BUG-0073 (d) | 関数以外の宣言 (データ型・型の別名・構築子の添字) の型と、`trait` のメソッド・`effect` の操作の洗練と契約で、関数とトレイトのメソッドを使うこと。今は E1121 |
| 未決事項 33 | bindgen で、予約語などの名前の C の関数を、記号を付けて別の名前で宣言すること (`fn match_(x : CInt) -> IO CInt = "match";`)。今は飛ばす |
| `--lift-requires` (未決事項 35) | `cirka fmt --to-v2` で legacy の `requires` を v2 の `requires` (関数全体の事前条件) に持ち上げること |
| 含意による部分型付け (未決事項 23) | `refined(x : Int \| x > 1)` の値を、関数の型やデータ型の引数の中の `refined(x : Int \| x > 0)` の所で使うこと。今は一階の位置の義務として示すだけ |
| 終了と標準ライブラリ | `ExitCode` の型とシグナルによる終了、標準ライブラリの設計 (FEAT-0301) |
| panic のアンワインド | panic で終了処理 (`Drop`・`Release`) を実行すること (FEAT-0302。v0.1.0 は含めない。panic はこれまでどおり標準エラーに書いて終了コード 1) |
| 効果・セッション型・能力の拡張 | 継続を捕らえるハンドラ・効果の中の線形な値・効果の推論、セッション型の拡張、能力の減衰 |
| Core の簡約 | `let x = e in x` の簡約 (BUG-0112)、積の合流の欄の評価済みの扱い (BUG-0113)。共通基盤の `cirka-core` (aCHC も使う) にかかり、移行の前後の性能と IR の差の出どころを分けるため送った |
| 洗練の層でのインスタンスの照合 | トレイトが型の値を作るかで分け、受け取るだけのトレイトでは洗練を保つこと (BUG-0114・BUG-0081)。それまで洗練をインスタンスの解決に関わらせず E1263 (§4.8.2) |
| `impl` の変数の種の洗練の証明 | 種の洗練を使う所で前提条件と同じに証明・検査すること (BUG-0121)。今は E1263 |
| 洗練の含意による部分型付け | §4.8.1 の「含意による部分型付け」の行と同じ。`ensures` が関数型の結果で最後の結果を洗練することは変えない |
| 型の変数の下限を集めて後で解く仕組み | 洗練のある値とない値を同じ型の変数に渡す順に依らない型付け (§12) |
| 注釈のないラムダの仮引数の型 | 引数より先に推敲する注釈のないラムダの仮引数を、後の引数の洗練型で解くこと (BUG-0115) |
| 終わらない型の計算の検出の速さ | 引数が育つ型の計算が E1220 になるまでの時間 (BUG-0116) |
| 標準ライブラリの設計・パッケージマネージャ | FEAT-0301 |

## 12. 既知の制限

- **契約の検査と線形な変数** (未決事項 24): `--contracts=check` の検査の述語が呼び出し側の線形な変数を使うと、その値は検査と呼び出しの
  2 か所で使われる。参照数で正しく動き、リークもないが、多重度の規則の外で、一意な値の再利用を妨げうる。`requires$` の置き場所は
  名前を過大に近似するので、束縛子が仮引数を隠す述語では、部分適用を必要以上に制限することがある。
- **`--to-v2` が書く種** (未決事項 36): `Type`・`LType` だけ。ほかの種 (`Nat` の添字の変数など)・`impl` の変数・推敲にエラーのある
  モジュールでは `_` を書く (意味は同じで、推論に任せる)。
- **`--to-v2` が変換できないモジュール** (未決事項 38・39): `--to-v2` はテストも変換し、コンパイラと同じく Prelude を読むので、
  テストを除いてだけビルドできるモジュールと、Prelude のトレイトと名前が重なる (Prelude なしでだけ正しい) モジュールは変換できない。
- **洗練型で具体化した制約付きの多相な関数** (BUG-0081): 結果の洗練は失われる (`maximum`・`sort` など)。制約のある所では、ラムダの束縛子に洗練を書く
  (§4.8.1)。洗練を落とせない不変の位置 (`Cell nz`・`UArray nz`・`Either nz Int` の `do`・`Eff (State nz :: es)`) は E1200 になる。
- **洗練の比較の限界** (BUG-0080): 洗練を加えられるのは値を 1 つずつ照合する所 (リテラルの要素・`pure` に渡す値・`map` の関数の結果・構築子のフィールド) だけ。
  述語の含意は示さない (`refined(d : Int | d > 0)` を `refined(d : Int | d /= 0)` の所で使うと E1200)。型の変数は最初に照合した値の型 (洗練型ならそのまま) に解かれ、
  後の値はその型に照合するので、結果が引数の順に依る (`append nzs ints` は E1200、`append ints nzs` は `List Int` として通る。洗練のない値を先に渡すか、洗練された値に洗練のない
  型を書く)。型の別名を通して使うデータ型の仮引数は不変になる (別名の本体は変位の計算の後に推敲される)。F2 (結果を先に単一化する) は、期待する型に共変・不変の位置の洗練が
  あると反変の位置の洗練も含めて全体を先に単一化するので、反変の位置に要らない印が付きうる (健全で、示せない義務になりうる)。構築子の値の引数は型の仮引数も含めて厳密に
  比べる (`Refl : forget [1] = [1]` は E1200)。
- **メタ変数の洗練** (BUG-0115): 注釈のないラムダを、洗練された要素のリストを取る多相な関数の前の引数に書くと、ラムダの仮引数は基の型になり、本体で洗練を示せない
  (`verify` で E0501、`check` で実行時の検査)。仮引数に洗練を注釈すれば通る。
- **終わらない型の計算** (BUG-0116): 引数が育つ型の計算 (`spin (S n) = spin (S (S n))`) は E1220 になるまでに長くかかる (引数が育たないループは約 2 秒)。
- **消去される引数の検査** (BUG-0075): §4.9.3 の限界 (引数の値の中の印は、示せなければ `check` でも E0501)。
- **長い式と深い入れ子** (BUG-0069・BUG-0071・BUG-0089): 長い式 (演算子の列・リストのリテラル・`else if` の連なり) の推敲と Core への
  変換は超線形で、深い式では (v2 でも) スタックを使い切って異常終了する。legacy の構文解析は入れ子の深さに上限がない (v2 は 256 段で
  E1010)。-O2 の正格性解析と効果の解析も長い式で 2 乗に近い。legacy の構文解析は入れ子の束縛子 `(x : (y : …))` に指数的な時間をかける。
- **`--to-v2` と深い入れ子** (BUG-0110): 数千段の入れ子の legacy の宣言では、E1012 を出すまでに段数の 2 乗の時間とメモリを使う。
- **入れ子のラムダ** (BUG-0088): 注釈のない入れ子のラムダをその場で 2 つの引数に適用すると、内側の仮引数の型が解けない。
- **E0304 の重複** (BUG-0124): 消去された変数での場合分けは、同じ位置で E0304 を 2 回報告する。
- **Core の簡約** (BUG-0112・BUG-0113): `let x = e in x` と積の合流の欄は、広く簡約されない。実行時間の差は小さい。
- **宇宙の階層がない**: `Type : Type` なので、論理としては矛盾する証明を書きうる。型の中の止まらない計算は燃料 (E1220) で止める。
- **legacy のタブ** (未決事項 17): legacy のファイルのタブを含む行のキャレットは、タブを幅 4 と数える。v2 ではタブが E1001。

## 13. 例

```
module Main;

fn clamp(lo : Int, hi : Int, x : Int) -> Int requires (lo <= hi) {
  if (x < lo) { lo } else if (x > hi) { hi } else { x }
}

total fn sumBelow(n : Int) -> Int requires (n >= 0) decreasing (n) {
  if (n == 0) { 0 } else { (n - 1) + sumBelow (n - 1) }
}

fn average(xs : List Int) -> Int {
  let n = length xs;
  if (n > 0) { divNZ (sum xs) n } else { 0 }
}

fn main() -> IO () do {
  print (clamp 0 10 42);
  print (sumBelow 10);
  print (average [3, 4, 5])
}

tests {
  test "clamp keeps values in range" do {
    assertEqInt (clamp 0 10 (-5)) 0;
    assertEqInt (clamp 0 10 7) 7
  }
}
```

- `clamp 0 10 42` の事前条件 `0 <= 10` は評価で示す。
- `sumBelow (n - 1)` の事前条件 `n - 1 >= 0` と、尺度 `n` が減り負にならないことは、事前条件 `n >= 0` と経路の条件 `n /= 0` から示す
  (未決事項 25)。
- `divNZ (sum xs) n` の `n /= 0` は経路の条件 `n > 0` から示すので、ゼロ除算の検査も除く (§4.9.4)。`requires` と `decreasing` は
  実行時に何も残さない (`clamp`・`sumBelow` の生成コードは `--contracts=off` と同じ。`average` の `divNZ` は `off` ではゼロ除算を検査する)。
