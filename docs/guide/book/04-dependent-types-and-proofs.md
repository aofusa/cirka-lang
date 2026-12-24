# 依存型と証明

[目次 (README)](../README.md) | 前: [03-ownership-and-borrowing.md](03-ownership-and-borrowing.md) | 次: [05-effects-caps-sessions.md](05-effects-caps-sessions.md)

CirkaLang では、型が値に依存できます。型に「長さ `n` のベクトル」と書いたり、「0 でない `Int`」と書いたりして、プログラムの性質をコンパイル時に確かめます。
証明は**実行時の費用がゼロ**です。証明と述語は消去されるので、証明を書いても、生成されるコードは変わりません。洗練型の義務は Z3 が示し、示せずに実行時の検査にしたものだけが費用になります (§7)。

この章の例のうち、洗練型・契約・全域性の尺度を使うものは、SMT ソルバ Z3 で検査します。Docker のイメージには Z3 が入っています。
Z3 が決められない義務は `W0503` の警告とともに実行時の検査になります。示せない義務をエラーにせず実行時に検査したいときは `--contracts=check` を使います (§7)。

## 1. 依存型: 長さを型に持つベクトル

`Vect n a` は、長さがちょうど `n` の `a` のベクトルです。長さ `n` は型の中の `Nat` で、実行時には要りません (`erased`)。
構築子を `名前 : 型;` の形で書くので、各構築子が結果の型 (`Vect Z a` と `Vect (S n) a`) を決めます。

```cirka
module Main;

data Vect -> (erased n : Nat) -> (a : Type) -> Type {
  VNil : [implicit a : Type] -> Vect Z a;
  VCons : [implicit a : Type, implicit n : _] -> a -> Vect n a -> Vect (S n) a;
}

fn vappend[implicit n : _, implicit a : Type, implicit m : _](
  x0 : Vect n a,
  ys : Vect m a
) -> Vect (plus n m) a {
  match x0 {
    VNil => ys;
    VCons x xs => VCons x (vappend xs ys);
  }
}

fn vhead[implicit n : _, implicit a : Type](x0 : Vect (S n) a) -> a {
  match x0 {
    VCons x _ => x;
  }
}

fn vmap[implicit a : Type, implicit b : Type, implicit n : _](
  f : a -> b,
  x1 : Vect n a
) -> Vect n b {
  match x1 {
    VNil => VNil;
    VCons x xs => VCons (f x) (vmap f xs);
  }
}

fn vzip[implicit n : _, implicit a : Type, implicit b : Type](
  x0 : Vect n a,
  x1 : Vect n b
) -> Vect n (a, b) {
  match (x0, x1) {
    (VNil, VNil) => VNil;
    (VCons x xs, VCons y ys) => VCons (x, y) (vzip xs ys);
  }
}

fn vsum[implicit n : _](x0 : Vect n Int) -> Int {
  match x0 {
    VNil => 0;
    VCons x xs => x + vsum xs;
  }
}

fn replicate[implicit a : Type](n : Nat, x : a) -> Vect n a {
  match n {
    Z => VNil;
    S k => VCons x (replicate k x);
  }
}

fn pairSum(x0 : (Int, Int)) -> Int {
  match x0 {
    (a, b) => a * b;
  }
}

fn main() -> IO () do {
  let v = vappend (replicate 3 2) (VCons 10 (VCons 20 VNil));
  printInt (vsum v);
  printInt (vhead (vmap (\x => x + 1) v));
  printInt (vsum (vmap pairSum (vzip v v)))
}
```

```output
36
3
512
```

- `vappend` の結果の型 `Vect (plus n m) a` は、型の中で `plus` を計算します。型の等しさは、定義を展開して判定します。
- `vhead` は `Vect (S n) a` だけを受け取るので、空のベクトルに `vhead` を呼ぶプログラムは、型検査を通りません。
- `match` で分解すると、型が精密になります。`VNil` の枝では `n` が `Z` に、`VCons` の枝では `S k` になります。
- `vzip` のように 2 つのベクトルを同時に照合するときは、`match (x0, x1) { … }` と書き、ありえない組み合わせは書きません。

