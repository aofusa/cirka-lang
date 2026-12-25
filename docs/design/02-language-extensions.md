# 02. aCHC 言語仕様 (Haskell への拡張)

本書は aCHC (第一段階の試作A) が受け付ける言語を定義する。ベースは **Haskell 2010 Report**。本書は差分のみを記す。
aCHC は前期と後期に分けて進める (ADR-025, ADR-027)。前期 (H1–H4) の目的は「既存の Haskell が GC なしで動くか」と「所有権拡張の書き味」の検証で、本書の大部分はこの範囲を定める。
後期 (H5–H7) では、CirkaLang ([12-cirkalang.md](12-cirkalang.md)) で先に検証した依存型・検証機能・効果システムを Haskell の拡張として取り込み、
`GADTs`・`TypeFamilies`・`DataKinds`・`FunctionalDependencies` なども扱う。後期の詳細は [14-achc-advanced.md](14-achc-advanced.md)。
型規則の詳細は [03-type-system.md](03-type-system.md)、実行時の意味は [04-memory-model.md](04-memory-model.md)。

## 1. ソースファイルと言語モード

| 拡張子 | モード | 既定で有効な拡張 |
|--------|--------|------------------|
| `.hs` | **Haskell モード** | なし (Haskell 2010 + `{-# LANGUAGE #-}` で明示した拡張) |
| `.chs` | **Cirka モード** | `CirkaOwnership`(下記。`LinearTypes` を含む)、`BangPatterns`、`LambdaCase`、`ScopedTypeVariables` |

- `.hs` に `{-# LANGUAGE CirkaOwnership #-}` を書けば `.chs` と同等になる。
- 両モードのモジュールは相互に import できる。`.hs` 側から見た Cirka 型(`Unique a` など)も通常の型として扱われ、
  型検査規則(線形専用の種など)は **定義側・使用側どちらのモードでも常に適用** される(健全性のため)。
- モードの違いは「新構文が使えるか」と「所有権に関する診断の既定レベル」だけで、**意味(評価結果)は変わらない**。
- モジュール `A.B` は、探索ルート (主ファイルのディレクトリ。パッケージでは `achc.toml` のソースのディレクトリ。最後にライブラリ `lib/cirka-base`) を順に見て、
  最初に見つかった `A/B.hs` (なければ `A/B.chs`) から読む。ファイルのパスは、探索ルートから下の各要素がモジュール名と
  **大文字と小文字まで完全に一致する** ときだけ一致する (親ディレクトリの一覧と比べる)。**どのファイルシステムでも同じ** で、
  大文字と小文字を区別しない macOS・Windows でも `prelude.hs` は `Prelude` ではなく、`data/list.hs` は `Data.List` ではない (BUG-0179)。
  見つけたファイルが別のモジュールを宣言していれば、ファイルと両方の名前を挙げて E0201。
- **1 ファイルは 1 モジュール** (BUG-0179): 同じファイル (正規化したパス) は 1 つのモジュール名でしか読めない。
  - import の連鎖が、まだ読み込み中のモジュールのファイルに戻れば、循環として E0201 (`import cycle: Main -> Helper -> Start`)。自分自身の import もこれ。
  - 循環なしに別の名前でたどり着いたとき (シンボリックリンク、重なった探索ルート: 主ファイルのディレクトリ `src/App` とライブラリの `-L src` が
    `Util` と `App.Util` の両方で同じファイルに届く、など) は、「ファイルは既にモジュール `A` として読み込み済みで、`B` にもなれない」として E0201。
    二つのコピーを別の型として読むと `Util.T` と `App.Util.T` が食い違うので、拒否する。注記が最初に読み込んだ側を指す。
- 限界: 読み出し権限のないディレクトリ (実行権限だけ) は一覧にできないので、その中は名前で開く従来の確認になり、大文字と小文字は確かめない。
  名前は Unicode の正規化をせずバイト単位で比べるので、非 ASCII のモジュール名は、ファイル名と同じ正規化形 (NFC・NFD) で書く
  (HFS+ は NFD で保存する。正規化を考慮した比較は BUG-0189)。

### 1.1 `CirkaOwnership` が有効にするもの

`LinearTypes` + 以下の Cirka 拡張:

