# 09. ライブラリ戦略

入力: [docs/specs/02-library.md](../specs/02-library.md)

## 1. 第一段階: aCHC (スコープ縮小版)

### 1.1 前提: GHC のコンパイル済みライブラリは使えない

GHC のライブラリ (`.hi`/`.a`) は GHC の RTS・GC・呼び出し規約に依存しているため、aCHC からリンクできない。
**ライブラリは Haskell ソースから aCHC でコンパイル** する。

### 1.2 `cirka-base` (base 互換)

`lib/cirka-base/` に、GHC の `base` の **公開 API と互換** なライブラリを置く。

```
lib/cirka-base/
  Cirka/Prim.hs          -- プリミティブ (GHC.Prim 相当): Int#, +#, ==#, ... コンパイラ組み込み
  GHC/Types.hs …         -- 必要最小限の GHC.* 互換モジュール
  Prelude.hs
  Data/{List,Char,Maybe,Either,Function,Ord,Tuple,Bits,Word,Int,IORef,Foldable,Traversable,...}.hs
  Control/{Monad,Applicative,Exception}.hs
  Data/Functor/Identity.hs, Control/Monad/{Trans,IO}/…  -- transformers / mtl の部分集合 (FEAT-0156)
  Control/Monad/{State,Reader,Writer,Error,Except,Identity}…
  System/{IO,IO/Error,Exit,Environment}.hs
  Text/{Read,Show,Printf}.hs
  Numeric.hs
  Foreign/{Ptr,C/Types,C/String,C/Error,Marshal}.hs
  Cirka/{Ownership,Array,Region,Foreign,Unsafe}.hs   -- aCHC 固有
  Unsafe/{Linear,Borrow,Extern,Ownership}.hs         -- 線形性・一意性を検査しない実装 (aCHC 固有)
  Prelude/Linear.hs, Data/Unrestricted/Linear.hs     -- linear-base 互換の最小サブセット
```

- 方針: **GHC の base (BSD-3) のソースを移植できるものは移植**(`Data.List`、`Data.Maybe`、`Text.Show` の多くは純粋な Haskell)。
  GHC 固有の primop・RTS 呼び出しに依存する部分(`GHC.IO`、`GHC.Num.Integer` など)は `Cirka.Prim` とランタイムの上で書き直す。
- 移植元のバージョンとライセンス表記をファイル先頭に残す。
- 優先順位はテストスイートで使われる頻度順(`tests/compat` の失敗理由を集計して決める)。

#### H1 時点の範囲 (FEAT-0105)

型クラスがない H1 では、`Prelude` は **`Int` に単相化した版** を置く (`+`・`==`・`show`・`print` などは `Int` 専用、
リスト・`Maybe`・`Either`・文字列・`IO` の関数は多相)。`Int` だけを使うプログラムは GHC と同じ結果になる。
`Cirka/Prim.hs` は `data Int` などの空のデータ宣言と `foreign import prim "p"` だけからなり、各プリミティブの実体は
脱糖器の Core 定義 `prim$p` (`crates/achc-desugar/src/prims.core`) にある。`Data/Char.hs` は文字の判定と変換の小さな部分集合。
型クラス導入 (H2, FEAT-0110) で `Num`・`Eq`・`Ord`・`Show` などに置き換える。

#### H2 時点 (FEAT-0110)

- `Cirka/Base.hs` が Prelude の実体 (GHC の `GHC.Base` 等に相当)。GHC と同じクラス階層
  (`Eq`/`Ord`/`Enum`/`Bounded`/`Num`/`Real`/`Integral`/`Fractional`/`Floating`/`RealFrac`/`RealFloat`/`Show`/`Read`/
  `Semigroup`/`Monoid`/`Functor`/`Applicative`/`Monad`/`MonadFail`/`Foldable`/`Traversable`) とインスタンス、リスト・文字列・IO の関数を定義する。
  内部の補助関数は `cirka` で始める。
