# 08. C FFI

`docs/specs/01-cffi.md` の構想(仮称 LinHask)を具体化したもの。
目標は「宣言は Rust/Swift/cgo 並みに簡単、安全性は線形型で保証、オーバーヘッドはゼロ」。

ABI の実装 (構造体・共用体・可変長引数・コールバック: FEAT-0047) と bindgen (FEAT-0048) は **共通基盤** で、
aCHC と CirkaLang は宣言の構文だけが異なる。本書の §1〜§7 は aCHC の記法で書き、CirkaLang の記法は §8 に示す。
実用目標 (サーバ・syscall・Vulkan compute) に必要な要件は §9。

## 1. 三つの水準

| 水準 | 方法 | モード | 安全性 |
|------|------|--------|--------|
| Haskell 2010 互換 | `foreign import ccall "math.h sin" c_sin :: CDouble -> CDouble` | `.hs` / `.chs` | 生ポインタ `Ptr a`(GHC と同じ) |
| 標準 | `extern "C" { ... }` ブロック + `OwnedPtr`/`BorrowedPtr`/`Nullable` | `.chs` | 所有権を型で保証 |
| 自動 | `import "C" "header.h" (names)` / `achc bindgen` | `.chs` | 既定の推測 + 利用者が上書き |

## 2. 型の対応

| C | aCHC | 種 |
|---|------|----|
| `int`, `long`, `size_t`, `double`, … | `CInt`, `CLong`, `CSize`, `CDouble`, … (`Foreign.C.Types`) | Type |
| `T*` (所有権なし・生) | `Ptr T` | Type |
| `T*` (呼び出し側が解放責任を持つ) | `OwnedPtr T` | **LType** |
| `const T*` / `T*` (一時的に貸す) | `BorrowedPtr r T` | Type (`withBorrowed` のスコープ内でのみ有効) |
| NULL になりうる | `Nullable p` (= `Maybe p` と同表現: NULL ⇔ `Nothing`) | p に従う |
| `char*` (NUL 終端) | `CString` = `Ptr CChar` (GHC 互換・生)、所有なら `OwnedCString` (LType) | |
| 関数ポインタ | `FunPtr (a -> b)` | Type |
| 構造体 | `extern struct` 宣言 (レイアウトを C と一致) | 指定 |

## 3. `extern` ブロック

```haskell
{-# LANGUAGE CirkaExtern #-}
module File where

import Cirka.Extern
import Cirka.Ownership (Release (..))
import Foreign.C.String (CString)
import Foreign.C.Types (CChar, CInt, CSize)
import Foreign.Ptr (Ptr)

extern "C" link "c" where
  type CFile                                               -- 不透明型

  fopen  :: CString -> CString -> IO (Nullable (OwnedPtr CFile))
  fclose :: OwnedPtr CFile %1 -> IO CInt
  fgets  :: Ptr CChar -> CInt -> BorrowedPtr CFile -> IO (Nullable (Ptr CChar))
  strlen :: CString -> CSize                                -- IO なし = 純粋と宣言

-- 安全なラッパ (利用者が書く)
type File :: LType
newtype File = File (OwnedPtr CFile)

instance Release File where
  release (File p) = do
    _ <- fclose p
    return ()
```

ブロックはレイアウト (`class … where` と同じ。明示の `{ …; … }` も書ける) で、項目は不透明型 `type T` と関数の宣言だけである。
C の構造体・共用体・列挙・可変長引数・コールバックは、Haskell 2010 の `foreign import` (§7.1・§7.2) と `Storable` で書く
(CirkaLang の extern ブロックはそれらも宣言できる。§8)。実装は §7.4。

- 戻り値に `IO` がない宣言は **純粋** とみなす(宣言者の責任。`strlen` 等)。
- `extern` 内の `BorrowedPtr T` には、コンパイラがスコープ変数 `r` を補い、結果型を借用モナドに持ち上げる
  (§4)。例: `fgets` の実際の型は `Ptr CChar -> CInt -> BorrowedPtr r CFile -> BorrowIO r (Nullable (Ptr CChar))`。
- `OwnedPtr T %1` を受け取る関数は所有権を C 側へ移す(以後 aCHC 側は解放しない)。
- `OwnedPtr T` を受け取る引数は線形の矢印 (`%1 ->`) で宣言する (E0619)。
- `OwnedPtr T` には既定の `Drop` も `Release` もない(どの関数で解放すべきか分からないため)。解放を忘れると E0302 になる。
  ラッパ型で `Drop`/`Release` を定義するか、`extern` 宣言に `free with fclose` 属性を付けると `Release (OwnedPtr T)` が自動生成される:
  `fopen :: CString -> CString -> IO (Nullable (OwnedPtr CFile)) free with fclose`。
  `T` は同じブロックの不透明型に限り、`T` ごとに解放する関数は 1 つ (インスタンスが他のモジュールと重ならないため。§7.4)。

## 4. 借用ポインタ

```haskell
type BorrowIO :: Type -> Type -> Type      -- IO を行える借用モナド
liftIO          :: IO a -> BorrowIO r a
liftBorrow      :: Borrow r a -> BorrowIO r a
withBorrowed    :: OwnedPtr a %1 -> (forall r. BorrowedPtr r a -> Borrow r b)   %1 -> (OwnedPtr a, b)
withBorrowedIO  :: OwnedPtr a %1 -> (forall r. BorrowedPtr r a -> BorrowIO r b) %1 -> IO (OwnedPtr a, b)
withCString     :: String -> (CString -> IO b) -> IO b    -- GHC 互換 (生ポインタ。脱出は検査しない)
```

`Borrow r` は純粋な `borrow` の中でも実行されるので (02 §5)、`IO` の外部関数は `Borrow r` ではなく `BorrowIO r` に持ち上げる。
`BorrowIO r` を実行できるのは `withBorrowedIO` (`IO`) だけである。型は `Cirka.Extern` にある。

`BorrowedPtr r a` は [02 §5](02-language-extensions.md) の借用と同じく、ポインタを使う計算の型に必ず `r` が現れるように
`Borrow r` / `BorrowIO r` に閉じ込めて脱出を防ぐ(純粋関数や `IO` のクロージャにすると `r` を含まない型で持ち出せてしまうため)。
C 側がポインタを保存してしまう場合の安全性は保証できない(宣言者の責任)。
GHC 互換の `Ptr`/`CString` は従来どおり生ポインタで、安全性は Haskell と同程度(`unsafe` 扱いではないが検査もしない)。

## 5. コールバック

```haskell
mkCallback :: (CInt -> IO CInt) -> IO (Callback (CInt -> IO CInt))   -- Callback :: LType (Release で解放)
callbackPtr :: Ref r (Callback f) -> Borrow r (FunPtr f)   -- C 側が保持してよいのは Callback が生きている間のみ
```

クロージャを保持するトランポリンを確保し、`Release` で解放する。

## 6. bindgen と `import "C"`

共通の `cirka-bindgen` (FEAT-0048) が C ヘッダを libclang で解析し、言語に依らない宣言の表 (関数・構造体・共用体・列挙・型の別名・定数) を作って、
言語ごとのプリンタで出力する。

```
achc bindgen [options] header.h [-o Math.hs] [-- clang の引数...]
cirka bindgen [options] header.h [-o math.cirka] [-- clang の引数...]
  --allowlist=PATTERNS   出力する宣言の名前 (`|` 区切りのグロブ、`*` は任意の列)。参照する型は自動で加わる
  --file=PATTERNS        出力する宣言を書いたファイルのパス (グロブ)
  --pure=PATTERNS        IO なしで宣言する関数 (`sin` など。純粋かどうかは宣言者の責任)
  --link=LIB             リンクするライブラリ (CirkaLang は `link "LIB"`、aCHC は注釈)
  --module=NAME          モジュール名 (aCHC の既定は出力ファイル名、CirkaLang は既定で書かない)
  --extern               aCHC: 関数と不透明型を extern "C" ブロックで書く (FEAT-0130。CirkaLang は常に extern ブロック)
  --syntax=legacy|v2     CirkaLang: 出力の構文 (FEAT-0306。既定は `cirka` の既定の構文 (v0.1.0 では v2)。aCHC では使い方の誤り)
  -I DIR  -D NAME[=V]  -U NAME   clang へ渡す
```

**libclang。** コンパイラの実行ファイルは libclang をリンクせず、`bindgen` が実行時に `dlopen` で読み込む
(`CIRKA_LIBCLANG`。空なら `libclang-<CIRKA_LLVM_VERSION>.so.1` などを探し、なければ `CIRKA_CLANG` の LLVM の libclang
(`-print-resource-dir` の `<prefix>/lib/clang/<major>` から `<prefix>/lib/libclang-<major>.so.1` など。BUG-0086))。
clang の組み込みヘッダ (`stddef.h` など) は `CIRKA_CLANG -print-resource-dir` の場所を使う。ヘッダのエラーは clang の診断
(ファイル:行:桁) で報告し、何も出力しない。

**選ぶ宣言。** 既定ではヘッダが取り込むすべての宣言を出す (Rust の bindgen と同じ)。予約された名前 (`__x`、`_X`) と
clang の組み込みヘッダの宣言は出さず、予約された名前の `typedef` は透過して元の型で書く。`--allowlist`・`--file` を与えると、
両方に合う宣言を根として、根から型で参照される宣言だけを出す (列挙はその名前か定数の名前が合えば根)。
`--file` のパターンは宣言を書いたファイルの絶対パス (`.` と `..` を除いたもの) と照合する (`--file='*/vulkan_core.h'`)。
`static` な関数 (インライン) と大域変数は出さない (注釈を出す)。

**型。**

