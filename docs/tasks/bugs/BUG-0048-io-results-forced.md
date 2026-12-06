# BUG-0048: IO の結果と `IORef` の中身が、アクションを実行した時点で WHNF に評価される (`return ⊥ >>= k` が失敗する)

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0145 の手順 1〜3 の見直し (`try`・`evaluate` の設計が前提にしていた GHC の挙動の確認)
- 関連: FEAT-0145, FEAT-0057, BUG-0011

## 現象

aCHC では、IO のアクションの結果がアクションを実行したときに WHNF まで評価される。GHC では結果はサンクのままで、使われたときに
評価される。そのため `return ⊥ >>= k` は aCHC では失敗し、GHC では `k` に進む。`catch` のないプログラムでも、出力の順序と
終わり方が GHC と違う。`IORef` に格納する値も、格納の時点で WHNF に評価される。

GHC 9.4.7 (`-O2`) と aCHC (`-O0`・`-O2` とも同じ結果) で確かめた。

| プログラム | GHC | aCHC |
|---|---|---|
| `_ <- return (error "never" :: Int); putStrLn "ok"` | `ok`、終了コード 0 | `never` で失敗 |
| `r <- return (undefined :: Int); putStrLn "after"; print r` | `after` の後に `undefined` で失敗 | `after` を出さずに失敗 |
| ``xs <- mapM (\i -> return (10 `div` i)) [1, 0, 2]; putStrLn "mapped"; print (head xs)`` | `mapped`・`10`、終了コード 0 | `divide by zero` で失敗 |
| `count 0 acc = return acc` を `count 4 (error "acc")` で呼んでから `putStrLn "done"` | `done` の後に失敗 | `done` を出さずに失敗 |
| `x <- fmap (const undefined) (return ()); putStrLn "fmap"; print x` | `fmap` の後に失敗 | `fmap` を出さずに失敗 |
| `a <- fmap head getArgs; putStrLn "args"; putStrLn a` (引数なし) | `args` の後に失敗 | `args` を出さずに失敗 |
| `n <- fmap read getLine :: IO Int; putStrLn "line read"; print n` (入力 `abc`) | `line read` の後に失敗 | `line read` を出さずに失敗 |
| `pure (undefined :: Int) >> putStrLn "then"` | `then` | 失敗 |
| `mapM_ (\_ -> return (undefined :: Int)) [1, 2]; putStrLn "mapM_"` | `mapM_` | 失敗 |
| `foldM (\_ x -> return (if x == 2 then error "two" else x)) 0 [1, 2, 3]` の後に表示 | `folded`・`3` | `two` で失敗 |
| `xs <- sequence [return 1, return undefined, return 3]; print (length xs)` | `3` | 失敗 |
| `(_, b) <- (,) <$> return undefined <*> return 2; print b` | `2` | 失敗 |
| `r <- newIORef (undefined :: Int); putStrLn "made"; writeIORef r 1; readIORef r >>= print` | `made`・`1` | 失敗 |
| `writeIORef r undefined; putStrLn "written"; writeIORef r 2; readIORef r >>= print` | `written`・`2` | 失敗 |
| `modifyIORef r (\_ -> error "modified"); putStrLn "modified"; writeIORef r 3; …` | `modified`・`3` | `modified` で失敗 |
| `writeIORef r (error "stored"); v <- readIORef r; putStrLn "read"; print v` | `read` の後に失敗 | `read` を出さずに失敗 |
| `writeIORef r (error "never"); _ <- readIORef r; putStrLn "ok"` | `ok` | 失敗 |

評価されるのは WHNF までで、フィールドの中は遅延のまま。`(a, b) <- return (undefined, 2)` と、`Just ⊥` を格納した `IORef` の読み出しは
GHC と同じに動く。`IORef` には WHNF の値しか格納されないので、`readIORef` がサンクを返すことはない (読み出しの結果は、格納のときに
評価済み)。

FEAT-0145 への影響: `try (return ⊥)` は GHC では `Right ⊥`、aCHC では `Left` になる。`evaluate x` と `return x` は aCHC では
同じ動作 (どちらもアクションの実行で `x` を WHNF にする)。

