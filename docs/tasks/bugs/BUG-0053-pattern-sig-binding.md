# BUG-0053: パターンの型注釈が、存在型・GADT の照合の外では型変数を束縛しない

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0143 の互換性の調査 (GHC のテストスイートの `programs/thurston-modular-arith` が使う)
- 関連: FEAT-0118, FEAT-0140, BUG-0052

## 現象

GHC は `ScopedTypeVariables` のもとで、関数の節・λ・`case` の選択肢・`do` の束縛のパターンの型注釈が、スコープにない
型変数を束縛する (その型に名前を付け、節の中で使える)。aCHC は存在型・GADT の構築子を含む照合 (FEAT-0140) でしかこれを
せず、ほかの型注釈の変数は汎化されて、本体の同じ名前とつながらない。

```haskell
{-# LANGUAGE ScopedTypeVariables #-}
describe :: Named a => a -> String
describe x = case x of (_ :: t) -> name (undefined :: t)
```

```
error[E0609]: ambiguous type variable in the constraint `Named t4611`
```

## 再現手順

上の形のプログラム (`tests/achc/diff/pattern_sig_scope.hs`) を `achc check` する。

## 期待される動作

GHC と同じく、型注釈の型変数が束縛され、節 (`do` では残りの文) の中で有効になる。

## 原因

型変数を束縛するのは、照合が存在型・GADT の構築子を含むときに開く分岐のスコープ (`PatPlace::Branch`) の中だけだった。
ほかの節ではパターンの型注釈を型シグネチャとして読み、スコープにない変数を汎化していた。

## 修正

- [x] 回帰テストを追加 (`tests/achc/diff/pattern_sig_scope.hs`: `case`・関数の節・λ・`do`・内包の生成器、リストの型に束縛する変数)
- [x] 修正

## メモ

- 分岐のスコープ (`branch`) を開かない節でも、パターンを調べる間はパターンの型注釈がスコープにない型変数を新しいメタ変数に
  束縛し (`pat_binds_tyvars`)、節の終わりでスコープから外す。右辺に入るとき (`begin_rhs`) に止めるので、右辺のパターン束縛
  (`let`・`where`) の型注釈は束縛しない (GHC と同じ)。
- GHC は拡張がなければパターンの型注釈そのものを拒むので、拡張の有無で区別しない (GHC が受け付けるプログラムでは同じ意味)。