| C | aCHC | CirkaLang |
|---|------|-----------|
| `char` `signed char` `unsigned char` | `CChar` `CSChar` `CUChar` | `CChar` `CChar` `CUChar` |
| `short` `int` `long` `long long` (と `unsigned`) | `CShort` `CInt` `CLong` `CLLong` (`CU…`) | `CShort` `CInt` `CLong` `CLLong` (`CU…`) |
| `int8_t` 〜 `uint64_t` | `Int8` 〜 `Word64` | 大きさと符号が同じ C の型 (`CChar` `CUChar` `CShort` … `CUInt`、64 ビットは `CLLong` `CULLong`) |
| `size_t` `ssize_t` `intptr_t` `uintptr_t` `ptrdiff_t` `wchar_t` | `CSize` `CLong` `CIntPtr` `CUIntPtr` `CPtrdiff` `CWchar` | `CSize` `CSSize` `CLLong` `CULLong` `CLLong` `CInt` |
| `_Bool` / `bool` | `CBool` | `CBool` |
| `float` `double` | `CFloat` `CDouble` | `CFloat` `CDouble` |
| `T *` (`const T *` も) / `void *` | `Ptr T` / `Ptr ()` | `Ptr T` / `Ptr ()` |
| 関数ポインタ | `FunPtr (A -> IO R)` | `FunPtr (A -> IO R)` |
| フィールドの配列 `T[n]` | `[T]` (多次元は平らにする) | `CArray n T` |
| `long double`・`__int128`・`_Complex`・ベクトル型 | 扱わない (その宣言を飛ばして注釈を出す) | 同左 |

- CirkaLang では、C の `long`・`unsigned long` だけを `CLong`・`CULong` にし、ほかの 8 バイトの整数 (`long long`・`int64_t`・
  `uint64_t`・`intptr_t`・`uintptr_t`・`ptrdiff_t`・`intmax_t` と、その typedef) は `CLLong`・`CULLong` にする (§7.5、ADR-388)。
  これらは Windows でも 64 ビットである。typedef は名前で決まる (`Prim::of_typedef`: `int64_t`・`uint64_t` など。glibc の `__int64_t`・
  `__uint64_t` も)。glibc の `int_fast16_t` のように `long` に行き着く typedef と、`L`・`UL` の付いたマクロの定数 (`INT64_MAX`・
  `SIZE_MAX`) は C の `long` なので、`CLong`・`CULong` のまま。`CLLong`・`CULLong` を書いた出力は、先頭の注釈でこの規則を述べる。
- **所有権と借用は推測しない** (ポインタはすべて `Ptr`)。生成したファイルを利用者が編集するか、安全な型で包む
  (Rust の bindgen と `-sys` クレートの分け方)。`const T*` を `BorrowedPtr` にする当初の案はやめた (借用元の所有者がない値には使えない。ADR-093)。
- 関数の結果には `IO` を付ける (`--pure` に合う関数を除く)。

**構造体と共用体。** フィールドの位置・大きさ・境界を clang の値と `cirka_core::ctype` のレイアウト計算 (extern ブロックの構造体が使う、§7.2) で比べて確かめる。
一致しないもの (`alignas`、格納単位にまとめられないビットフィールド、値として表せない型のフィールド) は **不透明型** として出し、理由を注釈に書く。
- ビットフィールドは格納単位 (宣言の型の大きさに揃った単位) ごとに 1 つの符号なし整数のフィールド `bitfieldN` にまとめ、各ビットフィールドの位置と幅を注釈に書く。
- 名前のない構造体・共用体の型は `<親>_<フィールド>` (名前のないメンバは `<親>_anonN`) と名付け、名前のないメンバ (C11 の無名メンバ) は `anonN` というフィールドにする。
- フレキシブル配列メンバ (`char name[];`) は大きさに含まれないので省き、注釈に書く。前方宣言だけの構造体 (`struct VkInstance_T`) は不透明型。

**定数。** オブジェクト形式のマクロは、ヘッダを取り込んだ 2 つ目の翻訳単位で `__auto_type v = MACRO;` と宣言して **clang に評価させる**
(`VK_MAKE_API_VERSION(...)` のように関数形式のマクロを使うものも値になる)。整数・浮動小数・文字列になったものを推論された型の定数として出し、
式にならないもの・ポインタ・有限でない浮動小数は出さない。`static const` の整数の変数 (Vulkan の 64 ビットのフラグ) と列挙定数も定数にする。

**aCHC のプリンタ。** Haskell 2010 の FFI と `Storable` で書くので、`.hs` (GHC でも) と `.chs` のどちらでも使える。
`--extern` (FEAT-0130) は関数と不透明型を `extern "C"` ブロック (§7.4) に書き、最初の `--link` をブロックの `link` にする (残りは注釈)。
関数は C の名前で宣言する。ポインタは `Ptr` のままなので、利用者が `OwnedPtr` / `BorrowedPtr` に変えて `free with` を付ける出発点になる。
Haskell の変数名にならない名前 (大文字で始まる・予約語) と、生成したコードが使う名前 (`peek` など)・フィールドの名前と重なるものは、
ブロックの外で `c_` の `foreign import` にする。`CirkaExtern` を使うので GHC では使えない。
- 関数は `foreign import ccall "sym" c_sym :: …`。値の名前は C の名前に `c_` を付ける (Haskell の予約語や Prelude と衝突せず、大文字で始まる C の名前も使える)。
  構造体の値渡しと可変長引数は Haskell 2010 の FFI で書けないので飛ばす (注釈)。関数ポインタの `typedef` には `dyn_T` (`dynamic`) と `wrap_T` (`wrapper`) を出す。
- 構造体は同名の構成子のレコード (フィールドは `<型名の先頭を小文字にしたもの>_<フィールド>`) と、clang のオフセットで読み書きする `Storable` のインスタンス。
  共用体は大きさ分のバイト列の newtype (`newtype U = U [Word8]`)。
- 列挙は `newtype T = T CInt` (列挙の整数型) と定数 `c_NAME :: T` と `Storable`。名前のない列挙の定数とマクロは C の型の定数。型の名前は先頭を大文字にする (`timespec` → `Timespec`)。

**CirkaLang のプリンタ。** §8 の extern ブロックの宣言 (`type`・`enum`・`const`・`struct`・`union`) で書く。構文と意味は FEAT-0250 で実装する。
型・定数の名前は大文字で始め、フィールドと引数の名前が予約語なら後ろに `_` を付ける。大文字で始まる C の関数は宣言できないので飛ばす (注釈)。
- **構文** (FEAT-0306、ADR-160): `--syntax=legacy` は v0.0.x の構文で、`extern "C" link "l" where` のブロックと
  `f : (x : A) -> B -> IO R`。`--syntax=v2` は v0.1.0 の構文 (12-cirkalang.md §9.1) で、`module M;`・`import Foreign;`・`extern "C" link "l" { … }` の中に
  `type T;`・`type T = A;`・`const C : A = 1;`・`enum E : CInt { A = 1; }`・`[packed] struct S { f : A; }`・`union U { m : A; }`・
  `fn f(x : A, B, ...) -> IO R;` を書く。関数ポインタの型の `dyn_T`・`wrap_T` は `fn dyn_T(T, A) -> IO R = "dynamic";` と
  `fn wrap_T(A -> IO R) -> IO T = "wrapper";`。項目の後には最後のものにも `;` を書き (`}` で終わる宣言を除く)、字下げは 2 文字で、
  bindgen 自身は行を折り返さないが、`cirka bindgen --syntax=v2` は出力を `cirkalang-fmt` の正規の形に整形する (FEAT-0307、ADR-179、§9.1 の設計判断 43。
  共通の `cirka-bindgen` は整形器に依存しないので、`cirka` が整形の関数を CLI の口 `cli::main_with_format` に渡す。整形できなければ整形していない文を
  書いて警告「the declarations are written unformatted」を出し、終了コードは 0)。legacy と aCHC の出力は整形しない。ビットフィールドの注釈はフィールドの行末の `-- …`。既定の構文はコンパイラの既定
  (`cirkalang_syntax::Syntax::DEFAULT`) に従い、`cirka` が渡す (`cirka::bindgen_syntax`)。共通の `cirka-bindgen` は自前の
  `Syntax` を持ち、CirkaLang のクレートに依存しない。v2 の出力は legacy の出力と同じ宣言になる (`bindgen_golden` は
  AST 全体を、`bindgen_system_headers` は宣言の表示 `print::print_module` を比べる)。
- **予約語**: 両構文の予約語、extern のブロックの文脈の予約語 (`type`・`const`・`link`・`packed` など) と将来のもの (`forall`)
  を避ける。v2 の出力はさらに v2 だけの予約語 (`fn`・`match`・`erased`・`lin`・`many`・`implicit`・`refined`・
  `effect`・`borrow`・`borrowIO`) と、`test`・`tests` (v2 の文脈の予約語) と `property` (性質のテストのために取っておく) を避ける。
  その名前のフィールド・引数は後ろに `_` を付け、その名前の関数は飛ばす (注釈。記号名で別の名前に宣言するのは §9.1 の未決事項 33)。
  legacy の出力は v2 だけの予約語を避けない (生成済みのモジュールの名前を変えないため。v2 にするときは変換ではなく
  `--syntax=v2` で生成し直す)。字句解析器のすべての予約語を避けることを試験で確かめる (`bindgen_reserves_every_keyword` が
  予約語の一覧 `Kw::ALL` と比べる。予約語の型 `Kw`・`Kw::ALL`・字句解析器の予約語の表は cirkalang-syntax の 1 つの表
  `keywords!` から作るので、新しい予約語が `Kw::ALL` から漏れない)。
- **aCHC の出力の名前** (BUG-0087): Haskell の名前にならない文字 (`$`・ASCII 以外の文字) は `_` にし、型の名前は先頭の `_` を除いて
  大文字にし、数字で始まるなら `C_` を付ける (`_1abc` → `C_1abc`)。aCHC の FFI が呼べない名前 (ASCII 以外・`$`・数字で始まる) の関数は
  飛ばす (注釈)。名前が重なれば後ろに `'` を足す。CirkaLang の出力と同じ規則 (BUG-0084)。
- **フィールドの名前は重ならない** (BUG-0084): 構造体のフィールドは、ほかのフィールドともそのアクセサ (`S.f`・`S.set_f`・`S.ptr_f`)
  とも違う名前にする。C の名前をそのまま使えるフィールドは、前のフィールドが使っていなければその名前を持ち、名前を変える
  フィールドは空いている名前まで `_` を足す (`type`・`type_` は `type__`・`type_`、`x`・`set_x` は `x`・`set_x_`)。共用体のアクセサは
  `U.m` だけなので、名前どうしだけを比べる。