- `Prelude.hs` は GHC の Prelude と同じ名前だけを `Cirka.Base` から再エクスポートする (`toList` などは出さない)。
  `Data.*` モジュール (FEAT-0111) は `Cirka.Base` から必要なものを再エクスポートする。
- 数値 (FEAT-0114): `Integer` は `data Integer = IS !Int | IP !BigNat` (`Int` に収まる値は必ず `IS`、収まらない値だけ `IP`
  という正規形)。小さい値の演算は `Int` の命令とオーバーフロー検査だけで済み、溢れたときだけランタイムの多倍長演算を呼ぶ。
  `BigNat` は `Bytes` の newtype で、中身は `cirka-bigint` の符号化 (符号 1 バイト + u32 の limb のリトルエンディアン)。
  `Float` は `newtype Float = CirkaFloat Double` で、各演算の後に単精度へ丸める (`cirka_f32_round`)。`show` はランタイムの
  `cirka_f32_show_hs` が単精度の最短表現を出す。`Word` は `newtype Word = CirkaWord Int` (比較・除算・`show` を符号なしで行う)。
  `Rational` は `Ratio Integer`。整数リテラルは `fromInteger` に `Integer` を渡し (`Int` に収まらないものは
  `cirkaIntegerLitBig` が 10 進文字列から作る)、小数リテラルは最短 10 進表現をそのまま既約分数にして `fromRational` に渡す。
  既定化 (defaulting) は GHC と同じく `Integer` → `Double`。`Data.Ratio`・`Data.Word` (`Word` のみ) を置く。
- 基本モジュール (FEAT-0111): `Data.{List,Char,Maybe,Either,Function,Ord,Tuple,Foldable,Traversable,Functor}`、
  `Control.{Monad,Applicative}`、`Text.Read`、`System.IO` (標準入出力とハンドル名のみ。ファイルとハンドル操作・`IORef` は FEAT-0113)。
  GHC と同じ名前を同じ実体として再エクスポートするため、複数のモジュールにある関数 (`foldl'`・`find`・`void`・`forM` など) は
  `Cirka.Base` に一つだけ定義する。GHC の base から移植した部分は `LICENSE-GHC-BASE` に許諾条件を置き、ファイル先頭に記す。
- 入出力 (FEAT-0113): `Data.IORef`、`System.Exit`、`System.Environment` (`getArgs`・`getProgName`。`lookupEnv`・`getEnv` は FEAT-0148)、
  `System.IO` の `readFile`・`writeFile`・`appendFile`・`isEOF`・`hFlush`・`hPutStr stderr` (ファイルのハンドルは FEAT-0148、下の H5 の節)。
- FFI (FEAT-0116、関数ポインタと errno は FEAT-0047): `Foreign`、`Foreign.{Ptr,Storable,C,C.Types,C.String,C.Error,Marshal,Marshal.Alloc,Marshal.Array,Marshal.Utils}`、
  `Data.{Bits,Int,Word}`。実体は `Cirka.Foreign` (ポインタ・`Bits`・`Storable`)、`Cirka.Foreign.Types` (`Int8`〜`Word64` と C の型。
  インスタンスは機械的な委譲なので `scripts/gen-foreign-types.py` で生成する)、`Cirka.Foreign.Marshal` (割り当て・配列・C 文字列。UTF-8)。
  `alloca` は `malloc`/`free` で実装し、例外の経路でも `free` する (FEAT-0145 から)。`Integer` の `Bits` は掛け算と `div` で計算する
  (FEAT-0117)。負の量のシフトは GHC 9 と同じく `Overflow` (FEAT-0147)。
- 自己参照する値 (`let x = f x in x`) は循環データになり GC なしでは扱えないので、`fix`・`forever` は再帰関数で書く (共有はしない)。
- `show :: Double` は GHC と同じ形式 (`0.1`・`1.0e-2`・`1.23456789e7`) をランタイムの `cirka_f64_show_hs` で出す。

#### H5 時点: 例外 (FEAT-0145)