| 拡張名 | 内容 | 節 |
|--------|------|----|
| `CirkaUnique` | `Unique` 型、種 `LType` | §3 |
| `CirkaDrop` | `Drop` / `Release` による自動解放 (RAII) | §4 |
| `CirkaBorrow` | `borrow` 構文糖 | §5 |
| `CirkaRegions` | `region` 構文糖 | §6 |
| `CirkaExtern` | `extern "C" where` ブロック、`import "C"` | §7 |

個別に有効化することもできる。型・関数は `Cirka.*` モジュールに定義され、構文糖はそれらへの脱糖にすぎない。

### 1.3 所有権の診断レベル (`ownership = off|warn|strict`)

Haskell モードのモジュール (`.hs` で `CirkaOwnership` のないもの) の所有権に関する診断の重大度を、
`--ownership=off|warn|strict` (`achc.toml` の `[compiler] ownership`。コマンドラインが優先) で選ぶ。`achc` の既定は `warn`。
Cirka モードのモジュールは常に `strict`。

| 診断 | `off` | `warn` | `strict` |
|------|-------|--------|----------|
| リークだけに関わるもの: E0302 (線形値を消費していない)、E0304 (`Release` のみの値を純粋な文脈で捨てた) | 報告しない | 同じコードの警告 | エラー |
| メモリ安全性に関わるもの: E0301, E0303, E0310, E0320 | エラー | エラー | エラー |
| 例外の経路のリーク: W0305 (`Drop`・`Release` のない資源の線形値が `do` の文をまたいで生きている。FEAT-0145) | 報告しない | 警告 | 警告 |

- 消費されない線形値も Perceus の RC で解放されるので、リークだけの診断を緩めても安全性は損なわれない
  (`Release` の資源は解放されずに残る)。二重使用・線形専用値の無制限な束縛・借用の脱出は一意性と in-place 更新の
  前提なので、どのレベルでも緩めない (ADR-042)。
- W0305 は `strict` でもエラーにしない。例外の経路を通るか (アンワインドの様式か) は DCE の後に `catch` が残るかで決まるので、
  エラーにすると中止の様式の正しいプログラムを拒む ([03-type-system.md](03-type-system.md) §8)。
- 診断はモジュールごとに決まる: 線形値を束縛した位置のファイルのモードによる。
- 実装 (FEAT-0125): 型検査器 (`achc_typeck::Ownership`) が線形性検査の診断を振り分ける。`.chs` の既定の拡張は
  構文解析器に既定として渡し (`achc_syntax::CHS_EXTENSIONS`)、AST の pragma には加えない。共通のドライバは
  知らない `--名前=値` のオプションをフロントエンドに渡す (`Options::frontend_flags`)。

### 1.2 サポートする GHC 拡張

**前期** は差分テストと `cirka-base` に必要なものに限る (FEAT-0118):
`BangPatterns`, `ScopedTypeVariables`, `LambdaCase`, `TupleSections`, `MultiWayIf`,
`RankNTypes` (注釈必須), `MultiParamTypeClasses`, `FlexibleInstances`, `FlexibleContexts`,
`GeneralizedNewtypeDeriving`, `KindSignatures`, `LinearTypes`, `Strict`, `StrictData`。
型検査での扱いと制限 (入れ子の `forall` は注釈から決まる型だけ) は
[03-type-system.md](03-type-system.md) §7.2。

**後期 (H5、CirkaLang v0.0.4 の後)** に追加する高度な型拡張 ([14-achc-advanced.md](14-achc-advanced.md) §2):
`GADTs`, `ExistentialQuantification`, `TypeFamilies`, `DataKinds`, `PolyKinds`, `FunctionalDependencies`, `TypeOperators`,
`ConstraintKinds`, `RankNTypes` (完全), `GHC.TypeLits` 互換の型レベル `Nat` / `Symbol` (FEAT-0140〜0144)。H6 以降の依存型・検証・効果の拡張は同書 §3, §4。
このうち `GADTs`・`GADTSyntax`・`ExistentialQuantification`・`ExplicitForAll` は FEAT-0140 で対応した (同書 §2.1)。
`FunctionalDependencies` と多引数クラスのスーパークラス、`forall` 型の α 同値は FEAT-0143 で対応した (同書 §2.3)。
`TypeFamilies` (open / closed / 関連型族、データ族、型シグネチャ・インスタンスの文脈の `~`) は FEAT-0141 で対応した (同書 §2.7)。
`DataKinds`・`PolyKinds`・`TypeOperators`・`ConstraintKinds`・`ExplicitNamespaces`・`StandaloneKindSignatures` と種の推論・検査は
FEAT-0142 で対応した (同書 §2.8)。制約の種の族と制約の変数は FEAT-0158。型レベルの自然数・文字列のリテラルと
`GHC.TypeNats` / `GHC.TypeLits` (組み込みの族・`KnownNat`・`KnownSymbol`・多項式の正規化) と `NoStarIsType` は FEAT-0144 で
対応した (同書 §2.9)。
`UndecidableInstances` は受け付けるが、被覆条件はいつも緩い条件で、解決の深さを 200 段に限る。