## 2. 消去: 実行時に存在しない値

`erased` (多重度 0) の仮引数・型・証明は、実行時にありません。実行時に使うと `E0304` です。

```cirka,fail=E0304
module Main;

fn bad(erased n : Int) -> Int { n + 1 }

fn main() -> IO () { pure () }
```

型の引数 (`Type` などの宇宙の型を持つ引数) は、`erased` と書かなくても多重度 0 です。
次のプログラムは、証明つきの関数を使っています。`plusZ` は `plus n Z === n` (等式) の証明で、`grow` は `rewrite` で型を書き換え、
`safeDiv` は「割る数が 0 でない」証拠 `So (nonZero d)` を `erased` で受け取ります。

```cirka
module Main;

-- With proofs (spec-v0.0.4.md §2.4): the generated code is the same as
-- proof_none.cirka, which has none.

data Box -> (erased n : Nat) -> Type {
  MkBox : [implicit n : _] -> Int -> Box n;
}

total fn plusZ(n : Nat) -> plus n Z === n {
  match n {
    Z => Refl;
    S k => cong S (plusZ k);
  }
}

fn grow(erased n : Nat, b : Box (plus n Z)) -> Box n { rewrite sym (plusZ n) { b } }

total fn nonZero(d : Int) -> Bool { not (primEqInt d 0) }

-- The divisor is not zero.
fn safeDiv(n : Int, d : Int, erased prf : So (nonZero d)) -> Int { n / d }

-- A refinement (spec-v0.0.4.md §3), decided by evaluation here.
fn twice(refined(x : Int | x > 0)) -> Int { x + x }

fn unbox[implicit n : _](x0 : Box n) -> Int {
  match x0 {
    MkBox x => x;
  }
}

fn main() -> IO () { printInt (unbox (grow (S Z) (MkBox (safeDiv (twice 42) 2 Oh)))) }
```

```output
42
```

同じプログラムから証明を取り除いたものが、次です。**生成されるコード (`-O2` の MIR。`cirka build` の既定) は、上のプログラムと同じです** (テストで確かめています)。

```cirka
module Main;

-- proof_erased.cirka without its proofs.

data Box -> (erased n : Nat) -> Type {
  MkBox : [implicit n : _] -> Int -> Box n;
}

fn grow(erased n : Nat, b : Box n) -> Box n { b }

fn safeDiv(n : Int, d : Int) -> Int { n / d }

fn twice(x : Int) -> Int { x + x }

fn unbox[implicit n : _](x0 : Box n) -> Int {
  match x0 {
    MkBox x => x;
  }
}

fn main() -> IO () { printInt (unbox (grow (S Z) (MkBox (safeDiv (twice 42) 2)))) }
```

```output
42
```

## 3. 等式の証明: `===`・`Refl`・`rewrite`

| 書き方 | 意味 |
|--------|------|
| `a === b` | `a` と `b` が等しい、という命題 (型)。比較の `==` (`Bool`) とは別です |
| `Refl` | 両辺が (評価して) 同じときの証明 |
| `sym p`・`trans p q`・`cong f p` | 対称・推移・関数の適用についての等式の性質 |
| `rewrite p { e }` | `p : a === b` を使い、目標 (期待される型) の中の `a` をすべて `b` に置き換えた型で `e` を検査する |
| `So b`・`Oh` | `Bool` の式 `b` が `True` であることの証拠と、その唯一の証明 |
| `Void`・`absurd` | 証明できない命題 (空の型) と、そこからの導出 |

証明は、**結果の型が命題である全域な関数**です。上の `plusZ` は、`n` についての再帰が、帰納法の証明になっています。

```text
total fn plusZ(n : Nat) -> plus n Z === n {
  match n {
    Z => Refl;                    -- plus Z Z は Z に評価される
    S k => cong S (plusZ k);      -- 再帰呼び出しが帰納法の仮定
  }
}
```

間違った証明は拒否されます。`Refl` は、両辺が評価して同じになるときだけ使えます。