設計は [14-achc-advanced.md](14-achc-advanced.md) §2.2 (ADR-131〜135)。

- `Cirka.Base` が例外の中心を持つ: `SomeException` (存在型)・`Exception`・例外の型 (`ErrorCall`・`ArithException`・`ArrayException`・
  `PatternMatchFail`・`RecSelError`・`RecConError`・`RecUpdError`・`NoMethodError`・`AssertionFailed`・`NonTermination`・`IOException`・
  `ExitCode`)・`throw`・`throwIO`・`ioError`・`userError`・ランタイムのメッセージの表・捕まらなかった例外のフック。Prelude が
  `ioError`・`userError` を出し、フックはすべてのプログラムに要るため (`Cirka.Base` の下に別のモジュールを置くと `Show`・`Eq` を
  使えず循環する)。`Control.Exception`・`System.IO.Error`・`System.Exit` はこれを再エクスポートして API を足す。
- `Control.Exception`: `catch`・`catches` (`Handler`)・`catchJust`・`handle`・`handleJust`・`try`・`tryJust`・`evaluate`・
  `mapException`・`bracket`・`bracket_`・`bracketOnError`・`finally`・`onException`・`mask`・`mask_`・`uninterruptibleMask`・
  `uninterruptibleMask_` と上の型。非同期例外 (`throwTo`)・`assert` はない (02 §10)。
- `System.IO.Error`: `is…Error` の判定と `…ErrorType` の値、`ioeGet…`・`ioeSet…`、`mkIOError`・`catchIOError`・`tryIOError`・
  `modifyIOError`・`annotateIOError`。
- `IOException` は GHC と同じレコード (`ioe_handle`・`ioe_type`・`ioe_location`・`ioe_description`・`ioe_errno`・`ioe_filename`。
  `ioe_errno` は `Maybe Int`: `Cirka.Base` は `CInt` を名指せない。構築子とフィールドを出すモジュールはない)、`IOErrorType` は GHC の
  19 の構築子 (`errnoToIOError` はこのレコードを作る。errno と種類の対応は GHC 9.4.7 の答え (0〜140) から作った表で、説明は
  `strerror`)。`show` は GHC と同じく、ファイル名 (なければハンドル)・位置・種類・` (説明)` の順に並べる。`type IOError = IOException`。
  ハンドルの `show` は GHC と同じ `{handle: <stdin>}`。
- ファイル: `readFile`・`writeFile`・`appendFile` は CirkaLang と同じ終了しない記述子の関数 (05-runtime.md §5) の上に Haskell で書き、
  失敗を `IOError` で投げる。位置は GHC と同じ `openFile`・`hGetContents`・`withFile`、説明は `cirka_strerror` の文言 (ディレクトリを
  読むと GHC と同じ `openFile: inappropriate type (is a directory)`)。ランタイムのメッセージを文字列で読み解かない (パスが `: ` を
  含みうる)。標準入力の終わりは `IOError (Just stdin) EOF "hGetLine" "" Nothing (Just "<stdin>")` (`getChar` は `hGetChar`) で、
  表示は今と同じ `<stdin>: hGetLine: end of file`。`Handle` は `System.IO` から `Cirka.Base` へ移る。任意のハンドルの操作は FEAT-0148 (次項)。