サポートしない拡張を使うと、エラー `E0001 unsupported extension` を出す(黙って無視しない)。

## 2. 多重度 (Linear Haskell 互換)

GHC の `LinearTypes` と同じ構文・意味:

```haskell
f :: a %1 -> b         -- 線形関数: 引数をちょうど1回消費する
g :: a -> b            -- 通常の関数 (= a %Many -> b)
h :: a %m -> b         -- 多重度多相
e :: a %0 -> b         -- (Cirka 追加) 消去: 実行時に存在しない引数 (証明・型レベル用)

data Ur a where Ur :: a -> Ur a        -- 無制限値を線形文脈で運ぶ
```

- `%1` を `⊸` と書いてもよい (拡張の指定は不要。`UnicodeSyntax` の他の記号は未対応)。
- `let`/`where` 束縛の多重度は GHC と同じく注釈 `let %1 x = ...` で指定できる。省略時は推論(GHC と異なり aCHC は推論する: [03-type-system.md](03-type-system.md) §2.3)。
- **`%0` は aCHC の追加**。`%0` の引数は実行時に消去され、値を実行時に使うことは型エラー。
- データ構築子は線形関数 (`Just :: a %1 -> Maybe a`) として扱う。`Ur` だけはフィールドを無制限に束縛する。
- 前期の実装 (FEAT-0120) では `let %1 x = ...` の注釈はまだ書けない (推論のみ)。`Prelude.Linear` は linear-base の
  最小部分 (`Ur`/`unur`/`forget`、線形の `id`/`const`/`($)`/`(&)`/`(.)`/`swap`、`Consumable`/`Dupable`/`Movable` と
  基本型のインスタンス、`lseq`) を、`Unsafe.Linear` は `toLinear` を提供する。実装方式は
  [03-type-system.md](03-type-system.md) §2.4。

## 3. 一意性型 (`CirkaUnique`)

### 3.1 種 `Type` と `LType`

```haskell
Type   -- 共有可能な型 (通常の Haskell の型)。値は何度でも使える
LType  -- 線形専用の型。値は多重度 1 (または 0) でしか束縛できない
-- 部分種関係: Type ⊑ LType (共有可能な値は線形にも使える)
```

`Cirka.Ownership` が以下を提供する:

```haskell
type Unique :: Type -> LType
-- 値 Unique x : x への唯一の参照。破壊的更新が安全にできる。表現は x と同一 (ゼロコスト)

unique   :: a -> Unique a                       -- 必要ならコピーして一意にする (RC==1 なら O(1))
freeze   :: Unique a %1 -> a                    -- 一意性を捨てて共有可能にする (O(1))
-- 例: 可変配列
newArray :: Int -> e -> Unique (Array e)
write    :: Unique (Array e) %1 -> Int -> e -> Unique (Array e)   -- in-place
read     :: Unique (Array e) %1 -> Int -> (Unique (Array e), Ur e)
```

配列は `Cirka.Array` (要素は遅延・boxed) と `Cirka.Array.Unboxed` (`UElem` のインスタンス `Int`/`Double`/`Char`/`Bool`。
要素は正格で 8 バイトの語に格納) が提供する (FEAT-0123)。両者は同じ名前の API を持つ:

