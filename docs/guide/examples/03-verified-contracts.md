# 例 3: 検証された契約

[目次 (README)](../README.md) | 前: [02-borrowing-and-unique.md](02-borrowing-and-unique.md) | 次: [04-effects-and-sessions.md](04-effects-and-sessions.md)

型・契約・全域性で、プログラムの性質を Z3 に示させる例です。理論は [../book/04-dependent-types-and-proofs.md](../book/04-dependent-types-and-proofs.md) にあります。
Z3 が必要です (Docker のイメージに入っています)。

## 検証された挿入ソート

挿入ソートの型が、「結果は入力と同じ長さ」であることを表します (`Vect n Int` から `Vect n Int`)。
3 つの数の整列は、不変条件つきのデータ型 `Sorted3` で、結果が整列していることを Z3 が示します。
`total` が、どちらも停止することを示します。

```cirka
module Main;

-- A verified sort (FEAT-0235): insertion sort over `Vect`. The type says
-- the result has as many elements as the input, the sortedness is proved
-- for small fixed sizes by a sorting network whose contracts Z3 checks,
-- and `total` proves both terminate.

import Data.Vect as V;

-- ---- insertion sort: the length is in the type ----

total fn insert[implicit n : _](x : Int, x1 : V.Vect n Int) -> V.Vect (S n) Int {
  match x1 {
    V.VNil => V.VCons x V.VNil;
    V.VCons y ys => if (x <= y) { V.VCons x (V.VCons y ys) } else { V.VCons y (insert x ys) };
  }
}

total fn isort[implicit n : _](x0 : V.Vect n Int) -> V.Vect n Int {
  match x0 {
    V.VNil => V.VNil;
    V.VCons x xs => insert x (isort xs);
  }
}

-- ---- a sorting network for three elements ----

data Sorted3 -> Type {
  MkSorted3 : (a : Int) -> (b : Int) -> (c : Int) -> Sorted3 invariant (a <= b && b <= c);
}

total fn sort3(a : Int, b : Int, c : Int) -> Sorted3 {
  let a1 = if (a <= b) { a } else { b };
  let b1 = if (a <= b) { b } else { a };
  let b2 = if (b1 <= c) { b1 } else { c };
  let c2 = if (b1 <= c) { c } else { b1 };
  let a3 = if (a1 <= b2) { a1 } else { b2 };
  let b3 = if (a1 <= b2) { b2 } else { a1 };
  MkSorted3 a3 b3 c2
}

total fn isSorted(x0 : List Int) -> Bool {
  match x0 {
    [] => True;
    x :: [] => True;
    x :: y :: rest => x <= y && isSorted (y :: rest);
  }
}

fn showList(x0 : List Int) -> String {
  match x0 {
    [] => "";
    x :: [] => show x;
    x :: xs => show x ++ " " ++ showList xs;
  }
}

fn main() -> IO () do {
  let v = isort (V.fromList [5, 2, 9, 1, 5, 6]);
  putStrLn (showList (V.toList v));
  printInt (V.length v);
  match sort3 3 1 2 {
    MkSorted3 a b c => putStrLn (showList [a, b, c]);
  };
  if (isSorted (V.toList v)) { putStrLn "sorted" } else { putStrLn "not sorted" }
}
```

```output
1 2 5 5 6 9
6
1 2 3
sorted
```

## 配列の上の構文解析器

位置が配列の範囲内であることを、位置の洗練 (すべての関数が `0 <= pos <= size` を要求し、結果も保つ `ensures`) で示します。
そのため、入力を読むときに範囲の検査が要りません。