- ファイルのハンドル (FEAT-0148): `System.IO` の `IOMode`・`openFile`・`withFile`・`hClose`・`hGetLine`・`hGetChar`・`hIsEOF`・`hGetContents`・
  `hGetContents'`・`readFile'`・`hPutStr`・`hPutStrLn`・`hPutChar`・`hPrint`・`hFlush`・`hSetBuffering`・`hGetBuffering`・`hIsOpen`・`hIsClosed`・`hIsReadable`・
  `hIsWritable`。`Handle` は標準入出力の 3 つとファイル (`CirkaFile`: パス・モード・記述子・先読みの `IORef [Char]`・開いているかの
  `IORef Bool`・書き込みのバッファリングの様式の `IORef Int`) の和で、`show` は GHC と同じ `{handle: <path>}`。読み込みは 64 KiB ずつ文字の単位で先読みし (05-runtime.md §5。不正な UTF-8 は次項)、
  書き込みは後述の確定の単位ごとにすぐ書く (ファイルのバイトのバッファは持たない。`hFlush` は状態を調べるだけ)。失敗は GHC 9.4 と同じ `IOError`: 閉じたハンドル・向きの違うハンドルは
  `IllegalOperation` (`handle is closed`・`handle is not open for reading`・`… for writing`。位置は操作の名前、ファイル名はハンドルの
  パスで、GHC の `augmentIOError` と同じ)、終わりは `EOF`、記述子の失敗は errno の種類。`withFile` は GHC 9.4 と同じく、開く・中の
  動作・閉じるのどこで起きた `IOError` にも位置 `withFile` とパスを付けて投げ直し (9.6 からは開く失敗だけ)、ほかの例外はそのまま
  通す。どの経路でも `bracket` で記述子を閉じる。`hGetContents` は残りのバイトを今読んでハンドルを閉じ、文字列は使う所で復号する
  (GHC は遅延で読み、文字列の終わりか不正な列に達したときに閉じる。それまでは semi-closed)。`hGetContents'`・`readFile'` は
  今読んで復号する (`readFile'` は GHC 9.4 と同じ `withFile` と `hGetContents'`)。`Eq Handle` は記述子とパスを比べる (GHC はハンドルの同一性)。
  `ReadWriteMode`・`hSeek`・`hTell`・`hFileSize`・バイナリモード・`hSetEncoding`・GHC のファイルのロックはない (02 §10)。
  `System.Environment` の `lookupEnv`・`getEnv` (なければ GHC と同じ `getEnv: does not exist (no environment variable)`) も足した。
- 入力の UTF-8 の復号 (BUG-0061) は GHC 9.4 と同じく入力の種類で違う。不正な列の区切りはどれも Unicode の表 3-7 の最大の部分列
  (ランタイムの `utf8.rs`)。
  - ハンドル (ファイル・標準入力): 不正な列で `IOError` の `InvalidArgument` (`cannot decode byte sequence starting from 227`。
    227 は列の先頭のバイト)。位置は読んでいる操作 (`hGetLine`・`hGetChar`・`hGetContents`・`hGetContents'`。`withFile` の中は
    `withFile`)、ファイル名はハンドルのパス (`<stdin>`)。失敗した読み込みは何も読まない: 列は残り、次の読み込みも同じ失敗になる
    (`hGetLine` と `hGetContents'` はその前の文字も残す)。`hGetContents`・`getContents`・`readFile` はバイトを今読み、文字列は
    使う所で復号するので、不正な列の前の文字は渡してから文字列が投げる (GHC の遅延の読み込みと同じ)。`isEOF`・`hIsEOF` は不正な
    バイトが残っていれば偽。
  - `getArgs`・`getProgName`・`getEnv`・`lookupEnv`: GHC のファイルシステムの符号化 (`//ROUNDTRIP`) と同じく、不正な列の
    バイト `b` ごとに U+DC00 + `b` の文字にする。
  - `peekCString` (`Cirka.Foreign.Marshal`): GHC の外部の符号化 (`//IGNORE`) と同じく、不正な列を落とす。