## 再現手順

```haskell
main :: IO ()
main = do
  _ <- return (error "never" :: Int)
  putStrLn "ok"
```

```sh
achc build -O0 -o q1 q1.hs && ./q1    # q1: never (と CallStack)、終了コード 1。GHC は ok を出して 0
```

## 期待される動作

GHC と同じく、IO のアクションの結果と `IORef` に格納する値は、使われるまで評価しない。または、この違いを非互換として記録し、
差分テストがこの違いに頼らないようにする (下の「修正の方向」の 2)。

## 原因

- `prim$io_return x w = x` (crates/achc-desugar/src/prims.core): 関数の呼び出しは結果を WHNF で返すので、`return x` はアクションの
  実行で `x` を評価する。`prim$io_bind` は `let! x = m w` で結果を束縛する。`fmap`・`mapM`・`sequence`・`<*>` などはどれも
  `return` を通るので、同じく結果を評価する。
- `prim$ioref_new`・`prim$ioref_write` は値を外部関数 `cirka_mutvar_new`・`cirka_mutvar_write` に渡し、MIR は外部関数の引数を
  WHNF に評価してから渡す (crates/cirka-mir/src/lower.rs の `Expr::Extern`)。

## 修正の方向

どちらかを選ぶ。

1. IO の結果を遅延にする: アクションの結果を遅延の箱 (遅延のフィールドを 1 つ持つ組) で返し、結果がすぐ評価される所では CPR が
   箱を消す (FEAT-0057 の IO の結果の unboxing と同じ仕組み)。`return x` は `x` をサンクのまま箱に入れる。`IORef` には評価しない
   値を格納する経路 (箱に入れて格納する、または引数を評価しない外部関数の印) が要る。箱が消えない IO のループでは bind ごとに確保が
   増える (BUG-0011 で減らした費用が戻る) ので、ベンチの前後を測る。
2. 非互換として記録する: IO の結果と `IORef` の中身は WHNF (`return x` は `return $! x` と同じ)。02-language-extensions.md §10 に
   書き、GHC との差分テストは `return ⊥` や `writeIORef r ⊥` が評価されないことに頼らない。

FEAT-0145 では 2 を採り、02 §10 と 14-achc-advanced.md §2.2 に記録した。1 はこのチケットで扱う。

## 修正

方向 1 を採る (ADR-138、06-ir.md §1.6 の IO の結果の箱)。`IO a` を `Unit# -> Lazy a` の newtype にする。

- [x] 1. 設計 (06-ir.md §1.6、02 §10 と 14 §2.2 の非互換の記述を外す、ADR-138)
- [x] 2. 閉じた定数の構築子の適用を、トップレベルの静的なオブジェクトに浮上させる (Core。`return ()` の箱を確保しない)
- [x] 3. 表現の変更: `Lazy` と `IO`、箱の型で書く基本演算 (`io_return`・`io_bind`・`io_run`・`catch`・`cleanup`・`IORef`)、
      脱糖器の包み (`foreign import prim`)・`main`・捕まらなかった例外のフック・FFI (C の関数の結果・コールバック・`wrapper`)。
      回帰テスト (上の表のプログラムを GHC との差分テストにする)
- [x] 4. 費用の計測 (ベンチの命令数) と、必要なら FEAT-0081 (葉 1 つの評価済みの結果の分解)・FEAT-0057 (IO の worker の結果の CPR)

## メモ

- 手順 2: Core の最後のパス `statics` (crates/cirka-core/src/statics.rs)。関数の中の定数だけの構築子の適用を大域変数に束縛し、
  MIR がそれを静的なオブジェクトにする (FEAT-1006)。入れ子の構築子もそれぞれ大域変数にする。線形の型・型変数を含む型・newtype・
  箱なしの組は対象外。単純化器が分解の位置に値を戻す (FEAT-1004) ので、最適化の最後に行う。