```cirka
module Main;

-- A parser over an array of bytes (FEAT-0235): arithmetic with `+`, `-`,
-- `*` and parentheses. A position is an index refinement: every function
-- requires `0 <= pos <= size`, and every result keeps it (`ensures`), so
-- reading the input needs no bounds checks.

import Data.Array as A;
import Data.String as S;

data Parsed -> Type {
  MkParsed : (value : Int) -> (pos : Int) -> Parsed;
}

-- The position of a result is still within the input.
fn within(src : A.Array Int, from : Int, r : Parsed) -> Bool {
  match r {
    MkParsed _ p => from <= p && p <= A.size src;
  }
}

fn peek(src : A.Array Int, refined(pos : Int | 0 <= pos && pos <= A.size src)) -> Int {
  if (pos < A.size src) { A.index src pos } else { 0 }
}

fn isDigitB(b : Int) -> Bool { b >= 48 && b <= 57 }

fn number(
  src : A.Array Int,
  pos : Int,
  refined(acc : Int | 0 <= pos && pos <= A.size src)
) -> Parsed
  ensures (within src pos)
{
  if (pos < A.size src && isDigitB (A.index src pos)) {
    number src (pos + 1) (acc * 10 + A.index src pos - 48)
  } else {
    MkParsed acc pos
  }
}

fn atom(src : A.Array Int, refined(pos : Int | 0 <= pos && pos <= A.size src)) -> Parsed
  ensures (within src pos)
{
  if (peek src pos == 40) {
    match expr src (pos + 1) {
      MkParsed v p => if (peek src p == 41) { MkParsed v (p + 1) } else { MkParsed v p };
    }
  } else {
    number src pos 0
  }
}

fn termRest(
  src : A.Array Int,
  pos : Int,
  refined(acc : Int | 0 <= pos && pos <= A.size src)
) -> Parsed
  ensures (within src pos)
{
  if (peek src pos == 42) {
    match atom src (pos + 1) {
      MkParsed v p => termRest src p (acc * v);
    }
  } else {
    MkParsed acc pos
  }
}

fn term(src : A.Array Int, refined(pos : Int | 0 <= pos && pos <= A.size src)) -> Parsed
  ensures (within src pos)
{
  match atom src pos {
    MkParsed v p => termRest src p v;
  }
}

fn exprRest(
  src : A.Array Int,
  pos : Int,
  refined(acc : Int | 0 <= pos && pos <= A.size src)
) -> Parsed
  ensures (within src pos)
{
  if (peek src pos == 43) {
    match term src (pos + 1) {
      MkParsed v p => exprRest src p (acc + v);
    }
  } else if (peek src pos == 45) {
    match term src (pos + 1) {
      MkParsed v p => exprRest src p (acc - v);
    }
  } else {
    MkParsed acc pos
  }
}

fn expr(src : A.Array Int, refined(pos : Int | 0 <= pos && pos <= A.size src)) -> Parsed
  ensures (within src pos)
{
  match term src pos {
    MkParsed v p => exprRest src p v;
  }
}

fn eval(s : String) -> Int {
  let t = S.toStr s;
  let src = A.generate (S.length t) (\i => S.byteAt t i);
  match expr src 0 {
    MkParsed v _ => v;
  }
}

fn main() -> IO () do {
  printInt (eval "1+2*3");
  printInt (eval "(1+2)*3");
  printInt (eval "10-4-3");
  printInt (eval "2*(3+4)*5-1")
}
```

```output
7
9
3
69
```

## 示せない契約は拒否される

洗練型の引数に、0 を渡すプログラムです。評価で `False` と分かるので、Z3 がなくても `E0501` で拒否されます。

```cirka,fail=E0501
module Main;

fn safeDiv(n : Int, refined(d : Int | d /= 0)) -> Int { n / d }

fn main() -> IO () { printInt (safeDiv 1 0) }
```

事前条件を示せない呼び出し (`clamp n 0 n` は `lo <= hi` を満たさない) は、反例 (`n = 1`) つきで拒否されます。

```cirka,fail=E0501
module Main;

fn clamp(lo : Int, hi : Int, x : Int) -> Int requires (lo <= hi) {
  if (x < lo) { lo } else if (x > hi) { hi } else { x }
}

fn useClamp(n : Int) -> Int {
  if (n == 1) { clamp n 0 n } else { 0 }
}

fn main() -> IO () {
  printInt (useClamp 0)
}
```

## 証明は実行時の費用がない

`erased` の証明を持つ関数は、証明を取り除いた関数と、同じコードに最適化されます ([../book/04-dependent-types-and-proofs.md](../book/04-dependent-types-and-proofs.md) の §2)。
Z3 で示せない契約を、エラーにせず実行時に検査したいときは `--contracts=check` を付けます (示せた契約は検査しません。評価で `False` になる義務と、消去される位置の義務は `check` でも `E0501` です)。

---

[目次 (README)](../README.md) | 前: [02-borrowing-and-unique.md](02-borrowing-and-unique.md) | 次: [04-effects-and-sessions.md](04-effects-and-sessions.md)