- 出力 (BUG-0063): `putStr`・`hPutStr`・`hPutStrLn`・`print`・`writeFile`・`appendFile` は GHC 9.4 の `hPutStr` と同じく、ハンドルの
  バッファリングの様式で文字を確定する (05-runtime.md §5)。ブロック・行の様式では文字を積み、2047 文字 (GHC の文字のバッファ 2048 の
  1 つ手前。リストのセルを評価した後、文字を評価する前に確定する)・行の様式の改行の後・文字列の終わりで確定し、文字列の評価が例外を
  投げると積んだ分を書かない (`print [1, 2, error "x"]` はパイプへ何も書かない)。様式なしでは評価した文字をすぐ書く。`hPutStrLn` は
  改行も同じ文字列として積む。`hPutChar` は文字をすぐ確定する。様式の既定は GHC と同じく、標準入出力は端末なら `LineBuffering`、
  ほかは `BlockBuffering Nothing`、標準エラーは `NoBuffering`、ファイルは `BlockBuffering Nothing`。`hSetBuffering` は様式を変え
  (`BlockBuffering (Just n)` の n が 0 以下なら GHC と同じ `hSetBuffering: invalid argument (illegal buffer size (-1))`)、
  `hGetBuffering` は返す。大きさを指定したブロックも 2047 文字ずつ確定する (GHC と同じ)。標準入力の様式は覚えるだけで読み方を変えない
  (GHC は端末の `NoBuffering` で端末を raw にする)。
- 出力の符号化 (BUG-0062) も GHC 9.4 と同じく出力の先で違う。UTF-8 で表せないのはサロゲート (U+D800〜DFFF) だけ。
  - ハンドル: その前の文字を書いてから `IOError` の `InvalidArgument` (`cannot encode character '\55296'`) を投げる (標準の
    ハンドルでは同じ文言のランタイムのメッセージで投げ、捕まえると `IOError` になる: 14-achc-advanced.md §2.2)。位置は
    様式なしと `hPutChar` で `hPutChar`、バッファがあれば確定の `commitBuffer` (確定する単位の中でサロゲートより後の文字は評価済みで、
    その例外が先に投げられる。サロゲートの後は書かない)。`withFile` の中・`writeFile`・`appendFile` は `withFile`。ファイル名は
    ハンドルのパス (`<stdout>`)。ハンドルはその後も使える。
  - ファイル名 (`openFile`・`withFile`・`readFile`・`writeFile`・`appendFile`): ファイルシステムの符号化 (`//ROUNDTRIP`) と同じく
    U+DC80〜DCFF をバイト 0x80〜0xFF に戻し (BUG-0061 で引数が作る文字が元の名前に戻る)、ほかのサロゲートは開く前に
    `<path>: openFile: invalid argument (cannot encode character '\55296')` (`withFile` の中などは `withFile`)。
  - 環境変数の名前 (`getEnv`・`lookupEnv`) と `withCString`・`withCStringLen`・`newCString`・`newCStringLen`: 外部の符号化
    (`//IGNORE`) と同じくサロゲートを落とす (`PA`・U+D800・`TH` の名前の `lookupEnv` は `PATH` を引く)。
  - `error` のメッセージはサロゲートを保つ (捕まえた `ErrorCall` の文字列は元のまま)。捕まらなかった例外の表示は GHC の
    最上位の処理と同じくサロゲートを落とす。
  - サロゲートは実行時に作るほか (`chr 0xD800`)、GHC と同じく文字・文字列のリテラルにも書ける (`'\xD800'`。BUG-0068)。
- `ioError`・`fail` (`IO` の `MonadFail`)・`exitWith` は `throwIO` で正確に投げる (06-ir.md §1.8 の `raise_io`)。`do` の束縛のパターンの
  失敗は GHC 9.4 と同じ `user error (Pattern match failure in 'do' block at <位置>)`。`exitWith` は `ExitCode` を投げ、捕まらなければ
  フックが何も表示せずにそのコードで終える (05-runtime.md §6.5)。`exitWith (ExitFailure 0)` は GHC 9.4 と同じく
  `IOError Nothing InvalidArgument "exitWith" "ExitFailure 0" Nothing Nothing` を投げる (表示は `exitWith: invalid argument (ExitFailure 0)`)。
  終了コードは GHC 9.4 の `exitHelper` と同じく、1〜255 はそのまま、-127〜-1 はシグナル -n による終了 (`Cirka.Prim.primExitSignal`、
  05-runtime.md §7 の `cirka_exit_signal`)、ほかは 255 (BUG-0050)。