- **CirkaLang の名前にない文字** (BUG-0084): clang は C の名前に `$` (GNU 拡張) と ASCII 以外の文字を許すが、CirkaLang の名前は
  ASCII の英数字と `_` だけなので、ほかの文字は `_` にする (`f$g` → `f_g`、`été` → `_t_`)。型・定数・列挙定数の名前は先頭の `_` を
  除いて先頭を大文字にし、数字で始まるなら `C_` を付ける (`_1abc` → `C_1abc`。何も残らなければ `Anon`)。CirkaLang の名前に
  ならない C の関数 (`a$b`・`café`) は飛ばす (注釈)。aCHC の出力はまだこれらの名前を直さない (BUG-0087)。
- **作る名前は C の名前と重ならない** (BUG-0084): 構造体・共用体・列挙 `T` の構成子 `MkT` (extern のブロックの展開が作る) は型・
  定数・列挙定数と同じ名前空間にあるので、`T` と `MkT` の両方が空いている名前にする (先に `typedef int MkPoint` があれば
  `struct point` は `Point_`。後の宣言は `MkSize_` のように `_` を足す)。関数ポインタの型の `dyn_T`・`wrap_T` は、同じ名前の
  C の関数があれば `_` を足す (C の関数は C の名前のまま)。
- **表せない型**: CirkaLang は可変長の関数型を書けないので、型の中の可変長の関数型 (関数ポインタのフィールド・引数・`typedef`) は
  同じ ABI のコードのポインタ `FunPtr ()` にして注釈を付ける (BUG-0084。可変長の関数の宣言は `...` のまま)。表せない型の注釈は
  legacy では `() {- 理由 -}`、ブロックコメントのない v2 では `()` と行末の `-- unsupported: 理由`。

`import "C" "math.h" (sin, cos)` (ビルド時に bindgen を走らせて取り込む糖衣) は extern ブロックの実装 (FEAT-0130 / FEAT-0250) の後に加える。

## 7. 実装

- 型検査: `extern` 宣言は通常の型シグネチャとして扱い、C ABI で表現可能な型か(`CInt` 等・ポインタ・構造体のみ)を検査する。
- MIR: `extern f(args)` 命令。LLVM では `declare` + `call ccc`。構造体の値渡し・可変長引数は x86_64 SysV ABI に従い展開する。
- `IO` 付きの呼び出しは `State#` トークンで順序付けられ、最適化で並べ替えられない。

### 7.1 Haskell 2010 水準の実装 (FEAT-0116)

- 共通 Core / MIR の `extern` 宣言に **C シグネチャ** (`(c (i32 ptr) i32)` / `as c(i32, ptr) -> i32`) を付けられる。
  C の型は `i8 u8 i16 u16 i32 u32 i64 u64 f32 f64 ptr void` (x86_64 SysV のスカラー)。Core 側の値は整数とポインタが `Int#`、
  浮動小数が `Double#`、`void` が `Unit#` のままで、LLVM バックエンドが呼び出しの前後で変換する
  (`trunc` / `inttoptr` / `fptrunc`、結果は `sext` / `zext` / `ptrtoint` / `fpext`)。`i8`/`i16` の引数には `signext`/`zeroext` を付ける。
  C シグネチャのない `extern` はランタイムの規約 (`Int#` = `int64_t` …) のまま。
- 脱糖器は `foreign import ccall "[static] [h.h] name" f :: T` (`capi` も同じ扱い、`safe`/`unsafe` は無視) を、C シグネチャ付きの
  `extern` と、引数の箱を開けて結果を箱に入れる Core のラッパに変換する。結果が `IO t` なら `Unit# ->` のラムダ (IO の表現) にする。
  型は newtype を剥がして `Int`/`Double`/`Char` に達するまで辿り、途中で最初に現れた既知の型 (`CInt`→`i32`、`Word8`→`u8`、
  `Float`→`f32`、`Ptr`→`ptr` …) で C の型を決める (利用者の newtype も渡せる)。同じ C 関数を異なる型で取り込むと E0618。
  アドレスの取り込み (`&sym`)・`dynamic`・`wrapper` (コールバック) は §7.2 (FEAT-0047) で加えた。
- 値: `Ptr a` / `FunPtr a` はアドレスの `Int` の newtype。`CInt` などは `Int32` などの newtype で、`Int8`〜`Word32` は
  符号拡張 / ゼロ拡張した `Int` の newtype (演算ごとに正規化)、`Word64` は `Word` の newtype。正規化してあるので
  64 ビットのレジスタで渡しても ABI 上正しい。
- メモリ: `peek`/`poke` はランタイムの `cirka_mem_read` / `cirka_mem_write` (`_f` は浮動小数)。`malloc`/`free`/`memcpy` などは
  ライブラリ自身が `foreign import ccall` で呼ぶ。C ヒープのメモリは RC の対象外 (Rust の生ポインタと同じく利用者の責任)。
- MIR インタプリタ (テストの基準) は `dlsym` で関数を探し、整数 6 個・浮動小数 8 個の引数を持つ固定の関数型で呼ぶ
  (SysV は二つのレジスタクラスを独立に順に割り当て、余分な引数は無視されるため)。`float` は XMM の下位 32 ビット。
  スタック渡しの引数・可変長引数・構造体は §7.2 で加えた。これが `cirka-mir` で唯一の `unsafe` (`ffi.rs`)。

### 7.2 ABI の完成 (FEAT-0047)

共通 Core / MIR の C シグネチャに、構造体・共用体の値渡し、可変長引数、関数ポインタの呼び出し、シンボルのアドレス、
コールバックを加える。フロントエンドの記法 (CirkaLang の `extern struct` など) は FEAT-0250、ヘッダからの生成は FEAT-0048。

**C の集成型。** プログラムに C の構造体・共用体の表を持つ。フィールドは名前を持たず、型の並びだけを持つ
(フィールドの位置はフロントエンドが `cirka_core::ctype` のレイアウト計算で求める)。

```
(cstruct timespec (i64 i64))
(cstruct vec3 (f32 f32 f32))
(cunion clear_value ((array f32 4) (array i32 4)))
(cstruct header :packed (u8 u32))          ; __attribute__((packed))
(cstruct rect (offset2d extent2d))          ; 入れ子は名前で参照
```

- フィールドの型はスカラー (`i8` … `ptr`)、集成型の名前、配列 `(array T n)` (n ≥ 1)。空の構造体・値による自己参照は Lint のエラー。
- レイアウトは x86_64 SysV (= gcc / clang): フィールドを自分の境界に揃えて並べ、大きさを全体の境界の倍数に切り上げる。
  共用体は全フィールドが位置 0 で、大きさは最大のフィールドを境界に切り上げたもの。`:packed` は境界を 1 にする。
  ビットフィールドと `alignas` は扱わない (bindgen が格納単位の整数として出す、FEAT-0048)。

**集成型の値の受け渡し。** Core の値は整数・浮動小数・オブジェクトのポインタだけなので、集成型は **メモリ上のアドレス (`Int#`)** で表す。

- 引数が集成型なら、Core の引数はその値が置かれたアドレス。バックエンドが ABI に従ってメモリから読んで渡す。
- 結果が集成型なら、Core の引数の先頭に **結果を書き込むアドレス** を 1 つ足し、Core の結果は `Unit#` にする。
  メモリはフロントエンドが用意する (境界に揃えた大きさ分)。
- 呼び出しの分類は SysV の規則: 16 バイト以下で境界に揃ったフィールドだけなら 8 バイト単位 (eightbyte) ごとに
  INTEGER (整数・ポインタを含む) / SSE (浮動小数だけ) に分け、整数レジスタ / XMM レジスタで渡す。
  16 バイトを超えるか揃っていないフィールドがあれば MEMORY (引数はスタックへの複写 `byval`、結果は呼び出し側の領域 `sret`)。
  レジスタが足りない集成型の引数は、clang と同じく全体をスタックで渡す (`sret` は整数レジスタを 1 つ使う)。
- LLVM IR では clang と同じく eightbyte ごとの型に分ける: INTEGER は残りの大きさの `iN` (`i64`、末尾は `i32`・`i24` など)、
  SSE は `double` / `float` / `<2 x float>`。結果が 2 つなら `{T0, T1}` を返す。

**可変長引数。** C シグネチャの `...` 以降が可変部 (`(c (ptr ... i32 f64) i32)`、MIR では `as c(ptr, ..., i32, f64) -> i32`)。

- 可変部の型は既定の実引数昇格の後の型に限る (`f32`・`i8`・`u8`・`i16`・`u16` は Lint のエラー。フロントエンドが `f64` / `i32` に昇格する)。
- 呼び出しごとに可変部の型が違うので、Core の `extern` に **リンク名** (`:link printf`、MIR では `link printf`) を付けて、
  同じ C の関数を別々の Core の名前で何度でも宣言できる。同じリンク名の宣言は固定部と結果が一致しなければならず、
  可変長でない関数は C シグネチャ全体が一致しなければならない (LLVM の宣言は 1 つ)。
- LLVM は可変長の呼び出しで `al` (使った XMM レジスタの数) を設定する。

**extern の種類。** C シグネチャを持つ `extern` に種類を付ける (既定は名前で呼ぶ関数)。

| 種類 | Core | Core の型 | 意味 |
|------|------|-----------|------|
| 呼び出し | `(extern f (…) r (c …))` | C の引数の表現 | C の関数 (リンク名) を呼ぶ |
| `:dynamic` | `(extern f (Int# …) r (c …) :dynamic)` | 先頭が関数のアドレス | 関数ポインタを呼ぶ (Haskell の `dynamic`、`vkGetInstanceProcAddr` の結果) |
| `:addr` | `(extern f () Int# [(c …)] :addr :link sym)` | 引数なし、`Int#` | シンボルのアドレス (`&sym`)。C シグネチャがあれば関数、なければデータ |
| `:callback h` | `(extern f (T) Int# (c …) :callback h)` | 環境 1 つ、`Int#` | 呼ぶと `h` を呼ぶ C の関数ポインタを新しく作る |

**コールバック。** C の関数ポインタはコードのアドレスなので、クロージャ (環境) を持たせるには呼ばれたときに環境を見つける仕組みが要る。
実行時にコードを書き込むと W^X に反するので、**ランタイムに固定個のスタブを予め置く** (libffi の静的トランポリンと同じ考え方)。