```haskell
newArray :: Int -> e -> Unique (Array e)
write    :: Unique (Array e) %1 -> Int -> e -> Unique (Array e)            -- in-place
read     :: Unique (Array e) %1 -> Int -> (Unique (Array e), Ur e)        -- 要素は WHNF まで評価される
length   :: Unique (Array e) %1 -> (Unique (Array e), Ur Int)
modify   :: Unique (Array e) %1 -> Int -> (e -> e) -> Unique (Array e)
swap     :: Unique (Array e) %1 -> Int -> Int -> Unique (Array e)
thaw     :: Array e -> Unique (Array e)        -- 他に参照がなければそのまま、あればコピー
fromListU :: [e] -> Unique (Array e)
(!)      :: Array e -> Int -> e                -- 以下は不変の配列 (freeze したもの) の操作
size     :: Array e -> Int
fromList :: [e] -> Array e
toList   :: Array e -> [e]
generate :: Int -> (Int -> e) -> Array e
accum    :: (e -> v -> e) -> Array e -> [(Int, v)] -> Array e   -- Cirka.Array のみ
```

範囲外の添字は実行時エラー (panic) になる。

### 3.2 利用者定義の線形専用型

```haskell
-- 種注釈で線形専用であることを宣言
type Socket :: LType
data Socket = Socket CInt

-- フィールドに LType を含むデータ型は自動的に LType になる (一意性の伝播)
data Conn = Conn Socket Buffer      -- Conn :: LType
```

型変数は既定で `Type`。線形専用型でも具体化できる多相関数を書くには種注釈が必要:

```haskell
swap :: forall (a :: LType) (b :: LType). (a, b) %1 -> (b, a)
swap (x, y) = (y, x)

dup :: a -> (a, a)      -- a :: Type なので Unique X では呼べない (型エラー)
```

組み込みのタプル・`Maybe`・`Either`・リストは **種多相** で、要素の種の上限が全体の種になる
(`Maybe (Unique X) :: LType`)。

前期の実装 (FEAT-0121) では、種の注釈は `type T :: k` (StandaloneKindSignatures の形)・`forall (a :: LType)`・
クラス引数の `(a :: LType)` で書く。`LType` は `Data.Kind` からも import できる (書かなくてもよい)。
線形専用かどうかの判定と検査の方式は [03-type-system.md](03-type-system.md) §2.5。

## 4. RAII: `Drop` と `Release` (`CirkaDrop`)

```haskell
-- 純粋な解放: メモリやオフヒープ領域を返すだけで、観測可能な副作用を持たない
class Drop (a :: LType) where
  drop :: a %1 -> ()

-- 副作用を伴う解放: ファイルを閉じる、ロックを外す、フラッシュする等
class Release (a :: LType) where
  release :: a %1 -> IO ()
```

### 自動挿入の規則

- 線形専用型の束縛 `x` が、ある制御経路で消費されずにスコープを抜ける場合:
  - `Drop` インスタンスがあれば、コンパイラがその経路の終点に `drop x` を挿入する(純粋・IOどちらの文脈でも)。
  - `Release` インスタンスのみがある場合、`IO` の `do` ブロック内でのみ、ブロック末尾 (および、`catch` のあるプログラムでは例外の経路) に
    `release x` を挿入する。純粋な文脈ではエラー。
  - どちらもなければエラー `E0302 linear value not consumed`(Linear Haskell と同じ「必ず使え」)。
- 同一スコープ内の複数の値は **束縛の逆順** に解放する(Rust と同じ)。
- `Unique a`(`a :: Type`)は常に暗黙の `Drop` を持つ(メモリ解放)。
- `Drop` を持つ型は **アフィン型**(高々1回使用)として振る舞う。持たない型は **線形型**(ちょうど1回)。
- 前期の実装 (FEAT-0122): クラスと補助関数は `Cirka.Ownership` にある (`drop` は Prelude のリストの `drop` と名前が
  重なるので、両方を使うときは修飾する)。線形専用の値を `IO` から返すには `returnL` を使う。
  方式は [03-type-system.md](03-type-system.md) §3.1。
- 例外の経路 (FEAT-0145、ADR-135): `catch` のあるプログラムでは、`do` ブロックの文が投げた例外が伝わるときにも、ブロックの
  `Release` と利用者の `Drop` を束縛の逆順に実行する (後で消費する値は、消費するまでの文の例外で解放する)。`catch` のないプログラムは
  例外でその場で終えるので実行しない (Rust の panic=abort と同じ。§10)。`Release` が投げた例外は元の例外に代わる。