- `Unsafe.Ownership`: 例外に対して安全な包みと守りの本体 (包みの `finalizeAfter`・`finalizeAfterIO`、守りの `onUnwind`・
  `onUnwindIO`。Core の `cleanup` の上。03-type-system.md §3.1)。解放する関数を引数に取り、`Cirka.Ownership` の `releaseAfter`・
  `dropAfter`・`releaseOnUnwind`・`dropOnUnwind` がインスタンスのメソッドを渡す。
- `alloca`・`allocaBytes`・`withC…` (`Cirka.Foreign.Marshal`) は例外の経路でも `free` する (`cleanup`)。

### 1.3 数値

| 型 | 実装 |
|----|------|
| `Int`, `Word`, `IntN`, `WordN` | LLVM の整数命令 (オーバーフローは GHC と同じくラップ。符号付きの `minBound` を `-1` で `div`・`quot` するのと負の量のシフトは GHC と同じく `Overflow`。FEAT-0147) |
| `Double`, `Float` | LLVM の浮動小数命令。`sqrt` 等は LLVM 組み込み (`llvm.sqrt.f64`) |
| `sin`, `exp`, `log`, … | **glibc の libm** を FFI で呼ぶ |
| `Integer`, `Natural` | ランタイムの多倍長整数 (Rust で自前実装の `cirka-bigint`、小さい値は `IS !Int` の fast path)。`Natural` は未実装 |
| `Rational` | `Integer` の上に base と同じ Haskell 実装 |
| `showFloat`/`read` | GHC と同じ出力 (最短の往復可能表現・`0.1 <= x < 10^7` は小数表記) をランタイムで生成。`read` は 10 進を正確な有理数にしてから正しく丸める |

GMP は使わない(静的リンク時の LGPL の扱いを避ける・依存を減らす)。性能が問題になれば任意のバックエンドとして追加検討。

### 1.4 Hackage パッケージ

**対象外** (ADR-025)。aCHC の目的は GC なし実行の検証であり、`cirka-base` (縮小版) の範囲で書けるプログラムで十分。
必要になった場合でも、`transformers` 程度の小さく純粋なパッケージをソースから取り込むにとどめる。
GHC に同梱の transformers / mtl は、よく使う部分 (`StateT`・`ReaderT`・`WriterT`・`ExceptT`・`MaybeT` と mtl のクラス) を
`cirka-base` に書き下ろした (FEAT-0156、14-achc-advanced.md §2.5、ADR-142)。`import` を変えずに使える。

## 1A. 第一段階: CirkaLang プロトタイプ (v0.0.x)

| 名前 | 内容 | 版 |
|------|------|----|
| `lib/cirkalang/core` | プリミティブ型・`Maybe`/`Result`/`List`/`Nat`・基本トレイト・`Unique`/`Drop`/`Release`・`Lazy`・証明用の型。配列 (`Data.Array`・`Data.Array.Unboxed`) と文字列のビュー (`Data.String`) は大きさを証明に載せ、示された添字では境界検査をしない (共有の配列は v0.0.4〜v0.0.5、大きさを型に持つ一意な配列 `Sized n a` と文字列のビューは v0.0.6。spec-v0.0.6.md §5) | v0.0.1〜 |
| `lib/cirkalang/std` | libc ベース: fs / io / env / process / time (v0.0.2)、thread / async / net (v0.0.5)、os (v0.0.5。errno の `Result` 化・子プロセス・シグナル・メモリマップ・ディレクトリ、spec-v0.0.5.md §3)、math (v0.0.6。libm の純粋な関数 `Std.Math`、spec-v0.0.6.md §4.1)、random (v0.0.7。OS の乱数 `Std.Random`)、effect (v0.0.7。効果の計算 `Eff`・`State`・`Reader`・`Writer`、spec-v0.0.7.md §2。試作)、session (v0.0.7。プロトコルを型に持つチャネル `Channel s`、spec-v0.0.7.md §3。試作)。外の資源に名前で触れる操作と時刻・乱数は能力 `Cap k` を取る (v0.0.7、spec-v0.0.7.md §1.3) | v0.0.2〜 |
| `lib/cirkalang/vulkan` | `Vulkan.Sys` (vulkan_core.h の bindgen の出力) と安全なラッパ `Vulkan` (Vulkan compute、spec-v0.0.6.md §3) | v0.0.6 |
| `lib/cirkalang/linalg` | `Linalg`: 行列 `Matrix m n` と OpenBLAS / LAPACKE による線形代数 (下記 1.5、spec-v0.0.6.md §4.2) | v0.0.6 |