- ランタイム (`callback.rs`) が `.text` に 4096 個のスタブを置く。スタブは 16 バイトで、自分のアドレスを `r10` に入れて共通の入口へ跳ぶ。
  入口はスタブの番号から表の項目 `{環境, 行き先}` を求め、**環境を `r10` に入れて行き先へ跳ぶ**。引数のレジスタとスタックには触れない。
  コールバックを使わないプログラムでは、リンカがスタブと表を取り除く (`--gc-sections`)。
- 行き先は `:callback h` ごとにバックエンドが作る C の呼び出し規約の関数 (トランポリン) で、LLVM の `nest` 属性 (x86_64 では `r10`) で環境を受け取る。
  C の引数を Core の表現に直し (集成型はスタック上の領域のアドレス)、`h 環境 引数…` を呼び、結果を C の型に戻して返す。
- `h` はトップレベルの関数で、型は `T -> [Int# (集成型の結果の書き込み先)] -> 引数の表現… -> 結果の表現`、引数の数だけのラムダで書く。
  環境 `T` は箱に入った値。トランポリンは呼ぶたびに環境を dup する (`h` が所有して受け取る場合)。
- `:callback` の呼び出しは `cirka_callback_new(トランポリン, 環境)` で表の空きを取り、スタブのアドレスを返す。環境の所有はスタブに移る。
  C はどのスレッドからでも呼びうるので、環境とそこから届くオブジェクトは共有にする (`cirka_mark_shared`、参照カウントが原子的になる。05-runtime.md §9.3)。
  `cirka_callback_free(アドレス)` が表を空け、環境を drop する (Haskell の `freeHaskellFunPtr`)。解放した後に C から呼ぶのは利用者の誤り。
  4096 個を使い切ると終了コード 251 で止まる。
- 制約: コールバックはランタイムが知っているスレッド (最初のスレッドとランタイムが作ったスレッド) から呼ばれること、
  `h` の中の panic はプロセスを終える (C のフレームを巻き戻さない、FEAT-0040)、可変長のコールバックは作れない。

**インタプリタ。** 固定の関数型を C の可変長関数の型 (`fn(i64, ...)`) にして、整数 6 個・浮動小数 8 個のレジスタと
スタックの 16 語を渡す (可変長の関数には `al` = 8 が渡る)。スタックに渡る引数 (レジスタが足りないスカラー、MEMORY の集成型) は
ABI の順に語へ並べる。結果は RAX・RDX・XMM0・XMM1 を `#[repr(C)]` の 2 語の構造体として受ける。`:dynamic` と `:addr` (`dlsym`) も扱う。
コールバックはインタプリタを再入させる必要があるので **扱わない** (実行時エラー)。それを使うテストは `skip-backend: interp` を付ける。
テスト用の C の補助関数は、テストと同じ名前の `.c` を共有ライブラリにし、インタプリタではそのテストの実行に渡し
(プロセス全体には読み込まない。§7.3 の「インタプリタの記号の探し方」、BUG-0290)、
ネイティブでは CLI と同じリンカのフラグ (`-L`・`-l`・`-Wl,-rpath`) でリンクする。

**errno。** ランタイムの `cirka_errno` (スレッドの `errno`) を C の関数の直後に呼ぶ (FEAT-0242 で std.os が使う)。
aCHC は `Foreign.C.Error.getErrno` がこれを呼ぶ。

**aCHC。** `foreign import ccall "&sym" p :: FunPtr t` (または `Ptr t`) は `:addr`、`"dynamic"` は `:dynamic`、
`"wrapper"` は `:callback` と、Haskell の関数を引数の箱に入れて呼ぶ (結果が `IO` なら実行する) ハンドラになる。
`freeHaskellFunPtr` は `cirka_callback_free` を呼ぶ。

- Core の名前は取り込む Haskell の名前から作る: `M.f$addr`・`M.f$dynamic`・`M.f$wrapper` (extern) と `M.f$handler` (ハンドラ)。
- `FunPtr ft` のアドレスは、`ft` の型から C シグネチャを作れればそれを付ける (作れなければ `() -> void` の関数として扱う)。`Ptr t` はデータ。
- `wrapper` の環境は `Any` に cast した Haskell の関数。ハンドラは単相でなければならないので、取り込みの型変数は `()` に置き換えて
  ハンドラを作る (型は消去されるので値の扱いは変わらない)。`ft -> IO (FunPtr ft)` の形でない型は E0618。
- `Foreign.C.Error` (縮小版): `Errno`・`getErrno`・`errnoToIOError`・`throwErrno` 系と主な `e…` 定数。`resetErrno` はない
  (インタプリタはスレッドの errno を C の呼び出しの前後で受け渡すため、C 側の `errno` を直接書き換えられない)。

### 7.3 リンクするライブラリと CirkaLang の extern ブロック (FEAT-0250)

**リンクするライブラリ。** 共通 Core の `Program` と MIR の `Module` に、プログラムが使う C のライブラリの名前の並び `libs` を持たせる
(フロントエンドが設定する。テキスト形式には含めない)。

- ネイティブでは、ドライバが CLI のリンカのフラグ (`-L`・`-l`・`-Wl,`) の後に `-l名前` を並べる (`native::lib_args`)。
- インタプリタは実行ごとに `lib名前.so` を開く (下の「インタプリタの記号の探し方」)。C ライブラリの一部 (`c`・`m`・`pthread`・`dl`・`rt`) は
  インタプリタのプロセスに読み込み済みで、その `.so` はリンカスクリプトなので飛ばす。
- CirkaLang は extern の関数のブロックの `link "名前"` を最初に現れた順に重複なく集める ([spec-v0.0.6.md](cirkalang/spec-v0.0.6.md) §1.6)。
  aCHC の `libs` は空 (リンクするライブラリは CLI の `-l` で指定する)。

**インタプリタの記号の探し方 (BUG-0290、ADR-357)。** インタプリタと VM の実行は、それぞれ自分のライブラリの並び (`ffi::Libraries`) を持つ。
並びは、プログラムが名前を挙げないライブラリ (テストの C の補助。`interp::run_linked`・`vm::run_linked`・`execute_linked` で渡す) と、
プログラムの `link` のライブラリをこの順に並べたもの。ネイティブのリンクでも、補助の `-l` はプログラムの `-l名前` より前に来る。

- 外部の名前 (呼び出し・`"&sym"` のアドレス) は次の順に探す。(0) libm (Linux は glibc の `libm.so.6`) が自分で定義するもの。
  (1) 並びのライブラリのうち、その名前を自分で定義する最初のもの。
  (2) プロセスがもとから持つ記号 (`dlsym(RTLD_DEFAULT, …)`。C ライブラリなど)。(3) 並びのライブラリが依存するライブラリの定義。
  どこにもない名前は、その名前を書いた誤り (ネイティブのビルドが要るという診断) になる。ほかの定義に黙って移らない。
  「自分で定義する」かは、`dlsym(ハンドル, 名前)` の結果の場所を `dladdr` で引き、その場所のライブラリのハンドル
  (`dlopen(…, RTLD_NOLOAD)`) と比べて決める。`dlsym` はハンドルのライブラリが依存するライブラリも探すからである。
- この順はネイティブのプログラムが見つける定義と同じ。動的リンカは幅優先で探し、実行ファイルが直接依存するライブラリ
  (リンカのコマンドラインの順に、`-lm` (ランタイムより前。BUG-0028)、補助、`-l名前`、最後に C ライブラリ) が、
  それらの依存するライブラリより先に来る。そのため、補助が libm の関数と同じ名前の関数を定義しても、ネイティブもインタプリタも libm のものを使う。
  libm は C ライブラリに依存するので、(0) は libm が自分で定義する名前だけで、libm から C ライブラリに届く名前は (2) で探す。
  macOS では `-lm` は libSystem (C ライブラリの全体で、部分を別のイメージから再公開する) なので、(0) は libSystem が返すすべての名前にする。
  macOS のこの扱いは Mac で確かめていない。
  1 つのプログラムの 2 つのライブラリが同じ名前を定義するときは、並びで先のもの (補助を `link` より先に) が使われる。ネイティブも同じ。
- 見つけたアドレスは、名前ごとに実行の中だけで覚える。覚えたものは並びの一部で、別の実行には渡らない。
  `"dynamic"` はアドレスを呼ぶだけで名前を探さない。コールバックはインタプリタでは使えない (§7.2) ので探す名前はない。
  インタプリタ自身が呼ぶ C の関数 (`kill`、`malloc`) は、プロセスの記号から探す (`ffi::symbol`)。
- ライブラリは `RTLD_NOW | RTLD_LOCAL` で開く。
  - `RTLD_LOCAL`: ライブラリの記号は大域のスコープに入らない。そのため、ほかの実行の (2) の探索にも、ほかのライブラリの再配置にも見えない。
    ライブラリが自分の公開した関数を呼ぶ参照も、大域のスコープに入った別のライブラリに横取りされない (ELF の記号の介入)。
    `RTLD_GLOBAL` で開いた補助が 1 つでもあれば、その後に開くすべてのライブラリの参照と、すべての実行の (2) に見えてしまう。
  - そのかわり、ほかのライブラリの記号を使うライブラリは、そのライブラリを自分のリンクのフラグ (`-l`、`DT_NEEDED`) で名指す必要がある。
    テストのハーネスは、ケースの `-- requires: lib:名前` を補助のリンクのフラグに `-l名前` として加える。
    ネイティブでは、実行ファイルの依存するライブラリが大域のスコープにあるので名指さなくても動くが、名指しても同じに動く。
  - `RTLD_NOW`: ライブラリが必要とする記号が見つからなければ、開くときに動的リンカの誤り (記号の名前を含む) で失敗する。後の呼び出しまで延ばさない。
- 同じパスのライブラリをもう一度開くと同じハンドルが返る。同じライブラリを使う実行どうし (テストの `-O0`・`-O2`・VM の実行など) は、
  C の静的変数を共有する。以前から同じで、状態を持つ補助は自分で初期化する (tests/achc/run/h4/extern_raii.c)。
  補助は、スイートのディレクトリ (`cirka_testkit::work_dir`) ごとに別のパスに作るので、スイートをまたいで共有はしない。