```haskell
main :: IO ()
main = do
  h <- openFile "a.txt" ReadMode     -- h :: Handle_ (LType, Release)
  (h, line) <- hGetLine h
  putStrLn line
  -- ここで release h が自動挿入される (例外時も)
```

## 5. 借用 (`CirkaBorrow`)

ランク2型のスコープ変数 `r` でライフタイムを表す(`ST` と同じ原理)。借用を通じたアクセスはすべて
`r` で添字付けられた **借用モナド `Borrow r`** の中で行う。`r` は結果型 `b` に現れないので、借用も、
借用を捕捉したクロージャ(型に `Borrow r` が現れる)も脱出できない。

```haskell
type Ref    :: Region -> LType -> Type     -- 共有借用 (読み取り専用)
type MutRef :: Region -> LType -> Type     -- 排他借用 (書き込み可能)
type Borrow :: Region -> Type -> Type      -- 借用操作のモナド (ST r と同様、正格に逐次実行)

borrow    :: a %1 -> (forall r. Ref r a    -> Borrow r b) %1 -> (a, b)   -- b は r を含まない
borrowMut :: a %1 -> (forall r. MutRef r a -> Borrow r b) %1 -> (a, b)
-- 借用中に別の値を借用する (ネスト)
borrowIn  :: a %1 -> (forall r'. Ref r' a -> Borrow r' b) %1 -> Borrow r (a, b)

-- 借用越しの操作 (例: 配列)
length    :: Ref r (Array e) -> Borrow r Int
index     :: Ref r (Array e) -> Int -> Borrow r e         -- e :: Type (要素はRCで複製して返す)
writeAt   :: MutRef r (Array e) -> Int -> e -> Borrow r ()
asRef     :: MutRef r a -> Ref r a
```

**なぜモナドが必要か**: もし `index :: Ref r (Array e) -> Int -> e` のような純粋関数にすると、
`borrow arr (\a -> \i -> index a i)` が型 `Int -> e`(`r` を含まない)のクロージャとして借用を
持ち出せてしまう。`Borrow r` に閉じ込めることで、借用を使う計算の型には必ず `r` が現れる。

**健全性の要点**: `borrow`/`borrowMut` は所有者 `a` を線形に受け取り、コールバックの実行が
完了してから返す。したがって借用中に所有者が消費・解放されることはなく、`Ref` と `MutRef` が
同時に存在することもない。`Borrow r` の計算は `borrow` の呼び出し時に正格に実行される。

構文糖:

```haskell
borrow arr as a in do
  n <- length a
  sum <$> mapM (index a) [0 .. n - 1]
-- ⇒ borrow arr (\a -> do ...)   結果は (arr, 合計)
```

実行時には `Ref`/`MutRef` は単なるポインタ、`Borrow r` は `State# RealWorld` と同様に消去され、RC 操作は発生しない。

**実装 (FEAT-0124)**: `Cirka.Borrow` が型を抽象的にエクスポートし、実装は `Unsafe.Borrow` にある (ADR-041)。

- `Ref r a`/`MutRef r a` は所有者そのもの (newtype)、`Borrow r` は `IO` の newtype で、`borrow` が `IO` の動作を
  その場で正格に実行してから所有者を返す。借用を作るときに所有者を 1 回 dup し、終わると drop する (RC 操作は 1 組)。
- 配列の借用操作は `Cirka.Array` / `Cirka.Array.Unboxed` の `lengthRef`・`index`・`writeAt` (所有者は
  `Unique (Array e)`)。`length` は一意配列の操作と名前が衝突するので `lengthRef` とする。`writeAt` は所有者と共有された
  オブジェクトにその場で書き込む (`array_set_shared` 等。所有者の一意性は型 (U-Bind) で保証する)。
- 結果 `b` は線形にも使える (`b :: LType`)。共有可能な値を取り出すには `Ur` で包む:
  `case borrow arr (\a -> Ur <$> index a 0) of (arr', Ur x) -> ...`。
