# 概要と言語の特徴

[目次 (README)](README.md) | 次: [02-quickstart.md](02-quickstart.md)

## CirkaLang とは

CirkaLang は、次の 3 つを同時に目指す言語です。

- **バグがなく、仕様を満たすことを証明できる。** Idris 2・Lean 4 のような依存型と証明を持ちます。
- **Haskell のような表現力を持つ。** 代数的データ型・トレイト・高階関数・型の計算を書けます。
- **Rust のように、GC なしでメモリ安全かつ速い。** CUI・サーバ・GUI (Vulkan)・システムコールなどの通常のプログラミングに使います。

優先順位は、(1) 性能と GC なしのメモリ安全、(2) 証明系、(3) 実用性の拡大、の順です。

## 言語の特徴

| 特徴 | 内容 | 詳しくは |
|------|------|----------|
| GC がない | 実行時にトレーシング GC を持ちません。メモリは所有権 (線形・一意)・精密な参照カウント (Perceus)・リージョンで管理します | [book/03](book/03-ownership-and-borrowing.md) |
| 所有権と借用 | `lin` (多くて 1 回使う)・`Unique` (一意な値)・`borrow` (一時的に貸す) で、メモリ安全をコンパイル時に確かめます | [book/03](book/03-ownership-and-borrowing.md) |
| QTT の依存型 | 型が値に依存できます。型と証明の変数は多重度 0 (`erased`) で、実行時には存在しません | [book/04](book/04-dependent-types-and-proofs.md) |
| 実行時の費用のない証明 | 証明・述語・洗練は消去されるので、すべての義務を示したプログラムの生成コードは、証明のない同じプログラムと同じです (Z3 が決められなかった義務 (`W0503`) だけは実行時に検査します) | [book/04](book/04-dependent-types-and-proofs.md) |
| 洗練型と SMT | `refined(x : Int \| x > 0)` や `requires`・`ensures` を、SMT ソルバ Z3 が自動で示します。示せなければ反例を出します | [book/04](book/04-dependent-types-and-proofs.md) |
| 副作用は型に出る | `IO`・能力 (`Cap k`)・効果 (`Eff es a`)・セッション型で、副作用を型で表します | [book/05](book/05-effects-caps-sessions.md) |
| LLVM で速い | LLVM で機械語を作ります。抽象はゼロコストにし、型・所有権・証明から分かる事実を最適化に使うことが目標です | |
| 正格 | CirkaLang は値を先に評価します (Haskell の遅延評価とは違います)。遅延が要る所は `Data.Lazy` で明示します | |
| 純粋 | 副作用のある式は `IO` などの型を持ちます。純粋な関数は副作用を起こせません | |

メモリ安全を壊す操作 (`unsafe` に当たるもの) は、C との境界 (`extern` の宣言と `Foreign` のポインタ操作) にあります。利用者のコードから呼べますが、検査されません ([book/06](book/06-ffi-and-interop.md) §5)。リーク (解放し忘れ) は安全の違反ではありません
(Rust と同じ) が、検出して知らせます ([book/07](book/07-testing-and-debugging.md))。

## 2 つの試作

プロジェクトは、共通の基盤 (共通 Core・MIR・Perceus・LLVM・ランタイム・C との ABI・SMT の連携) の上に、フロントエンドの違う 2 つの試作を
作っています。

| 試作 | コマンド | 拡張子 | 内容 |
|------|----------|--------|------|
| **CirkaLang** | `cirka` | `.cirka` | 最終目標の言語。正格・QTT の依存型・所有権・証明。このガイドの主役です |
| **aCHC** (aofusa's CirkaHaskellCompiler) | `achc` | `.hs` / `.chs` | Haskell の拡張。既存の Haskell を GC なしで動かし、所有権などの拡張を足します |

aCHC と JavaScript・TypeScript の関係は、`.hs` が `.js`、`.chs` が `.ts` に当たります。`.hs` は既存の Haskell の意味を変えず、
`.chs` で所有権の拡張を試します ([achc/01-hs-and-chs.md](achc/01-hs-and-chs.md))。

CirkaLang は v0.1.0 で、表層の構文を **v2** (AI-First 構文) にしました。ブロックは `{ … }` で、文は `;` で区切り、字下げは意味を持ちません。
予約語と記号は意味ごとに分けてあるので、人も AI も読み違えにくくなっています。v0.0.x の構文 (**legacy**) も読めます
([syntax/legacy-vs-v2.md](syntax/legacy-vs-v2.md))。

## 最初のプログラム

次は、フィボナッチ数を求める CirkaLang のプログラムです。`fn` で関数を定義し、`match` で場合分けし、`main` が入口です。

```cirka
module Main;

fn fib(n : Int) -> Int {
  match n {
    0 => 0;
    1 => 1;
    n => fib (n - 1) + fib (n - 2);
  }
}

fn fibNat(x0 : Nat) -> Nat {
  match x0 {
    Z => Z;
    S Z => S Z;
    S (S n) => plus (fibNat (S n)) (fibNat n);
  }
}

fn main() -> IO () do {
  printInt (fib 25);
  printInt (natToInt (fibNat 15));
  mapM_ (\n => printInt (fib n)) (range 0 10)
}
```

```output
75025
610
0
1
1
2
3
5
8
13
21
34
55
```

関数の呼び出しは並置です (`fib (n - 1)`。`fib(n - 1)` ではありません)。`Nat` は `Z` と `S` で書く自然数です。

## このあと

- 環境を作って動かす: [02-quickstart.md](02-quickstart.md)
- 言語を順に学ぶ: [book/01-basics.md](book/01-basics.md)

---

[目次 (README)](README.md) | 次: [02-quickstart.md](02-quickstart.md)