- ライブラリは閉じない。ライブラリが始めたスレッド、渡した関数ポインタ、登録した終了時の処理が実行の後まで残りうるからである。
- テストのハーネスは補助をプロセス全体には読み込まない (`c_helper` は作るだけ。`helper_libraries` で実行に渡す)。
  ケースの必要なライブラリの確認 (`lib:名前`) も `RTLD_LOCAL` で開く。CLI (`cirka run --interp`) と REPL は補助を持たず、
  評価ごとの実行が自分の `link` のライブラリだけを開く。

**CirkaLang の extern ブロックから共通基盤へ。** 宣言の意味は spec-v0.0.6.md §1。共通基盤への写し方は次のとおり。

- 構造体・共用体・列挙・定数・型の別名は、構文解析の後に AST の上で通常のデータ型・定義・`impl Storable` に展開する (`cirkalang-syntax` の `cextern`)。
  構造体・共用体には C のメモリとの間で値を読み書きする `S.$peek : Int -> IO S` と `S.$poke : Int -> S -> IO ()` を生成し、
  フィールドの位置は `Foreign.primCLayout (nullPtr : Ptr S) k` (0 は大きさ、1 は境界、`2 + i` はフィールド `i` の位置) で書く。
  lowering はプログラムの構造体・共用体を §7.2 の C の集成型の表に入れ、`cirka_core::CTypes::layout` で求めた値で `primCLayout` を定数に畳む。
- 値渡しの集成型の引数は、呼び出しの前に `malloc` した領域へ `$poke` で書き、そのアドレスを §7.2 の規則で渡して、呼び出しの後に `free` する。
  集成型の結果は確保した領域に受けて `$peek` で読む。列挙は表現の整数で渡る。
- 種類は §7.2 の表に写す: `"dynamic"` は `:dynamic`、`"&sym"` は `:addr`、`"wrapper"` は `:callback h` で、ハンドラ `h` は
  `{名前}$handler` (CirkaLang の関数を環境として呼び、結果が `IO` なら実行する)。記号名や種類のある宣言の Core の名前は `{名前}$c`。
  同じ記号の宣言は 1 つの C の宣言にまとめ、型が違えば E1271 (可変長の関数は固定部と結果を比べる)。
- C のポインタが指す値の読み書き・`alloca` 系は `Foreign` (core) の `Storable` で、新しい Core の構文は要らない。
  コールバックの解放は `Foreign.freeFunPtr` (`cirka_callback_free`)。

### 7.4 aCHC の extern ブロック (FEAT-0130)

- 構文: `extern "C" [link "名前"] where` とレイアウトのブロック。`CirkaExtern` (`CirkaOwnership`・`.chs` で既定) のときだけ、トップレベルの
  宣言の先頭の `extern` に文字列が続くものを extern ブロックと読む (`extern` は予約語ではない)。呼び出し規約は `"C"` だけ (E0619)。
  `link "名前"` は §7.3 のリンクするライブラリに加わる (CLI の `-l名前` と同じ)。
- 項目は不透明型 `type T` (構成子のない `data T`、種 `Type`) と関数の宣言 `f, g :: 型 [free with h]` で、関数は同じ名前の C の関数を取り込む
  (別の名前は `foreign import ccall "名前"`)。構文解析は、ブロックを `data T` と `foreign import ccall` に展開し、ブロックの印を付ける。
- 型は `Unsafe.Extern` で定義し、`Cirka.Extern` が構成子を除いて再公開する (`Ptr` から `OwnedPtr` を作る構成子は unsafe 相当)。
  名前の解決の後に、`Unsafe.Extern.BorrowedPtr` の 1 引数の適用に型変数 `r` (シグネチャにあれば `r1`、`r2`…) を補い、結果の `IO t` を
  `BorrowIO r t` に、`IO` のない結果 `t` を `Borrow r t` に変える (§4)。2 引数で書いた `BorrowedPtr` は E0619。
  名前で判断するので、利用者が同じ名前の型を定義しても変わらない。結果の `BorrowedPtr` も同じ `r` になり、引数の借用の中だけで使える
  (`strchr :: BorrowedPtr CChar -> CInt -> Nullable (BorrowedPtr CChar)` の結果は引数の文字列を指す)。
- `free with h`: `h` は同じブロックの関数で `OwnedPtr T %1 -> …` の形、`T` は同じブロックの不透明型、`free with` を付けた宣言の結果は
  `OwnedPtr T` か `Nullable (OwnedPtr T)` (`IO` の中でもよい)。`instance Release (OwnedPtr T) where release = releaseWith h` を生成する
  (`releaseWith` は `h` の結果を捨てる)。同じ `T` に別の関数を書くと E0619。
- 型の検査: 引数・結果は §7.1 の C に渡せる型 (`OwnedPtr`・`BorrowedPtr` は `Ptr` の newtype なのでポインタ) と、ポインタになる型 `p` の
  `Maybe p` (`Nullable p` は `Maybe p` の別名) で、それ以外は E0618。型検査器は型の別名を展開した型で次を確かめる (E0619):
  `OwnedPtr` (`Maybe` の中も) の引数は線形。`OwnedPtr` を返す関数は `IO` の動作 (呼ぶたびに新しい資源を作るので、純粋な呼び出しが
  共有・移動されると資源が複製される)。`BorrowedPtr` の領域はどれも結果の借用モナドの領域 (型の別名で領域を書くと、補完と持ち上げを
  すり抜けて借用の外に出せてしまう)。
- 借用の脱出: `withBorrowed` / `withBorrowedIO` の外に `BorrowedPtr` や、それを使う関数・計算を返すと E0320 (`Ref` と同じ rank-2 の型の検査)。
- RAII: `free with` を付けた `OwnedPtr` は、束縛した `IO` の `do` ブロックの終わりで解放する (02 §4)。`Nullable (OwnedPtr T)` の値も
  `Cirka.Ownership` の `Release (Maybe a)` で同じく解放し (`Nothing` なら何もしない)、後の文で消費する値は例外の経路で守る
  (FEAT-0129、03 §3.1)。`case` の選択肢の右辺が `IO` の
  `do` ブロックなら、パターンが束縛した `Release` だけの値はそのブロックの終わりで解放する (`Just f -> do …`、03 §3.1)。
  `Release` を持たない `OwnedPtr` を使わずに捨てると E0302 で、解放する C の関数に渡すか `free with` を付けるよう示す。
- 脱糖: `Maybe p` は C の境界で NULL ⇔ `Nothing` に変換する (引数は `Nothing` を 0 に、結果は 0 を `Nothing` に)。結果が `BorrowIO r t` /
  `Borrow r t` の関数は `IO` と同じラッパを作り、その型に cast する (どちらも `IO` の newtype)。aCHC の Core のデータ型は線形の印を持たない
  (線形性は aCHC の型検査器が見る) ので、`Ptr` と `OwnedPtr` の間の cast は Core Lint を通る。

### 7.5 C の `long` と LLP64 の Windows (BUG-0200)

C の `long`・`unsigned long` は LP64 (Linux・macOS) で 64 ビット、LLP64 (Windows) で 32 ビット。CirkaLang の `CLong`・`CULong`
(`Foreign`) は `Int` を包み、C の型は `i64`・`u64` (`foreign_cty`)、`Storable` は 8 バイトで、LP64 の `long` にだけ合う。aCHC の
`CLong`・`CULong` (`Int64`・`Word64` の newtype) も同じ。aCHC の `CWchar` (`Int32`) は、Windows の `wchar_t` (符号なし 16 ビット) に
合わない。ターゲットに合わせて下ろす (FEAT-1045) までは、Windows ではこれらを使う宣言を拒む (ADR-244 の規則に足す)。

64 ビットの C の整数型は、どのターゲットでも 64 ビットの別の型で書く (FEAT-1049、ADR-388)。

| CirkaLang (`Foreign`) | C の型 | C の型 (`foreign_cty`) | `Storable` | Windows |
|---|---|---|---|---|
| `CLong`・`CULong` | `long`・`unsigned long` | `i64`・`u64` | 8 バイト、整列 8 | 拒む (この節) |
| `CLLong`・`CULLong` | `long long`・`unsigned long long` (`int64_t`・`uint64_t` など) | `i64`・`u64` | 8 バイト、整列 8 | 受け付ける |

- `CLLong`・`CULLong` は `Int` を包み (`MkCLLong`・`MkCULLong`、`fromCLLong`・`fromCULLong`)、下ろし方は LP64 の `CLong`・`CULong`
  と同じ。束縛を書き換えても Linux の IR は変わらない。整数リテラルの範囲も `CLong`・`CULong` と同じ (`CULLong` の 2⁶³ 以上の値は
  ビットを保った `Int`)。C ヘッダ (`--emit-header`) は `long long`・`unsigned long long` と書き、`sizeof(long)` を確かめない。
- 束縛は、C の `long`・`unsigned long` だけを `CLong`・`CULong` で書き、ほかの 64 ビットの整数型 (`long long`・`int64_t`・`uint64_t`・
  `intptr_t`・`uintptr_t`・`ptrdiff_t`・`intmax_t`) はすべて `CLLong`・`CULLong` で書く。`size_t` は `CSize` のまま (`CSSize` も)。
  `cirka bindgen` もこの規則で書く (§6)。
- 記録 (`c_long_uses`) は型の名前で `CLong`・`CULong` を見るので、`CLLong`・`CULLong` は記録されず、拒否は変わらない。

- 記録: lowering の後の `i64` からは `long` と 64 ビットの整数を区別できないので、フロントエンドが記録する。C の型のどこか (引数・結果、
  `Ptr`・`OwnedPtr`・`CArray` の中、構造体と共用体の欄 (たどれる先まで)、関数ポインタの型) にこれらの型を持つ宣言を、共通 Core の
  `Program::c_long_uses` に入れる。1 つの記録 (`CLongUse`) は、診断の主語 (``extern `labs` ``・``export `e` ``・``C struct `R` ``・
  ``foreign import `f` ``)、型の名前 (`CLong`・`CULong`・`CWchar`)、C の型 (`CModelInt`: `long` か `wchar_t`)。Core → MIR は MIR の
  `Module::c_long_uses` に写す。テキスト形式には含めない (`libs`・`exports` と同じ)。C の型 (`CType`) は変えない。