- 入れ子の借用 (`borrowIn`) の内側は新しいリージョン `r'` で動くので、外側の借用はその中では使えない
  (外側で先に読む)。線形の値を `Borrow r` の `do` の中で受け渡すことはできない (`do` の特別扱いは `IO` だけ)。
- 構文糖は `CirkaBorrow` (または `CirkaOwnership`) で有効になり、`borrow e as x in body` /
  `borrowMut e as x in body` の形でだけ働く (それ以外は普通の関数呼び出し)。

## 6. リージョン (`CirkaRegions`)

```haskell
type Region :: Type   -- 種。リージョン変数 r の種でもある

withRegion :: (forall r. Arena r -> RIO r a) -> IO a        -- a は r を含まない
allocIn    :: Arena r -> a -> RIO r (In r a)                -- アリーナ上に確保
readIn     :: In r a -> RIO r a                             -- 読み出しも RIO r の中だけ (借用と同じ理由)
newRefIn   :: Arena r -> a -> RIO r (RefIn r a)             -- リージョン内の可変参照 (循環可)
liftIO     :: IO a -> RIO r a
-- In r a は Type。アリーナが生きている間だけ有効 (r で脱出を防ぐ)。スコープ終了時に一括解放
```

リージョン内のオブジェクトへのポインタ (`In r a`) は RC の対象外。リージョン内オブジェクトが
通常のヒープ値を指す場合、その参照はリージョンが保持し(dup)、リージョン解放時に drop する。

構文糖: `region r in do ...`。循環を含むグラフ構造(knot-tying)は、リージョン内で作れば RC を使わず安全に回収できる。

- 実装 (FEAT-0127): `Cirka.Region` が上の API と `readRefIn`・`writeRefIn`・`modifyRefIn` を提供する。`Arena r`・`RIO r`・
  `In r a`・`RefIn r a` は抽象型で、`RIO r` は `IO` の newtype、`In`/`RefIn` はセルのアドレス (`Int`) の newtype
  (04-memory-model.md §6)。`withRegion` の結果に `r` が現れると借用と同じ脱出検査で E0320 (リージョン向けのメッセージ)。
  構文糖は `CirkaRegions` (または `CirkaOwnership`) で有効になり、`region r in e` を `withRegion (\r -> e)` にする。
- リージョンの中の値どうしの循環はセル (`RefIn`) を通して作る。セルを介さない循環 (値の `letrec`) は §4 の通常の扱い
  (W0401、`--cycles=collect`)。

## 7. C FFI (`CirkaExtern`)

Haskell 2010 の `foreign import ccall` はそのまま使える(`.hs` でも可)。Cirka モードでは加えて:

```haskell
extern "C" where
  type CFile                                        -- 不透明型
  fopen  :: CString -> CString -> IO (Nullable (OwnedPtr CFile)) free with fclose
  fclose :: OwnedPtr CFile %1 -> IO CInt
  strlen :: BorrowedPtr CChar -> CSize              -- IO なし = 純粋と宣言 (利用者の責任)

import "C" "math.h" (sin, cos)                     -- ヘッダから型を取得 (achc bindgen)
```

詳細は [08-ffi.md](08-ffi.md)。extern ブロックは FEAT-0130 で実装した (08 §7.4)。`import "C"` の糖衣は未実装で、
今は `achc bindgen --extern` でヘッダから extern ブロックを書き出す (08 §6)。

## 8. 評価戦略に関する追加規則

- Haskell の遅延評価を既定とする(`.hs` も `.chs` も同じ)。`Strict` / `StrictData` で正格にできる。
- **線形専用型 (`LType`) の値は常に WHNF に評価済み** として扱う:
  - `LType` の引数・フィールドは正格。
  - 右辺が線形変数を含む `let` は **正格 let** として束縛時点で評価する(資源の解放順序を決定的にするため)。
  - 線形変数を捕捉するサンクは作らない。
- この規則は `CirkaOwnership` 由来の型を使うコードにしか影響せず、既存 Haskell コードの意味は変わらない。
  ただし GHC の `LinearTypes` を使った既存コードでは、遅延だった `let` が正格になる場合がある(互換性注記に記載)。

## 9. 検証用の注釈 (後期 H6)

