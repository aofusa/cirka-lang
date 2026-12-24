# 例 2: 借用と一意な配列

[目次 (README)](../README.md) | 前: [01-hello-and-cli.md](01-hello-and-cli.md) | 次: [03-verified-contracts.md](03-verified-contracts.md)

一意な (`Unique`) 配列を、コピーなしでその場で更新する例です。理論は [../book/03-ownership-and-borrowing.md](../book/03-ownership-and-borrowing.md) にあります。

## 一意な配列を手で渡す

`Unique` の配列は、更新のたびに新しい所有者を返します。挿入ソートを、配列を引数と結果で受け渡して書きます (`lin` は、その値を多くて 1 回使うことを表します。使わない値は、捨てられる型ならコンパイラが後始末を入れます)。

```cirka
-- borrow_loop.cirka with the array threaded by hand.
import Data.Array.Unboxed as U;

fn sink(lin u : Unique (U.UArray Int), j : Int, k : Int) -> (Unique (U.UArray Int), Int) {
  if (j <= 0) {
    (u, k)
  } else {
    match U.read u (j - 1) {
      (u, MkUr x) => match U.read u j {
        (u, MkUr y) => if (x <= y) { (u, k) } else { sink (U.swap u (j - 1) j) (j - 1) (k + 1) };
      };
    }
  }
}

fn outer(lin u : Unique (U.UArray Int), i : Int, n : Int, k : Int) -> (Unique (U.UArray Int), Int) {
  if (i >= n) {
    (u, k)
  } else {
    match sink u i 0 {
      (u, s) => outer u (i + 1) n (k + s);
    }
  }
}

fn fill(lin u : Unique (U.UArray Int), i : Int, n : Int) -> Unique (U.UArray Int) {
  if (i >= n) { u } else { fill (U.write u i ((i * 7919) % 1009)) (i + 1) n }
}

fn main() -> IO () do {
  let n = 300;
  match outer (fill (U.zeros n) 0 n) 1 n 0 {
    (u, swaps) => do {
      print swaps;
      let v = freeze u;
      print [U.get v 0, U.get v 1, U.get v 150, U.get v 299]
    };
  }
}
```

```output
22629
[Just 0, Just 1, Just 509, Just 1006]
```

## 借用で書く

同じ挿入ソートを、借用で書きます。`borrow arr as a { … }` の中では、配列を渡し直さずに `readB`・`swapB` で読み書きできます。
**費用は、手で渡す版より増えません** (テストで、確保の数・実行する命令と参照カウントの操作の数・最適化後の MIR の大きさが、手で渡す版を超えないことを確かめています)。出力も同じです。

```cirka
-- Insertion sort through a borrow (spec-v0.0.3.md §2.5): it costs no more
-- than threading the array by hand (owned_loop.cirka): no more
-- allocations, instructions or reference-count operations (FEAT-0061).
import Data.Array.Unboxed as U;
import Data.Borrow;

-- Sinks element `j`; the number of swaps.
fn sink[implicit r : _](
  a : Ref (Unique (U.UArray Int)) r,
  j : Int,
  k : Int
) -> Borrow (Unique (U.UArray Int)) r Int {
  if (j <= 0) {
    pure k
  } else do {
    x <- U.readB a (j - 1);
    y <- U.readB a j;
    if (x <= y) {
      pure k
    } else do {
      U.swapB a (j - 1) j;
      sink a (j - 1) (k + 1)
    }
  }
}

fn outer[implicit r : _](
  a : Ref (Unique (U.UArray Int)) r,
  i : Int,
  n : Int,
  k : Int
) -> Borrow (Unique (U.UArray Int)) r Int {
  if (i >= n) {
    pure k
  } else do {
    s <- sink a i 0;
    outer a (i + 1) n (k + s)
  }
}

fn fill(lin u : Unique (U.UArray Int), i : Int, n : Int) -> Unique (U.UArray Int) {
  if (i >= n) { u } else { fill (U.write u i ((i * 7919) % 1009)) (i + 1) n }
}

fn main() -> IO () do {
  let n = 300;
  match (borrow (fill (U.zeros n) 0 n) as a { outer a 1 n 0 }) {
    (u, swaps) => do {
      print swaps;
      let v = freeze u;
      print [U.get v 0, U.get v 1, U.get v 150, U.get v 299]
    };
  }
}
```

```output
22629
[Just 0, Just 1, Just 509, Just 1006]
```

## 配列と篩 (unboxed な配列)

`Int` などの要素を直接置く `Data.Array.Unboxed` の配列は、その場更新で配列をコピーしません。素数の篩の例です。

```cirka
-- Unboxed arrays (FEAT-0211): the `Unbox` element types, shared and
-- unique operations, and an in-place sieve without copies.
import Data.Array.Unboxed as U;
import Data.Array.Unboxed (UArray, (!));

fn cross(lin u : Unique (UArray Bool), j : Int, step : Int, n : Int) -> Unique (UArray Bool) {
  if (j >= n) { u } else { cross (U.write u j False) (j + step) step n }
}

fn sieve(lin u : Unique (UArray Bool), i : Int, n : Int) -> Unique (UArray Bool) {
  if (i * i >= n) {
    u
  } else {
    match U.read u i {
      (u, MkUr True) => sieve (cross u (i * i) i n) (i + 1) n;
      (u, MkUr False) => sieve u (i + 1) n;
    }
  }
}

fn countTrue(a : UArray Bool) -> Int { U.foldl (\c, b => if (b) { c + 1 } else { c }) 0 a }

fn main() -> IO () do {
  let a = U.generate 5 (\i => i * 3);
  putStrLn (show a);
  printInt (a ! 2);
  let f = U.fromList [1.5, 2.5];
  putStrLn (show f);
  let c = U.fromList ['h', 'i'];
  putStrLn (show c);
  let b = U.map (\x => x > 5) a;
  putStrLn (show b);
  let w = U.fromList [primIntToUInt 7];
  putStrLn (show w);
  let s = U.swap (U.new 3 'x') 0 1;
  putStrLn (show (freeze (U.write s 2 'y')));
  printInt (U.foldl (\s, x => s + x) 0 a);
  let n = 10000;
  let primes = freeze (sieve (U.write (U.write (U.new n True) 0 False) 1 False) 2 n);
  printInt (countTrue primes);
  putStrLn (show (U.get primes 9973))
}
```

```output
[0, 3, 6, 9, 12]
6
[1.5, 2.5]
['h', 'i']
[False, False, True, True, True]
[7]
['x', 'x', 'y']
30
1229
Just True
```

---

[目次 (README)](../README.md) | 前: [01-hello-and-cli.md](01-hello-and-cli.md) | 次: [03-verified-contracts.md](03-verified-contracts.md)