方針は第二段階 (§2) と同じで、プロトタイプではその最小部分を作る。

**ライブラリの構文** (v0.1.0、FEAT-0307、ADR-169): `lib/cirkalang/` の 28 ファイルは v2 の構文で書き、プログラムの構文によらず v2 で読む
(`LIBRARY_SYNTAX`)。v0.0.7 の legacy のライブラリは `cirka fmt --to-v2` で変換し (手の修正は注釈の中の legacy の書き方の例だけ。API は変わらない)、
`vulkan/Vulkan/Sys.cirka` だけは変換せず `cirka bindgen --syntax=v2` で作り直した (整形した出力。15-gpu-and-remote.md §2.2)。2 つの構文は同じ AST を
作るので、ライブラリを v2 にしても生成コード (MIR・LLVM IR) は変わらない。凍結した legacy の写しは `--to-v2` の試験 (`tests/cirkalang/fmt-to-v2/lib/`)
が使う (10-testing.md)。Prelude の `show` (`String`・`List`) は出力の長さに比例する時間で動く (BUG-0111)。

### 1.5 数学・数値計算ラッパー (specs 02、CirkaLang v0.0.6)

specs 02 の「C の成熟した資産を安全な薄いラッパーで使う(再実装しない)」方針は、**CirkaLang v0.0.6** で試作する (FEAT-0252)。aCHC では行わない。以下は API の考え方 (aCHC 風の記法で示す)。

| パッケージ | 内容 | 実装 |
|------------|------|------|
| `cirka-math` | 基本数学関数 | libm の FFI。利用者からは純粋関数に見える |
| `cirka-linalg` | 行列・ベクトル | OpenBLAS / LAPACKE の安全ラッパー |
| `cirka-array` | 高性能配列 | `core` の一意配列 (`Unique (Array a)`) + 行優先/列優先の明示 |

```
-- 所有権を移して出力行列を in-place 更新 (高速)。specs の gemm! に相当
gemmIn : Matrix m k a -> Matrix k n a -> (1 out : Unique (Matrix m n a)) -> Unique (Matrix m n a)
-- 純粋版 (内部で新しい行列を確保)
gemm   : Matrix m k a -> Matrix k n a -> Matrix m n a
```

CirkaLang では次元を依存型で表す (`Matrix m n a`) ので、次元不一致はコンパイル時に検出される。次元は多重度 0 で消去されるので実行時コストはない。

**v0.0.6 の結果** (FEAT-0252、spec-v0.0.6.md §4): `cirka-math` は `std` の `Std.Math` (libm の関数を `extern` で宣言した純粋な関数)、
`cirka-linalg` はライブラリの根 `lib/cirkalang/linalg` の `Linalg` として作った。

- 行列は `Matrix m n` で、要素は `Float` (`double`) だけにした。要素の型の引数は、BLAS のほかの型 (単精度・複素数) が CirkaLang にないので持たない。
- 純粋版 `gemm` は、`c` の配列をほかの値が共有していなければその配列に結果を書く (Perceus の再利用と同じく観測できない)。
  in-place 版 `gemmIn` は `Unique (Matrix m n)` を受け取って返し、書き換えの前の `c` を使えないことを型で表す。
- BLAS / LAPACK には配列の領域をそのまま渡す (FEAT-0257、ADR-099。FEAT-0252 では C のメモリにコピーしていた: ADR-098)。
  LAPACK が上書きする入力は、ほかの値が共有していればコピーする。`at` の添字は型の次元に対する部分集合型で、検査時に示す。

