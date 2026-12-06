# BUG-0048: IO の結果と `IORef` の中身が、アクションを実行した時点で WHNF に評価される (`return ⊥ >>= k` が失敗する)

- 状態: in-progress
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

- [ ] 1. 設計 (06-ir.md §1.6、02 §10 と 14 §2.2 の非互換の記述を外す、ADR-138)
- [ ] 2. 閉じた定数の構築子の適用を、トップレベルの静的なオブジェクトに浮上させる (Core。`return ()` の箱を確保しない)
- [ ] 3. 表現の変更: `Lazy` と `IO`、箱の型で書く基本演算 (`io_return`・`io_bind`・`io_run`・`catch`・`cleanup`・`IORef`)、
      脱糖器の包み (`foreign import prim`)・`main`・捕まらなかった例外のフック・FFI (C の関数の結果・コールバック・`wrapper`)。
      回帰テスト (上の表のプログラムを GHC との差分テストにする)
- [ ] 4. 費用の計測 (ベンチの命令数) と、必要なら FEAT-0081 (葉 1 つの評価済みの結果の分解)・FEAT-0057 (IO の worker の結果の CPR)

## メモ

- 探査のプログラムと出力は docs/artifacts/feat0145/review/ (q1〜q3・p12) と docs/artifacts/feat0145/fix/ (f1〜f9・r1〜r6) に
  置いた (git 管理外)。