```cirka,fail=E1200
module Main;

-- A wrong proof: `Refl` does not prove `plus n Z = n` for a variable `n`.
total fn plusZero(n : Nat) -> plus n Z === n { Refl }

-- A wrong claim.
total fn bad() -> plus (S Z) (S Z) === S Z { Refl }

fn main() -> IO () { pure () }
```

`rewrite` に等式でないものを渡すと `E1250`、置き換える対象が目標にないと `E1251` です。

```cirka,fail=E1250
module Main;

fn notEq(n : Nat) -> plus n Z === n { rewrite n { Refl } }

fn main() -> IO () { pure () }
```

```cirka,fail=E1251
module Main;

fn nothing(n : Nat, m : Nat, p : plus n Z === n) -> m === m { rewrite p { Refl } }

fn main() -> IO () { pure () }
```

証明は消去されるので、**本当に存在しなければなりません**。止まらない関数や `partial` な関数で作った「証明」は `E0506` で拒否されます
(実行されない証明が、`panic` や無限ループで済んでしまうと、何も保証しなくなるからです)。

なお、v0.1.0 には宇宙の階層がなく (`Type : Type`)、論理としては矛盾する項を書きうるので、証明は完全な健全性を保証しません (spec-v0.1.0.md §12)。
信頼の基盤は、Z3・ライブラリのプリミティブと `trusted` な仕様・`--libraries=trust` で信頼するライブラリの証明・`--contracts=off` で調べない義務です。

```cirka,fail=E0506
module Main;

-- E0506: a proof must be total (it is erased, so it must really exist).
fn loop(n : Nat) -> plus n Z === n { loop n }

partial fn half(n : Nat) -> plus n Z === n {
  match n {
    Z => Refl;
  }
}

fn main() -> IO () { pure () }
```

## 4. 全域性: `total`・`covering`・`partial`

| 修飾子 | 意味 |
|--------|------|
| (なし) = `covering` | `match` が網羅的 (停止は問わない) |
| `total` | 網羅的で、必ず止まり、`panic` しない。呼ぶ関数もすべて全域でなければならない (違反は `E0504`) |
| `partial` | `match` の欠けた場合に来ると `panic` する |

停止性は、再帰のたびに値が構造的に小さくなることで示します (size-change 原理)。`Int` の再帰は、`decreasing (式)` で**尺度**を示します。
尺度が再帰のたびに小さくなり、0 以上であることを Z3 が示します。尺度を書かなくても、`Int` と `Nat` の仮引数を 1 つずつ試します。
尺度は実行時に残りません。

```cirka
module Main;

-- Termination by measures (spec-v0.0.4.md §1.3), decided by Z3.

-- `%` cannot overflow and its result is below a positive divisor, so `b`
-- decreases while it is positive. (`abs b` is not a measure: the absolute
-- value of the smallest `Int` wraps, BUG-0018.)
total fn gcdPos(a : Int, b : Int) -> Int decreasing (b) {
  if (b <= 0) { a } else { gcdPos b (a % b) }
}

total fn gcd(a : Int, b : Int) -> Int { gcdPos (abs a) (abs b) }

-- A decreasing `Int` parameter is found without a measure.
total fn countdown(n : Int, acc : List Int) -> List Int {
  if (n <= 0) { acc } else { countdown (n - 1) (n :: acc) }
}

-- Two indices that meet in the middle. (`hi - lo` wraps for a very
-- negative `lo`: the loop starts at 0 or above.)
total fn pairs(lo : Int, hi : Int, acc : Int) -> Int decreasing (hi - lo) {
  if (lo < 0 || lo >= hi) { acc } else { pairs (lo + 1) (hi - 1) (acc + 1) }
}

fn main() -> IO () do {
  printInt (gcd 84 (-36));
  printInt (length (countdown 5 []));
  printInt (pairs 0 10 0)
}
```

```output
12
5
5
```

止まることを示せない `total` な関数は `E0502` です。

