# BUG-0049: newtype の導出したインスタンス (GND) が表現型のスーパークラスの辞書を使う

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0145 の手順 4〜5 の見直し (指摘 2。探査は docs/artifacts/feat0145/review2/hs/h6x.hs・h6y.hs・h6p.hs)
- 関連: FEAT-0118, FEAT-0145, ADR-036, ADR-133

## 現象

GeneralizedNewtypeDeriving (GND) で導出した newtype のインスタンスは、表現型のインスタンスの辞書全体を `cast` したもので、
スーパークラスの辞書も表現型のものになる。GHC の GND はメソッドだけを表現型から写し、スーパークラスは newtype 自身の
インスタンスを使う。基本ライブラリでは `Exception` (`class Show e => Exception e`、FEAT-0145) が `Show` をスーパークラスに持つ最初の
クラスなので、`newtype Outer = Outer Inner deriving (Show, Exception)` の値を `Exception` の文脈で `show` すると、`Outer` の `Show` で
なく `Inner` の `Show` で表示する。

```haskell
data Inner = Inner Int deriving Show
instance Exception Inner
newtype Outer = Outer Inner deriving (Show, Exception)

describe :: Exception e => e -> String
describe e = show e ++ " / " ++ displayException e

main = putStrLn (describe (Outer (Inner 1)))
```

| | 出力 |
|---|---|
| GHC 9.4.7 (`-O2`) | `Outer (Inner 1) / Inner 1` |
| aCHC (`-O0`・`-O2`) | `Inner 1 / Inner 1` |

あわせて、スーパークラスの辞書を解くとき GND のインスタンスはまだ登録されていない。書いたインスタンスのスーパークラスが GND で導出した
インスタンスだと (`newtype N = N Int deriving (Show, Eq, Ord, Num)` と `instance Real N`)、GHC は受け付けるが aCHC は E0608
(`no instance for Num N arising from the superclasses of an instance declaration`) で拒む (docs/artifacts/feat0145/fix2/gnd/order.hs)。

## 再現手順

```sh
achc build -O0 -o h6x docs/artifacts/feat0145/review2/hs/h6x.hs && ./h6x   # Inner 1 / Inner 1 (GHC は Outer (Inner 1) / Inner 1)
```

## 期待される動作

GHC と同じく、導出したインスタンスの各メソッドは表現型のインスタンスのメソッドを表現を変えずに写したもので、各スーパークラスは
newtype 自身のインスタンス (書いたもの・導出したもの・GND で導出したもの)。newtype にスーパークラスのインスタンスがなければ、
`deriving` の句で E0608。書いたインスタンスのスーパークラスに GND のインスタンスを使える。

## 原因

- `Tc::declare_newtype_instances` (crates/achc-typeck/src/classes.rs) が、表現型の辞書を `tast::Expr::Coerce` で newtype の辞書の型に
  するだけだった (ADR-036 で選んだ形。メソッドごとに作る案はコードが増えるとして採らなかった)。辞書のフィールドはスーパークラスの
  辞書から始まるので、それも表現型のものになる。
- 型検査器の入口 (crates/achc-typeck/src/lib.rs) が、書いたインスタンスと標準の導出のインスタンスを登録して辞書を作った後で GND の
  インスタンスを登録していた。

## 修正

- [x] 回帰テストを追加
  - `tests/achc/diff/exc_newtype_show.hs`: 見直しの h6x の形 (`Exception` の文脈の `show` は `Outer` の `Show`、`displayException` は
    `Inner` のもの) と、型引数を持つ newtype の導出 (h6p の形。E0625 は書いたインスタンスだけ)。
  - `tests/achc/diff/newtype_deriving_super.hs`: `Exception` でないクラス (`class Show a => Pretty a`) の導出で、スーパークラスが
    導出・手書き・幽霊型の引数を持つ導出 (文脈 `Show t`) のどれでも newtype のもの。後に書いたクラスに頼るスーパークラス
    (`deriving (Fractional, Num)`)、GND のインスタンスをスーパークラスにする手書きのインスタンス (`instance Real N`)、
    高階の種のクラス (`Functor`・`Applicative`・`Monad` を型変数の上で)。
  - `tests/achc/fail/compile/gnd_superclass.hs`: newtype にスーパークラスのインスタンスがなければ `deriving` の句で E0608。
- [x] 修正: GND の辞書は GHC と同じく、表現型の辞書を 1 度束縛し、各メソッドをその選択子の結果の `cast`、各スーパークラスを newtype の
  頭部で解いた辞書にする。文脈は表現型の制約の頭部正規形に、スーパークラスが newtype の頭部で要る制約 (与えられた文脈から
  スーパークラスで導けないもの) を足す (GHC の導出の文脈の推論と同じ。不動点)。インスタンスはすべて (書いたもの・標準の導出・GND)
  登録してから辞書を作る。ADR-136 (ADR-036 の GND の部分を改める)、03-type-system.md §7.2。

## メモ

- `Exception` の型の鍵 (ADR-133) もメソッドなので、GND の `Exception` のインスタンスは表現型の鍵を共有する。表現型での
  `fromException` も合い (GHC の GND と同じ)、E0625 は書いたインスタンスにだけ適用する (14-achc-advanced.md §2.2)。
- GHC の役割 (role) の検査はない (前からの制限)。メソッドの `cast` は newtype が Core で消去されるので健全だが、型族 (FEAT-0141) を
  入れるとき、メソッドの型がクラス変数を型族に渡すクラスの GND を拒む必要がある (FEAT-0141 のメモ)。
- 互換計測 (`CIRKA_COMPAT_FILTER` で `ghc/deriving/`・T5751・tcrun031) の分類は基準と同じ (deriving の 18 本が pass。docs/artifacts/feat0145/fix3/gnd/、git 管理外)。
  GND を使う drvrun019 は `deriving Eq` (標準の導出で、文脈 `Eq (m a)` を推論しない) で前と同じく type。その GND の部分
  (`Wrap m a` の `Functor`・`Applicative`・`Monad`) は差分テストの newtype_deriving_super にある。T10598_bug・T10598_run は
  `DeriveAnyClass`、T5751 は `OverlappingInstances`、tcrun031 は構文で止まる (前と同じ)。