Liquid Haskell 互換の `{-@ @-}` 注釈と `.chs` の洗練型・契約を `achc verify` で検証できるようにする (FEAT-0151, 0152)。
CirkaLang v0.0.4 で検証機能を評価した後に着手する ([14-achc-advanced.md](14-achc-advanced.md) §3)。
Haskell としてはコメントなので、`.hs` に書いても意味は変わらない。

```haskell
{-@ safeDiv :: Int -> {d:Int | d /= 0} -> Int @-}
```

検証機能の本体は CirkaLang で設計する ([13-verification.md](13-verification.md))。

## 10. GHC との既知の非互換 (第一段階)

| 項目 | aCHC の挙動 |
|------|-------------|
| 循環データ (`let xs = 1 : xs`) | 動作するが参照カウントでは回収できないためリークする。コンパイル時に警告 `W0401`。`--cycles=collect` で回収器を有効化可能 |
| `System.Mem.performGC`, `System.Mem.Weak` のファイナライザ | `performGC` は no-op。Weak は RC ベースで、最後の強参照消滅時にファイナライザを実行 |
| 非同期例外 (`throwTo`, `timeout`, `killThread`) | 非対応。`mask`・`uninterruptibleMask` は復元の関数を `id` として動作を走らせるだけで、`bracket`・`finally`・`onException` は `mask` のない GHC の定義 (FEAT-0145)。復元の関数を受け取る λ (`mask (\restore -> …)`) も使える (FEAT-0143) |
| `Control.Exception` | 対応 (FEAT-0145、[14-achc-advanced.md](14-achc-advanced.md) §2.2)。型の選別は `Typeable` でなく型の名前で行うので、型引数を持つ型の `Exception` のインスタンスは E0625、例外の階層 (`fromException` を上書きして親の型に入れるもの) は `cast` がないので作れない。`ErrorCall` は構築子 1 つ (パターンシノニムがない) で、`ErrorCall` として捕まえた値の `show` と投げ直しは位置 (`CallStack` の行) を持たない (`SomeException` のままなら持つ)。`assert` はない (GHC の挙動が `-O` で変わる)。これらは FEAT-0149。`Int`・`Int8`〜`Int64` の `div`・`quot` の `minBound` と `-1`、負の量のシフト (`shiftL`・`shiftR`・`bit`・`testBit`) は GHC 9 と同じく `Overflow` を投げる (FEAT-0147)。ファイルのハンドルは次の行 (FEAT-0148)。`writeFile`・`appendFile` の書き込みの失敗の `ioeGetHandle` は、GHC ではファイルのハンドル、aCHC では `Nothing` (表示は同じ) |
| ファイルのハンドル (`System.IO`) | 対応 (FEAT-0148、[09-libraries.md](09-libraries.md) §1.2)。`ReadWriteMode` は `UnsupportedOperation` の `IOError`。`hSeek`・`hTell`・`hFileSize`・`hSetBinaryMode`・`hSetEncoding`・`hGetBuf` などはない。テキストはロケールによらず UTF-8 で改行を変換しない (GHC はロケールの符号化。Docker の `C.UTF-8` では同じ)。書き込みは GHC と同じくハンドルのバッファリングの様式 (`hSetBuffering`・`hGetBuffering`) で文字を確定し、確定した分をすぐ `write` する (GHC はさらに 8 KiB のバイトのバッファに溜める。BUG-0063)。標準入力の `NoBuffering` は端末を raw にしない。`hGetContents` は残りのバイトを今読んでハンドルを閉じ、文字列は使う所で復号する (GHC は遅延で読み、終わりに達するまで semi-closed。GHC で `withFile p ReadMode hGetContents` の文字列を `withFile` の後で読むと `delayed read on closed handle` の `IOError` になるが、aCHC では読める)。不正な UTF-8 の入力は GHC 9.4 と同じ `IOError` (`cannot decode byte sequence starting from N`) で、引数・環境変数は U+DC00 + バイトの文字、`peekCString` は落とす (BUG-0061、09-libraries.md)。GHC のファイルのロック (書き込みに開いているファイルをもう一度開くと `resource busy (file is locked)`) はない。`Eq Handle` は記述子とパスを比べる (GHC は同一性)。`hClose` は標準入出力を閉じない (標準出力は書き出すだけ。GHC は閉じ、後の書き込みが `handle is closed`)。閉じずに手放したハンドルの記述子はプロセスの終わりまで開いたまま (GHC は GC のファイナライザで閉じる) |
| 例外の表示 | 捕まらなかった例外の `show` が投げた例外は、最上位の処理に通さずランタイムの書式で表示して終了コード 1 (GHC はもう一度通す)。ランタイムのメッセージは文言で型を決めるので (ADR-131)、`errorWithoutStackTrace "divide by zero"` は `DivideByZero` として捕まる。照合の失敗の文言と位置は GHC と同じ (BUG-0005) だが、`NoMethodError` の文言は GHC の位置を持たない |
| 例外と後始末 | `catch` のないプログラムは例外でその場で終える (中止の様式、ADR-125) ので、`.chs` の `Release` は走らない。スレッドで捕まらなかった例外 (`ExitCode` を含む) はプロセスを終える (ADR-127。GHC はそのスレッドだけを終える) |
| `exitWith` のシグナルによる終了 | `ExitFailure n` の -127〜-1 は GHC と同じくシグナル -n で終わるが、glibc が使うシグナル 32 は終わらずに 255 (GHC は 32 で終わる)。どのシグナルで終わるかは 05-runtime.md §7 の表で決める (BUG-0050) |
| Template Haskell / GHCi | 非対応 |
| GADTs・存在型 | 対応 (FEAT-0140・FEAT-0146、[14-achc-advanced.md](14-achc-advanced.md) §2.1)。GADT の照合には型シグネチャが要る (型シグネチャのない束縛の中の照合は、被検査式の型が分からず E0620。ADR-129)。分岐の外の型は GHC と同じく分岐の外のコードが決め、分岐の等式は含意制約として遅延して検査する。遅延パターン・パターン束縛の中では使えない (GHC と同じ)。`~` は構築子・型シグネチャ・インスタンスの文脈 (後の 2 つは FEAT-0141)。LType の存在型の変数と vanilla でない newtype は非対応。型が存在型の変数を含むレコードのフィールドは、選択子を関数として使えず、更新できない (GHC と同じ) |
| 関数従属 | 対応 (FEAT-0143、[14-achc-advanced.md](14-achc-advanced.md) §2.3)。被覆条件は `UndecidableInstances` がなくても緩い条件で、GHC が拒むインスタンスの一部を受け付ける。インスタンスによる解決は 200 段まで (GHC の `-freduction-depth` の既定と同じで、変えられない)。解決が同じ制約に戻るインスタンス (GHC の再帰的な辞書) は E0627 (FEAT-0157)。多引数クラスのスーパークラスの制約の引数はクラスの変数に限り (E0001。FEAT-0156)、スーパークラスの循環 (`UndecidableSuperClasses`) は E0001 |
| 型族 | 対応 (FEAT-0141、[14-achc-advanced.md](14-achc-advanced.md) §2.7)。単射性の注釈 (`TypeFamilyDependencies`)、制約の種・演算子の名前の族 (FEAT-0142)、GADT 構文のデータインスタンス、クラスの文脈の `~`、片方が型変数でない与えられた等式 (`F a ~ Int`) は非対応 (E0624・E0628)。簡約できない族の適用を含む等式に現れる型は一般化しない (`MonoLocalBinds` と同じ) |
| DataKinds 等 | 後期 H5 で対応 (FEAT-0142〜0144、ADR-027) |
| Hackage パッケージ | 対象外。`cirka-base` (縮小版) のみ。GHC に同梱の transformers / mtl のよく使う部分は `cirka-base` に書き下ろした (FEAT-0156、[14-achc-advanced.md](14-achc-advanced.md) §2.5) |
| `GHC.*` 内部モジュール・primop | 一部のみ (`GHC.Exts` の公開 API の一部) |
| `unsafePerformIO` | 提供しない (`System.IO.Unsafe` はない)。純粋性と資源の解放時期を壊すため ([compat-report.md](compat-report.md) §2.2、[achc-evaluation.md](achc-evaluation.md))。`NOINLINE` の大域の `IORef` は、`main` で作って渡すか `.chs` の所有権で書き換える |
| `LinearTypes` 使用コードの `let` | 線形変数を含む `let` は正格 (§8) |
| RTS オプション (`+RTS -N`) | 非対応。ランタイム設定は環境変数 (`CIRKA_*`) |