```cirka,fail=E0502
-- A `total` function whose recursion the checker cannot show to end: the
-- help writes the measure in the header of the v2 syntax (FEAT-0306).
module Main;

total fn collatz(n : Nat) -> Nat {
  match n {
    Z => Z;
    S Z => S Z;
    S (S m) => collatz (S (S (S m)));
  }
}

fn main() -> IO () { pure () }
```

型の中で使う関数は、全域でなければなりません (`E0505`)。

## 5. 洗練型: `refined(x : A | p)`

`refined(x : A | p)` は、「`p` が成り立つ `A` の値」の型です。`p` は `Bool` の式で、`x` と、前の仮引数などの外側の束縛を使えます。表現は `A` と同じで、変換の費用はありません。

```text
fn safeDiv(n : Int, refined(d : Int | d /= 0)) -> Int { n / d }
```

仮引数に洗練型を書くと、**呼び出す側が証明の義務を負い**、本体はそれを仮定できます。コンパイラは、次の順で義務を調べます。

1. 評価して `True` なら成り立ちます。条件なしに `False` なら `E0501` です。
2. そうでなければ Z3 に尋ねます。経路の条件 (`if` の条件・`match` で合った構築子) と、仮引数の洗練を仮定します。
3. 示せなければ `E0501` で、反例を添えます。Z3 が資源の上限などで決められなければ、警告 `W0503` を出し、その義務だけを実行時に検査します (`verify` のままでも)。

次は、評価だけで `False` と分かる例です。

```cirka,fail=E0501
module Main;

-- A refinement that evaluates to `False` (no Z3 needed).
fn safeDiv(n : Int, refined(d : Int | d /= 0)) -> Int { n / d }

fn main() -> IO () { printInt (safeDiv 1 0) }
```

次のプログラムは、証明で実行時の検査を取り除きます。`search` は、配列の範囲の条件を引数の洗練にして、範囲外の参照が起きないことを示します。
`avg` は `n == 0` を調べた枝でだけ、0 でない除算 `divNZ` を使います。`sign` の最後の枝は、到達できないことが証明されます。

```cirka
module Main;

-- Checks removed by proofs (spec-v0.0.4.md §5): bounds, division by zero,
-- a branch proved unreachable.

import Data.Array as A;

fn search(
  arr : A.Array Int,
  key : Int,
  lo : Int,
  refined(hi : Int | 0 <= lo && hi <= A.size arr)
) -> Int {
  if (lo >= hi) {
    -1
  } else {
    let mid = lo + (hi - lo) / 2;
    let x = A.index arr mid;
    if (x == key) {
      mid
    } else if (x < key) {
      search arr key (mid + 1) hi
    } else {
      search arr key lo mid
    }
  }
}

fn avg(s : Int, n : Int) -> Int { if (n == 0) { 0 } else { divNZ s n } }

fn sign(x : Int) -> Int {
  if (x > 0) { 1 } else if (x < 0) { -1 } else if (x == 0) { 0 } else { unreachable () }
}

fn main() -> IO () do {
  let arr = A.fromList [1, 3, 5, 7, 9];
  printInt (search arr 7 0 (A.size arr));
  printInt (avg 10 3);
  printInt (sign (-7))
}
```

```output
3
3
-1
```

洗練は、**書いた所にだけ効きます**。`x : refined(x : Int | x > 0)` の変数でも、`x + x` の型は `Int` になります。
関数の型の中の洗練は厳密に比べ、含意による部分型付けはありません。洗練の違う関数の値を渡すと、コンパイラはその場で洗練を示す義務を置き (示せなければ `E0501`)、それができない所 (リストの中の関数など) では別の型 (`E1200`) になります。

## 6. 契約: `requires`・`ensures`・`invariant`

| 書き方 | 意味 |
|--------|------|
| `requires (p)` | 関数全体の事前条件。呼び出す側が示す義務で、本体は仮定できる |
| `ensures (r => q)` | 結果 `r` についての事後条件。本体が示す義務で、呼び出す側は仮定できる |
| `decreasing (m)` | 停止の尺度 (§4) |
| `invariant (p)` | データ型の構築子の最後のフィールドの不変条件 |