## 2. 第二段階 (CirkaLang v0.1.0〜) の推奨構成

specs 02 の層構成 (core / base / std / 外部パッケージ) を採用する。前提として「まずは言語仕様・言語機能を作り、
標準ライブラリや数学系は glibc を使う」で十分実用になる。

| 層 | 内容 | 依存 | 方針 |
|----|------|------|------|
| `core` | Prelude (map/fold 等の純粋関数)、`Linear` (Owned/Borrow/Drop)、`IO`、`FFI` の基本プリミティブ | コンパイラ・ランタイムと一体 | 純粋で線形性を意識した API |
| `base` | `Data` (Maybe, Either, List, Array, Map, Set)、`Control` (Monad 等)、`Text` (UTF-8)、`System` (ファイル・プロセスを線形資源として) | core | 標準同梱。ほぼ純粋 |
| `std` | `Math`、`Numeric`、`Foreign` (よく使う C ライブラリの安全ラッパー) | base + libc/libm | 標準同梱推奨。内部で C FFI を使う |
| 外部パッケージ | `cirka-linalg` (BLAS/LAPACK)、`cirka-numeric` (GSL 等)、FFT (FFTW)、統計 | std | エコシステムで育てる |

- `core` のうち OS・アロケータに依存しない部分は `core` の **freestanding プロファイル** としてビルドできるようにする(Rust の `core` 相当。組み込み・カーネル向け。必須ではない)。
- リストは純粋・不変、配列は所有/借用を区別して in-place 更新可能、文字列は Rust の `String`/`&str` に近い所有権モデル (所有 `String` と借用 `Str r`)。
- パッケージマネージャは早期に用意する(`cirka.toml`。第一段階の `achc.toml` の依存解決を発展させる)。C ライブラリの安全ラッパーを書くためのテンプレートと `bindgen` を同梱する。

### 推奨と理由

1. **OS とのやりとり (ファイル・ソケット・スレッド・時刻) は glibc を FFI で使う。**
   システムコールの直接呼び出しやアセンブラでの自前実装は、移植性・保守コストに見合わない(Rust・Go 以外の多くの言語も libc を使う)。
   静的バイナリが必要になったら **musl** への切り替えをオプションで用意する(コードは同じ libc API)。
2. **基本的な数学 (`sqrt`, `fma`, `abs`, `floor`, 丸め, ビット演算) は LLVM 組み込み関数で実装する。**
   これは CPU 命令に直接なるため、libm を呼ぶより速く、自前実装の手間もない。アセンブラは不要。
3. **超越関数 (`sin`, `exp`, `log`, …) は当初 glibc libm。** 将来、結果を全プラットフォームで一致させたい場合は、
   MIT ライセンスの **musl libm** や **CORE-MATH** (正しく丸められた実装) を CirkaLang に移植する。純粋な数値計算なので移植は機械的で、良いテストケースにもなる。
4. **SIMD** は LLVM のベクトル型と組み込み関数で提供する(インラインアセンブラは最後の手段)。
5. **線形代数・数値計算は BLAS/LAPACK・GSL・FFTW の安全ラッパー** とし、再実装しない。線形型で「出力バッファの所有権を渡して in-place」版と純粋版の両方を用意する。
6. 数学ライブラリには検証機能 (洗練型・依存型) を積極的に使う(次元・定義域の保証。specs 03 の「数学的な性質が重要なライブラリ」)。

### 第一段階との接続

CirkaLang プロトタイプの `lib/cirkalang/core`・`std` が第二段階の `core`/`base`/`std` の原型になる。aCHC の `cirka-base` は参考 (Haskell の API の取捨選択の材料) にとどめる。
所有権・一意配列の設計結果 (aCHC の `Cirka.Ownership`/`Cirka.Array` と CirkaLang の `core`) は `core.Linear`・`base.Data.Array` に、`cirka-math`/`cirka-linalg` の試作は `std.Math` と外部パッケージに反映する。