- CirkaLang (`cirkalang-lower` の `c_long.rs`): C の規約の extern (呼び出し・`"dynamic"`・`"wrapper"` のコールバック・`"&sym"`)、
  書き出す関数、構造体と共用体を記録する。値 1 つを包む型はその値の型として見る。ランタイムの規約 (`extern "cirka"`) の extern も
  記録する。ランタイムの関数は `Int` を取り `CLong` を取らないので、`CLong` を使うランタイムの規約の宣言は別のもの (C の関数など。
  32 ビットのところへ 64 ビットを渡す) を名指している (ライブラリにはなく、断るものは増えない)。プログラムが使わない extern ブロックの
  項目は lowering されないので記録しない。型の深さが 32 (ポインタ・関数の型・配列・型引数のある包み) を超えた先と、評価の燃料が尽きた
  型は記録しない (型引数のある再帰的な型の歩みはこの深さで終わる。構造体と共用体は別の周回が見る)。
- aCHC (`achc-desugar` の `ffi.rs`): `foreign import` (静的・`&`・`dynamic`・`wrapper`) と、`.chs` の extern ブロックの関数
  (主語は ``extern `f` ``) を記録する。利用者の newtype の中もたどる (`newtype Fd = Fd CLong`)。`foreign export` はまだない。
- 拒否: `check_target` は、表の `data_model` が `Llp64` のターゲット (x86_64-pc-windows-msvc) で記録ごとに 1 つの診断を出す
  (``target `x86_64-pc-windows-msvc`: extern `labs`: `CLong` (64 bits) for C `long` or `unsigned long` (32 bits on this target)
  is not supported yet …``)。使わない aCHC の取り込みも、集成体の規則と同じく拒む。LP64 のターゲットでは何もせず、IR は変わらない。
- core には `CLong`・`CULong` を使う C の宣言がない (std の `Std.Os` の `cResultLong` は C の宣言ではない) ので、ふつうのプログラムは
  Windows でもビルドできる。std の `Std.Net.Tls` は本物の C の `long` (`SSL_CTX_ctrl`・`BIO_ctrl`・`SSL_ctrl`・
  `SSL_get_verify_result`・`ERR_peek_error`・`ERR_peek_last_error`) を `CLong`・`CULong` で宣言するので、それを使うプログラムは
  Windows では拒まれる (FEAT-1045 で直す)。`uint64_t` を取る `SSL_CTX_set_options` は `CULLong` にした。
- Vulkan の束縛 (`Vulkan.Sys`)、`Vulkan`、`Gui.Sdl`、`Gui.Sdl.Sys` は 64 ビットの整数を `CLLong`・`CULLong` で書き、`Vulkan` と
  `Vulkan.Image` はファイルを `fseek`・`ftell` で測らずに `fread` で終わりまで読むので、Windows でも拒まれない (FEAT-1049)。
  `Vulkan.Sys` に残る `CLong`・`CULong` は stdint.h の `long` の typedef とマクロの定数だけで、extern も構造体も使わない。
- 見るのは宣言の型だけ。`Storable` の大きさ (`sizeOf (nullPtr : Ptr CLong)` は 8) だけを使うプログラムは拒まない。`castPtr` で
  `Ptr CLong` にしたポインタで C の `long` を読むと 8 バイト読むが、宣言からは見えない (FEAT-1045 で直す)。
- インタプリタの C の呼び出し (`cirka-mir` の `ffi.rs`、`dlsym`) は Unix だけなので、Windows の `--interp` は C を呼ばない。`--interp`
  と VM は `check_target` を通らず、この規則は要らない。

## 8. CirkaLang の記法

```
extern "C" link "c" where
  type CFile                                               -- 不透明型

  fopen  : CString -> CString -> IO (Nullable (OwnedPtr CFile))  free with fclose
  fclose : (1 f : OwnedPtr CFile) -> IO CInt
  write  : CInt -> BorrowedPtr r UInt8 -> CSize -> IO CSSize

  struct Timespec where
    tv_sec  : CLong
    tv_nsec : CLong

  clock_gettime : CInt -> MutPtr Timespec -> IO CInt

-- 安全なラッパ
data File : LType where
  MkFile : (1 p : OwnedPtr CFile) -> File

impl Release File where
  release (MkFile p) = ignore (fclose p)
```

- 型の対応・所有権の考え方 (§2〜§5) は aCHC と同じ。`OwnedPtr` は `LType`。
- **v0.0.2 で実装した範囲** (FEAT-0213、[spec-v0.0.2.md](cirkalang/spec-v0.0.2.md) §8): スカラーの引数と結果、`Foreign` の C の型 (`Int` / `Float` を包むデータ型)、
  `Ptr` / `OwnedPtr`、構成子とフィールドが 1 つの利用者の型、`withCString` / `peekCString`。フロントエンドは引数の箱を開けて結果を箱に入れる Core のラッパと、
  C シグネチャ付きの `extern` 宣言 (§7.1 と同じ共通基盤) を生成する。
- **v0.0.6 で実装した範囲** (FEAT-0250、[spec-v0.0.6.md](cirkalang/spec-v0.0.6.md) §1、§7.3): ブロック内の不透明型 `type T`・型の別名・定数・列挙・構造体・共用体、
  構造体・共用体の値渡し、可変長引数、関数ポインタ (`"dynamic"`・`"wrapper"`・`"&sym"`)、記号名の指定、任意のライブラリの `link`、`Storable`、`cirka bindgen`。
- 上の例の `free with`・`BorrowedPtr`・`MutPtr`・`Nullable`・`CString` は設計の構想で、CirkaLang にはまだない。v0.0.6 ではポインタはすべて `Ptr` で、
  所有権は推測せず (ADR-093)、`Release` を持つ線形な型のラッパを書いて RAII にする (spec-v0.0.6.md §1.8 の zlib)。借用ポインタは借用の領域とともに第二段階で検討する。
- CirkaLang ではエラーは `Result` で返すラッパを標準とし、`errno` は `Result IOError a` に変換する (std.os、FEAT-0242)。
- 部分集合型を FFI 宣言に付けられる (例: `{n : CSize | n <= length buf}`)。宣言の述語は信頼される仮定として扱い、`--report` に列挙する (13 §1 P5)。

## 9. 実用目標のための FFI 要件

| 用途 | 必要な機能 | 担当 |
|------|------------|------|
| CUI / ファイル | `FILE*`・fd を RAII で扱う、`errno` → `Result` | FEAT-0213, 0242 |
| サーバ | ソケット fd、`epoll`、ノンブロッキング I/O、スレッドから安全に呼べること (`Send` 相当の区別) | FEAT-0046, 0240, 0241 |
| syscall | libc の syscall ラッパ、シグナルハンドラ (コールバック)、`mmap` | FEAT-0242 |
| Vulkan (Docker 内は compute のみ。GUI は遠隔環境で任意、[15-gpu-and-remote.md](15-gpu-and-remote.md)) | 構造体・共用体の値渡しとアラインメント、ポインタの配列、ハンドル型 (64bit 不透明値) を `LType` として RAII 管理、関数ポインタの取得 (`vkGetInstanceProcAddr`)、コールバック (デバッグメッセンジャ)、大きなヘッダの bindgen | FEAT-0047, 0048, 0250, 0251, 0290 |
| 数値計算 | BLAS/LAPACK への配列の受け渡し (借用ポインタ、行優先/列優先) | FEAT-0252 |

## 10. C から Cirka を呼ぶ (Phase 2B)

Phase 2B では、Cirka のコードを C (と C の ABI で呼べる Rust・Python など) から呼べるようにする。

### 10.1 ライブラリの出力とランタイムの API (FEAT-1040 第 1 ラウンド)

- `build --emit=obj|staticlib|cdylib` で、オブジェクト・静的ライブラリ・共有ライブラリを作る (07-backend.md §4.1、ADR-236)。
  静的ライブラリと共有ライブラリはランタイムを含む。オブジェクトは、ランタイムのライブラリ用の様式と一緒にリンクする。
- ホストは Cirka のコードを使う前に `cirka_rt_init`、使い終わったら `cirka_rt_shutdown` を呼ぶ (`cirka_lib.h`、05-runtime.md §7.1、ADR-238)。
  2 つは参照カウント付きで、どのスレッドから何度呼んでもよい。

```c
#include "cirka_lib.h"   /* crates/cirka-runtime/include */

int main(void) {
    cirka_rt_init();
    /* ... Cirka の関数を呼ぶ (第 2 ラウンド) ... */
    cirka_rt_shutdown();
    return 0;
}
```

```sh
cirka build --emit=staticlib -o libanswer.a answer.cirka
cc -Icrates/cirka-runtime/include main.c -lm libanswer.a -lm -lpthread
cirka build --emit=cdylib -o libanswer.so answer.cirka
cc -Icrates/cirka-runtime/include main.c -L. -lanswer -Wl,-rpath,. -lpthread
```

- 静的なリンクでは `-lm` を Cirka のオブジェクト・アーカイブの前にも置く。後ろだけだと、`obj` では数学関数が
  ランタイムのアーカイブの compiler-builtins の弱い記号に解決されうる (BUG-0154。`staticlib` は弱い記号を局所にするので起きないが、`obj` と同じ行にしておく)。
- Rust のプログラムも `staticlib` と `cdylib` のどちらもリンクできる (`examples/ffi/rust_to_cirka`)。`staticlib` のアーカイブは
  ランタイムとモジュールを 1 つのオブジェクトにして、大域の定義を C の API と書き出した関数だけにする (ADR-289)。ランタイムの
  `rust_begin_unwind` (panic の処理)・`rust_eh_personality` や compiler-builtins の数学関数は局所になるので、Rust の std の記号と二重にならない
  (BUG-0195)。`-lm` と `-lpthread` は Rust のホストのリンクが渡す (`build.rs` に `cargo:rustc-link-lib=dylib=m` など)。
  `obj` には使えない (ランタイムのアーカイブを利用者がリンクするので、その記号が std と重なる)。
- `obj`・`staticlib` は、プログラムの C のライブラリ (`extern` の `link` など) とコマンド行の `-l`・`-L`・`-Wl,` をリンクしない。
  ホストのリンクで渡す。`build` が `note: link the host with: ...` で、要る引数を並べて出す。`cdylib` はこれらをリンクする。