```cirka
-- Preconditions (`requires`, FEAT-0305) proved by Z3 where the functions
-- are applied, under a condition or from a precondition of the caller,
-- and assumed by the bodies of the functions.
module Main;

import Data.Array as A;

-- The result is in range only because `lo <= hi`.
total fn clamp(lo : Int, hi : Int, x : Int) -> Int
  requires (lo <= hi)
  ensures (r => lo <= r && r <= hi) {
  if (x < lo) { lo } else if (x > hi) { hi } else { x }
}

fn useOk(a : Int, b : Int) -> Int {
  if (a <= b) { clamp a b 3 } else { 0 }
}

-- A partial application, proved from the precondition of the caller.
fn clampAll(lo : Int, hi : Int, xs : List Int) -> List Int requires (lo <= hi) {
  map (clamp lo hi) xs
}

-- The accesses rely on the precondition, which each call proves.
fn search(arr : A.Array Int, key : Int, lo : Int, hi : Int) -> Maybe Int
  requires (0 <= lo && hi <= A.size arr) {
  if (lo >= hi) {
    Nothing
  } else {
    let mid = lo + (hi - lo) / 2;
    let x = A.index arr mid;
    if (x == key) { Just mid }
    else if (x < key) { search arr key (mid + 1) hi }
    else { search arr key lo mid }
  }
}

fn binarySearch(arr : A.Array Int, key : Int) -> Maybe Int {
  search arr key 0 (A.size arr)
}

-- A measure, with the proof among the arguments of the recursive call,
-- proved under the condition. (On `n`: `Int` wraps, so `acc + n >= 0`
-- would not follow from `acc >= 0`, BUG-0018.)
total fn sumTo(n : Int, acc : Int) -> Int requires (n >= 0) decreasing (n) {
  if (n <= 0) { acc } else { sumTo (n - 1) (acc + n) }
}

-- Without parameters: the body relies on it. Neither evaluation nor Z3
-- knows the value of `cap` (`ord` of a character is not evaluated), so
-- `cap /= 0` follows only from `cap > 0`, and the use needs the
-- condition.
total fn cap() -> Int { ord 'd' - 96 }

fn share() -> Int requires (cap > 0) { divNZ 100 cap }

fn showMaybe(m : Maybe Int) -> String {
  match m {
    Just i => "Just " ++ show i;
    Nothing => "Nothing";
  }
}

fn main() -> IO () {
  do {
    printInt (useOk 1 5);
    printInt (useOk 5 1);
    printInt (sum (clampAll 0 10 [-5, 5, 50]));
    let arr = A.fromList [1, 3, 5, 7, 9, 11];
    putStrLn (showMaybe (binarySearch arr 7));
    putStrLn (showMaybe (binarySearch arr 4));
    printInt (sumTo 4 0);
    if (cap > 0) { printInt share } else { printInt 0 }
  }
}
```

```output
3
0
15
Just 3
Nothing
10
25
```

事前条件を示せない呼び出しは、`E0501` と反例で拒否されます。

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

診断は、示せない事前条件 (`n <= 0`) と、反例 (`n = 1`) を示します。条件を `if` で調べる・呼び出し側にも `requires` を付ける・引数を直す、のどれかで直します。

`invariant` は、データ型の値が作られるたびに示す義務です。次のプログラムには、二分探索の `ensures`、不変条件つきのデータ型 `Range`、結果を洗練する `clamp` があります。