- 手順 3: `IO a` = `Unit# -> Lazy a`。結果を評価済みで返す基本演算 (約 60 個) は `… -> Unit# -> b` の型のままにし、脱糖器の
  `strict_io_adapter` が `λx̄ w. let! r = p x̄ w in Lazy r` で包む (型が `io_rep_with(ty, false)` と一致するとき)。`io_return`・
  `io_bind`・`io_run`・`catch`・`cleanup`・`IORef` の 3 つは箱の型で書いた。`IORef` は箱 `Lazy x` を格納し、読み出しは格納した箱を
  そのまま返す (確保しない)。FFI: C の関数の `IO` の結果は `let! v = … in Lazy v`、コールバックの `IO` は箱を分解、`wrapper` の
  作る関数も箱に入れる。`main` は箱を評価しない (結果は使わない)。捕まらなかった例外のフックは箱を分解して終了コードを評価する。
- 手順 3 で見つかった問題: 16 個の `try (evaluate …)` と `either` を並べた `exc_runtime_texts` の `-O2` のコンパイルが終わらなかった。
  `either` の両方の分岐がアクションの結果の箱 `Lazy r` で終わるので、case-of-case の「内側の結果が既知の構築子」の条件が成り立ち、
  外側の選択肢 (do ブロックの残り) が分岐ごとに複製される。複製の大きさに上限がなく、文ごとに 2 倍になっていた。修正:
  - 既知の構築子の case-of-case の複製の大きさを `4 × INLINE_SIZE` (240) までにし、1 つの束縛の 1 回の単純化での合計も
    同じ大きさまでにする (`KNOWN_COPIES`・`CASE_COPY_BUDGET`)。複製は中の case を単純化する前に作られ、中でまた複製されるので、
    1 回ごとの上限だけでは入れ子の深さについて指数的な仕事が残る (遅延のフィールドの箱を 12 段重ねた関数で `known_case` が
    24594 回、10 秒。単体テストの 14 段では 36 秒)。合計の上限の後は 14 段で 528 回・0.8 秒、大きさ 6022 (合計を 960 にすると
    3687 回・2.9 秒・24078 で、どちらも小さい方が良かった)。単体テスト `case_of_case_copies_of_known_returns_are_bounded`。
  - 複製しない場合に箱を作らないよう、積の合流点 (FEAT-1009、`join.rs`) をフィールド 1 つの積に広げた: すべての返却がフィールドに
    値を置くなら `let! x = case … in e`、それ以外 (サンクかもしれない) は `UTup1` (MIR は評価せずに合流点に渡す)。単体テスト
    `join_passes_one_field`、Core の実行テスト `tests/core/run/utup1_lazy_join.core` (評価すると panic するサンクが渡るだけで
    評価されない)。
- 回帰テスト: `tests/achc/diff/io_lazy_results.hs` (表のうち最後まで動くものと `try (return ⊥)` が `Right`・`evaluate` は `Left`)、
  `io_lazy_result_used.hs`・`io_lazy_loop_result.hs`・`io_lazy_ioref.hs` (使われた所で失敗する 3 つ)。GHC の出力と一致する。
- 手順 4 (費用): ベンチの全プログラムを `-O2` で、修正前 (2eec704) と後のコンパイラで作って比べた (cachegrind の命令数、引数は小さく)。
  出力はすべて同じ。命令数は binary-trees `own.chs` 0.834 倍・`plain.hs` 0.961 倍 (深さ 0 の `make` が返す `Node Leaf Leaf` が
  静的なオブジェクトになり、木の節の半分を確保しない)、fannkuch-redux `plain.hs` 0.990 倍、ほかは ±0.01% 以内 (session はスレッドの
  進み方で変わる)。IO のループの `max-allocs` (h3/borrow_loop・when_loop など) とゼロコストの組のテストもそのまま通る。費用が増えない
  ので、FEAT-0081・FEAT-0057 はこのチケットの条件にせず、それぞれのチケットで行う。array-sort `plain.hs` は `Data.Array.ST` がない
  ので前後とも作れない (既知)。
- 探査のプログラムと出力は docs/artifacts/feat0145/review/ (q1〜q3・p12) と docs/artifacts/feat0145/fix/ (f1〜f9・r1〜r6) に
  置いた (git 管理外)。