- 共有ライブラリの動的な記号は、ランタイムの API (と第 2 ラウンドで書き出す関数) だけ。
- `cirka_rt_shutdown` の結果: 0 (成功)、1 (Cirka のコードが起動したスレッドがまだ動いている。待たずに戻り、リークは報告しない)、
  -1 (初期化されていない)、-2 (ランタイムが起動したスレッドから呼んだ)。`cirka_rt_init` も、ランタイムが起動したスレッドでは何もせずに
  -2 を返す (そのスレッドは初期化済みのランタイムの中で動いている)。どれも `cirka_lib.h` の `CIRKA_RT_*`。
- Cirka のコードは呼び出し側のスタックで動き、ランタイムはシグナルハンドラを入れない。
- この段階では、致命的な誤り (ランタイムの内部の誤り・捕まらなかった Cirka の例外) はプロセスを終える。

### 10.2 関数の書き出し (`export "C" fn`、FEAT-0313、ADR-247〜ADR-251)

```
export "C" fn add(a : CInt, b : CInt) -> CInt { a + b }
export "C" = "demo_scale" fn scale(p : Ptr Point, k : Float) -> IO Unit { … }
```

- 構文・型・診断 (E1274〜E1277) は spec-v0.1.1.md §1。仮引数と結果は extern の関数と同じ境界の型。
- **記号**: C の識別子で、`cirka_` で始まるもの・`main`・`_` で始まるもの (C11 §7.1.3)・C のキーワード・C の標準ライブラリの名前
  (C11 附属書 B)・ランタイムが呼ぶ POSIX の関数・生成コードが宣言か定義する記号は使えない (E1274)。ライブラリが `write`・`abort`・
  `malloc` などを定義すると、プロセス全体で C ライブラリの関数を置き換え、ランタイム自身の呼び出しも変わるからである。ほかにホストが
  定義する名前との衝突は、C と同じく利用者の責任とする。
- **入口**: 書き出しごとに、生成コードがその記号の C の関数を作る (ADR-248)。`cirka_export_enter(sym)` が最初に動き、C の引数を
  Core の表現にしてハンドラ `{f}$export` を呼び、`cirka_export_leave(prev)` の後に結果を返す。
  - アンワインドしない様式では、例外・panic・実行時の誤りの致命的な経路 (`cirka_raise_abort`・`panic_msg`) が TLS の `export` を見る。
  - アンワインドの様式でハンドラが例外を出しうれば、`invoke` と全部を捕まえる landing pad で `cirka_export_uncaught(sym, ue)` を呼ぶ。
  - どちらも `cirka: uncaught exception in exported function <sym>: <text>` を出して `abort` する。入口は `nounwind`。
  - 入れ子 (書き出し A → C → 書き出し B) では、B の入口が A の記号を `%prev` に取り、戻るときに戻す。B の中の誤りは B を、
    戻った後の A の中の誤りは A を名指しする。
- **スレッド** (ADR-249): ライブラリでは `cirka_rt_init` の後のどのホストのスレッドからも、ランタイムが起動したスレッド
  (C のコールバックの中など。そこでは `cirka_rt_init` は -2 を返す) からも呼べる。ホストのスレッドにはスタックの境界も代替シグナル
  スタックもなく、そこでのスタックあふれはホストのクラッシュになる。実行ファイルでは、ランタイムが起動したスレッドからだけ呼べる
  (C が起動したスレッドからの呼び出しは中止する)。
- **共有ライブラリ**: 動的な記号は、ランタイムの API と書き出した関数の記号だけ (版のスクリプト)。
- **ほかのターゲット** (07-backend.md §6、ADR-243・ADR-244): 入口はターゲットの C の規約 (`target.c_abi`) で仮引数と結果を下ろす。
  小さな整数の拡張の属性は extern の呼び出しやコールバックと同じ (Microsoft x64 では付けない)。`check_target` の規則も同じに従う。
  - 構造体と共用体の値渡し・値返しは、x86-64 System V の外 (Microsoft x64・Apple AArch64) で拒む (``export `sym`: a C struct or union …``)。
  - AArch64 のコールバックの制限 (スタブが環境を R10 で渡す) は、スタブも環境もない書き出しには当たらない。
  - Windows で例外を捕まえる様式 (アンワインド) は、プログラム全体の規則で拒む。入口が例外を捕まえるのはその様式だけなので、例外を
    出しうるハンドラの書き出しもこれで止まる。アンワインドしない様式では、コールバックと同じく `cirka_raise_abort` で中止する。
  - ライブラリ (`staticlib`・`cdylib`、ライブラリの様式の `obj`) は x86_64-unknown-linux-gnu だけ (`check_emit`)。ほかのターゲットでは
    `--emit=obj` がプログラムの目的ファイルを作り、書き出しの入口もそこに入る。`--emit-header` はコンパイルが通った後にだけ書くので、
    拒まれた書き出しのヘッダは書かない。ヘッダの型の大きさは System V のもので、`static_assert` が違いを C のコンパイルで見つける
    (LLP64 の Windows では、`CLong`・`CULong` を使う書き出しをコンパイラが先に拒む。§7.5、BUG-0200)。
- **関数ポインタと深さ** (E1277): 書き出しの型に現れる `FunPtr f` の `f` は C の関数型でなければならない。ポインタの先
  (`Ptr (FunPtr (String -> CInt))`) も同じで、`--emit-header` を付けないときも拒む (以前のヘッダはそこを `void *` と書いていた。
  書き出しは未リリースなので規則を変えた)。型の深さは 16 段まで (`EXPORT_TYPE_DEPTH`。関数ポインタ・ポインタ・配列・
  値 1 つを包む型を 1 段と数える。構造体か共用体の欄は、ヘッダと同じく 0 段から数え直し、外の循環も持ち込まない。各構造体・共用体は 1 回だけ
  確かめるので、自分へのポインタを持つ構造体 (`struct Node { next : Ptr Node; }`) でも終わる。ヘッダがその場で綴る `Foreign` の C の型 (`CInt` など) は葉で、段を使わない)。より深い型は、確かめきれないので
  拒む (安全側に倒す)。自分へのポインタを持つ型 (`data L { MkL (Ptr L); }`、`data Node a { MkNode (Ptr (Node a)); }`) は、最初に会った所で
  確かめる。同じデータ型に同じ引数 (評価したあとで比べる) でポインタを通って戻れば循環とみなし、ヘッダはそこを `void *` と書く。
  引数が変わりつづける型 (`data T a { MkT (Ptr (T (List a))); }`) は同じ型に戻らないので、16 段を超えて E1277 になる (BUG-0194)。
  検査は、通った関数ポインタの型を、書いたままの型 (別名を展開しない) と通った最も深い深さで覚え、同じ型にその深さか浅い所で会えば
  たどり直さない (BUG-0194 の後も、別名で入れ子にした型では同じ型を場所ごとにたどり、指数の時間がかかっていた。BUG-0199)。深い所では
  たどり直す。外の枠への循環で通ったもの (その型の外で会った包む型にポインタを通って戻ったもの) は、場所によって答えが変わるので、
  そこまでの道の枠 (包む型とポインタ) をすべて鍵に足して覚え、まったく同じ道でだけ使い回す。

### 10.3 C ヘッダ (`--emit-header`、FEAT-0313、ADR-250)

`cirka build --emit-header <path.h>` (どの `--emit` とも組み合わせられる) は、書き出した関数の C ヘッダも書く。

```c
struct Pt;
typedef int (*apply_twice_arg0_fn)(int);

struct Pt {
    int x;
    int y;
};

/* The sizes and layouts that the Cirka code uses. */
#ifdef __cplusplus
static_assert(sizeof(struct Pt) == 8 && alignof(struct Pt) == 4 && offsetof(struct Pt, x) == 0 && offsetof(struct Pt, y) == 4, "the layout of struct Pt");
#else
_Static_assert(sizeof(struct Pt) == 8 && _Alignof(struct Pt) == 4 && offsetof(struct Pt, x) == 0 && offsetof(struct Pt, y) == 4, "the layout of struct Pt");
#endif

int apply_twice(apply_twice_arg0_fn f, int x);
void pt_reset(struct Pt *p);
```

- **枠**: 生成したことの注記、ファイル名から作るインクルードガード (`api.h` は `CIRKA_EXPORT_API_H`。
  接頭辞 `CIRKA_EXPORT_` はランタイムのヘッダのガード (`cirka_lib.h` の `CIRKA_LIB_H`、`cirka_rt.h` の `CIRKA_RT_H`) と重ならない。
  `lib.h` が `CIRKA_LIB_H` を定義すると、続けて読む `cirka_lib.h` の中身が飛ばされるからである)、`<stddef.h>`・`<stdint.h>`・`"cirka_lib.h"`、
  `__cplusplus` での `extern "C"`。C11 と C++17 で `-Wall -Wextra -Werror -pedantic` のまま読める。
- **型**: 書き出しの境界の型 (lowering の `extern_pass` と同じ規則) を C の名前で書く。

  | CirkaLang | C |
  |-----------|---|
  | `Int`・`UInt`・`Float`・`Char`・`Bool` | `int64_t`・`uint64_t`・`double`・`uint32_t`・`int32_t` |
  | `CChar`・`CUChar`・`CShort`・`CUShort`・`CInt`・`CUInt`・`CLong`・`CULong` | `char`・`unsigned char`・`short`・`unsigned short`・`int`・`unsigned int`・`long`・`unsigned long` |
  | `CLLong`・`CULLong` | `long long`・`unsigned long long` (`sizeof(long)` の検査は付けない) |
  | `CSize`・`CSSize`・`CFloat`・`CDouble`・`CBool` | `size_t`・`ptrdiff_t` (`ssize_t` は POSIX)・`float`・`double`・`uint8_t` |
  | `Ptr a`・`OwnedPtr a` | `a` の C の型へのポインタ。`Ptr ()` と、C から見えない型 (不透明な `type T;`) は `void *` |
  | `FunPtr f` | `f` の C の関数型へのポインタの typedef `{記号}_arg{i}_fn` (結果は `{記号}_ret_fn`、構造体の欄は `{型}_{欄}_fn`、入れ子はその後に `_arg{i}`・`_ret` を足す)。同じ型が 2 度目に現れたら最初の名前を使う (「名前」) |
  | extern の構造体・共用体 | `struct T`・`union T` (定義も出す) |
  | C の型 1 つを包むデータ型 | 包む型の C の名前 |
  | 結果の `()`・`IO R` | `void`・`R` |