```cirka
module Main;

-- Contracts proved by Z3 (spec-v0.0.4.md §4): binary search, a data type
-- with an invariant, requires / ensures.

import Data.Array as A;

-- Binary search in a sorted array: the index found is in bounds and holds
-- the key.
fn found(arr : A.Array Int, key : Int, r : Maybe Int) -> Bool {
  match r {
    Just i => 0 <= i && i < A.size arr && A.index arr i == key;
    Nothing => True;
  }
}

fn search(
  arr : A.Array Int,
  key : Int,
  lo : Int,
  refined(hi : Int | 0 <= lo && hi <= A.size arr)
) -> Maybe Int
  ensures (found arr key)
{
  if (lo >= hi) {
    Nothing
  } else {
    let mid = lo + (hi - lo) / 2;
    let x = A.index arr mid;
    if (x == key) {
      Just mid
    } else if (x < key) {
      search arr key (mid + 1) hi
    } else {
      search arr key lo mid
    }
  }
}

fn binarySearch(arr : A.Array Int, key : Int) -> Maybe Int ensures (found arr key) {
  search arr key 0 (A.size arr)
}

-- A data type with an invariant. (`hi - lo` wraps when `lo` is very
-- negative, BUG-0018: the range starts at 0 or above.)
data Range -> Type {
  MkRange : (lo : Int) -> (hi : Int) -> Range invariant (0 <= lo && lo <= hi);
}

total fn width(x0 : Range) -> Int ensures (w => w >= 0) {
  match x0 {
    MkRange lo hi => hi - lo;
  }
}

total fn range(a : Int, b : Int) -> Range {
  if (a < 0 || b < 0) { MkRange 0 0 } else if (a <= b) { MkRange a b } else { MkRange b a }
}

total fn clamp(lo : Int, hi : Int, refined(x : Int | lo <= hi)) -> Int
  ensures (r => lo <= r && r <= hi)
{ if (x < lo) { lo } else if (x > hi) { hi } else { x } }

fn showMaybe(x0 : Maybe Int) -> String {
  match x0 {
    Just i => "Just " ++ show i;
    Nothing => "Nothing";
  }
}

fn main() -> IO () do {
  let arr = A.fromList [1, 3, 5, 7, 9, 11];
  putStrLn (showMaybe (binarySearch arr 7));
  putStrLn (showMaybe (binarySearch arr 4));
  printInt (width (range 9 2));
  printInt (clamp 0 10 42)
}
```

```output
Just 3
Nothing
7
10
```

## 7. 契約の扱いと Z3

`--contracts=` で、洗練型と契約の扱いを選びます。

| モード | 動作 |
|--------|------|
| `verify` (既定) | Z3 で示す。示せなければ `E0501`。Z3 が決められなかった義務は `W0503` の警告とともに実行時の検査になる |
| `check` | 示せなかった義務を `W0507` で知らせ、**実行時に検査**する。違反すると `contract violated in …` で異常終了する (評価で `False` になる義務と、実行されない位置の義務は `E0501` のまま) |
| `off` | 義務を調べない。証明に頼って検査を除く関数 (`A.index`・`divNZ`・`modNZ`・`unreachable`) は検査のある演算になる (メモリ安全は保つ) |

Z3 がすべての義務を示したとき、`verify` の生成コードは契約のない同じプログラムと同じです。`off` と `verify` は、すべての義務を示したときに、上の関数を使わないプログラムでは同じコードを生成します (`W0503` の義務は、`verify` では実行時の検査になり、`off` では生成されません)。
実行時の費用が増えるのは、実行時に検査する義務 (`check` で示せなかったもの、`verify` でも Z3 が決められなかったもの (`W0503`)) だけです。

Z3 は、環境変数 `CIRKA_Z3` で指す実行ファイルを使い、資源の上限を `CIRKA_VERIFY_RLIMIT`、時間の上限を `CIRKA_VERIFY_TIMEOUT` (ミリ秒) で決めます。
結果は `_build/` の下に記録して再利用し、同じ入力には同じ結果を返します。Z3 がなければ、示せない義務は `E0501` になります。
`Int` は 64 ビットの 2 の補数で、`+`・`-`・`*`・`/` と符号反転はあふれると回り込む (ラップする) ものとして扱います (`%` はあふれません)。付属のライブラリの証明は、ライブラリのテストで示してあるので、
利用者のコンパイルでは調べません (`--libraries=trust`)。

## 次の章

[05-effects-caps-sessions.md](05-effects-caps-sessions.md): 副作用を、能力・効果・セッション型で型に出します。

---

[目次 (README)](../README.md) | 前: [03-ownership-and-borrowing.md](03-ownership-and-borrowing.md) | 次: [05-effects-caps-sessions.md](05-effects-caps-sessions.md)