- **構造体と共用体**: 書き出しの型が値かポインタで使うものと、その欄からたどれるもの。全部を前方宣言し、typedef の後に、名前の順で
  (値で持つ構造体を先に) 定義する。配列の欄は `char tag[4]`、`packed` は `__attribute__((packed))`。続けて、コード生成と同じレイアウトの
  計算 (`c_aggs`) の大きさ・整列・欄の位置を `static_assert` (C は `_Static_assert`) で確かめる。違うコンパイラや設定で食い違えば、
  ヘッダのコンパイルが止まる。`CLong`・`CULong` を使うヘッダは、`long`・`unsigned long` が 8 バイト (コード生成の対応、LP64) で
  あることも確かめる。
- **名前**: ヘッダに書く名前 (書き出しの記号・構造体・共用体・欄・typedef) は、同じ規則で確かめる。C の識別子でないもの (`x'`)、
  `_` で始まるもの、C か C++20 のキーワード (`class`・`new`・`requires` など)、ヘッダが使う標準の型の名前 (`size_t`・`intN_t`・`bool`
  など)、ヘッダが読み込むヘッダの名前は E1278。後者は名前の形で決める: `NULL`、`INT`・`UINT` で始まり `_MIN`・`_MAX`・`_C` で終わる
  もの (`INT64_MAX`・`UINT8_C`、C11 §7.31.10)、`PTRDIFF_`・`SIZE_`・`SIG_ATOMIC_`・`WCHAR_`・`WINT_` に `MIN`・`MAX` が続くもの、
  `int`・`uint` で始まり `_t` で終わるもの、`CIRKA_` で始まるもの (`cirka_lib.h` のマクロと生成したヘッダのガード)、`cirka_rt_` で
  始まるもの (`cirka_lib.h` の関数)。記号は E1274 では C の規則だけで確かめるので、`export "C" = "class"` はリンクできるが、
  ヘッダは書けない (E1278、記号の位置)。
  別のモジュールの同じ名前の構造体・共用体が 2 つ現れること (ヘッダが両方を宣言できない)、違う関数型に同じ typedef の名前が付くこと
  (書き出し `f` の入れ子の `FunPtr` と書き出し `f_arg0` の `FunPtr` はどちらも `f_arg0_arg0_fn`)、typedef の名前が書き出しの記号か
  構造体の名前と同じことは E1279。同じ名前で同じ型の typedef は 1 度だけ書く。ヘッダは誤りがあれば書かない。
  関数ポインタの型は、1 つの書き出しのシグネチャの中と、1 つの構造体・共用体の欄の中で、異なる型ごとに typedef を 1 つだけ持つ
  (ADR-290、BUG-0199)。名前はその型が最初に現れた場所から作る。歩く順は、仮引数を左から、次に結果、それぞれ深さ優先。
  同じ型が再び現れたらその名前を使い、綴り直さない。たとえば `e(a : FunPtr (CInt -> CInt), b : FunPtr (CInt -> CInt), c : FunPtr (FunPtr (CInt -> CInt) -> CInt))`
  は `typedef int (*e_arg0_fn)(int);` と `typedef int (*e_arg2_fn)(e_arg0_fn);` を書き、`b` も `e_arg0_fn` になる。
  書き出しどうし、構造体どうしは別々に名付けるので、ある書き出しの名前はほかの書き出しによらない (上の `f` と `f_arg0` は別々に名付け、
  同じ名前で同じ型になれば 1 度だけ書く)。「同じ型」は、書いたままの型 (別名を展開しない) と、そこまでの道にある値 1 つを包む型ごとに
  その後にポインタがあるか、の組で比べる。後者は、中で同じ型に戻ったときに循環として `void *` と書くかを決めるので、綴りが同じになる所でだけ
  名前を使い回す。同じ型でも別名と展開した形のように書き方が違えば別の typedef になることがある (名前は違うが、綴りは同じ)。
  以前は名前を場所から作り、同じ型でも場所ごとに typedef を書いていた (別名で 16 段入れ子にした 4 引数の関数ポインタの型で約 4^16 個)。
  最初の場所の名前は変わらず、2 度目以降だけが変わる。書き出しは未リリースなので規則を変えた。
- **関数ポインタ**: 書き出しの型に現れる `FunPtr f` (仮引数・結果、値かポインタでたどれる構造体・共用体の欄、配列の要素、関数型の中) の
  `f` は、`"dynamic"`・`"wrapper"` の取り込みと同じ C の関数型でなければならない (推敲で E1277)。欄の中なら、その欄を副ラベルで指し、
  たどった道を注記に書く (``reached through `Reg.cb` ``)。推敲とヘッダは型の深さを同じ数え方 (§10.2) と同じ上限で数えるので、C で書けない型も
  ヘッダが書ききれない深さの型もヘッダに届かない。
- **プロトタイプ**: 書き出しごとに 1 つ、記号の順。仮引数の名前は CirkaLang の名前 (C か C++ の予約語、`_` で始まるもの、重なるものは `p{i}`。
  `p{i}` がほかの名前と重なれば `_` を足す: `(p1, class)` は `(p1, p1_)`)。
- **決定性**: 中身は宣言の順によらず、パスも時刻も版も含まないので、同じプログラムからは同じバイト列になる。
- **作る所**: 推敲済みの型からフロントエンドが作り (`cirkalang_lower::c_header`。Core の C シグネチャには `CInt` と `Int32` の区別も
  `Ptr` の指す先もない)、`FrontendOutput::header` で受け取ったドライバが、コンパイルが通った後に書く。書けないときは診断
  (`cannot write the C header …`、終了コード 1)。`build` 以外のコマンド、aCHC と Core のファイルでは拒む (終了コード 2)。

### 10.4 サンプルと自動テスト (`examples/ffi/`、FEAT-1041)

双方向の呼び出しを、動くサンプルとして `examples/ffi/` に置く。各サンプルの `build.sh` は利用者が打つコマンドそのもので、
変数 `CIRKA`・`CC`・`CIRKA_INCLUDE`・`OUT` (と `AR`・`CARGO`・`RUNTIME`) から場所を読む。`tests/ffi_examples.rs` がこのスクリプトを動かし、
できたプログラムを `CIRKA_LEAK_CHECK=1` で動かすので、文書のコマンドがテストされたコマンドになる (`build.sh` の既定はデバッグ用のランタイム。
リリース用は `RUNTIME=release`)。

| サンプル | 内容 |
|----------|------|
| `c_to_cirka/` | `export "C" fn` のライブラリ (`Int`・`CInt`、`double` の配列、構造体のポインタと値渡し、コールバック (文脈ポインタ付きも)、C の文字列と呼び出し側のバッファ)。`--emit=staticlib --emit-header` と `--emit=cdylib` で作り、C のプログラムを両方にリンクする。panic する書き出しの `abort` も示す |
| `cirka_to_c/` | CirkaLang から C のライブラリ (`geom.c`) を呼ぶ。構造体の値渡しと値の返し、文脈ポインタ付きのコールバック。宣言は `cirka bindgen geom.h` の出力 (`Geom.cirka`) で、テストが作り直して比べる |
| `rust_to_cirka/` | 独立した Cargo プロジェクト (空の `[workspace]`、依存なし)。`build.rs` が静的なアーカイブと共有ライブラリのどちらもリンクし (環境変数 `CIRKA_FFI_LINK`。`build.sh` が両方を作る。ADR-289)、ヘッダの `_Static_assert` の値を読んで、手で書いた `#[repr(C)]` の構造体の大きさ・整列・欄の位置をコンパイル時に確かめる |
| `python_to_cirka/` | `python3 -I demo.py` が `ctypes` で共有ライブラリを呼ぶ。`argtypes`・`restype`、ヘッダと比べる `ctypes.Structure`、`CFUNCTYPE` のコールバック、`bytes` の文字列 |

- **所有権の規則**: CirkaLang が確保したメモリは C へ渡さない。文字列などの出力は、呼び出し側が渡すバッファ (と長さ) へ書く。
- **テストの確かめること**: 終了コード 0、標準エラーが空 (リークはここに出る)、標準出力が `expected/main.stdout` と一致 (`CIRKA_BLESS=1` で書く)。
  `c_to_cirka` の静的リンクは、リリース用のランタイム (`RUNTIME=release`。独自のアロケータを持つ。デバッグ用は常に `malloc`) で作り、`CIRKA_ALLOC=system` + valgrind で動かしてエラー 0 を確かめる (リリース用のランタイムにリーク検査はないので、見るのは valgrind のエラーだけ)。このビルドは `/` から相対パスの `CIRKA`・`CIRKA_INCLUDE`・`OUT` で動かし、スクリプトが相対パスを絶対パスにすることも確かめる。panic する書き出しは終了コード 134 (`abort`) と
  `cirka: uncaught exception in exported function <sym>: …`。
- **スキップ**: `python3`・`valgrind` が無いときだけ、そのケースをスキップし (`[ffi-examples] skipped …`、数えられる)、ほかの問題は失敗にする。
- **呼び出しの費用** (`bench/ffi/`): C のドライバが C → CirkaLang の呼び出し (何もしない関数・`add`・構造体のポインタ) を、同じ形の C → C
  の呼び出し (`noinline`、`-O2`) と並べて計り、CirkaLang のプログラムが `extern` で CirkaLang → C の呼び出しを計る (どちらも 5 回のうち最速の
  1 呼び出しあたりのナノ秒)。`bench/ffi/run.sh` で動かす。CI では `CIRKA_STATS=1` で N 回と 2N 回の確保の回数を比べ、等しいこと
  (呼び出しごとの確保がないこと) と、`checksum` の行が N から計算した値であること (N が使われていること) を確かめる。
  さらに、引数なし (既定の N = 10000000) で 1 回動かし、既定の N でスタックがあふれないことと、時間の行を記録する。時間は検査せず、チケットに記録する。
