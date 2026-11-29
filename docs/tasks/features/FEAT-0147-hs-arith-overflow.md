# FEAT-0147: `Int` の除算と負の量のシフトを `ArithException` の `Overflow` にする

- 状態: todo
- トラック: aCHC
- マイルストーン: H5 高度な型システム (CirkaLang v0.0.4 の後)
- 優先度: P3
- 依存: FEAT-0145
- 設計: [14-achc-advanced.md](../../design/14-achc-advanced.md) §2.2, [02-language-extensions.md](../../design/02-language-extensions.md) §10

## 概要

GHC は `Int` と `Int8`〜`Int64` の `div`・`quot` で、被除数が `minBound`・除数が `-1` のとき `ArithException` の `Overflow`
(`arithmetic overflow`) を投げる (`rem`・`mod` は 0)。GHC 9 は負の量のシフト (`shiftL`・`shiftR`) も `Overflow` にする。
aCHC は前者で折り返した `minBound` を返し (コード生成が x86-64 の `idiv` の例外を避ける)、後者で量の下位 6 ビットだけを使う。
互換の集まりの numrun013 (除算) と T18499 (シフト) がこれを使う。FEAT-0145 で `ArithException` を捕まえられるようになったので、
GHC と同じ例外にする。

## 作業内容

- [ ] `div`・`quot` (と `divMod`・`quotRem` の第 1 成分。GHC と同じく組の第 2 成分は 0 のまま評価できる) の `minBound` と `-1` を
      `Overflow` にする。0 での除算と同じくランタイムのメッセージ (`arithmetic overflow`) で投げ、メッセージの表 (14 §2.2、ADR-131) に
      `Overflow` の行を足す。メッセージにするので、`raise` が生きずフックも付かない (`catch` のないプログラムの費用は比較 1 組だけ)
- [ ] 検査を置く所を決める (`prims.core` の `prim$int_quot` などの 0 の検査の隣か、`Cirka.Base`・`Data.Int` のインスタンス)。
      除数が定数なら畳まれることを確かめる
- [ ] `Int`・`Word` (と `Int8`〜`Word64`) の負の量のシフトを `Overflow` にする (GHC 9 の `shiftL`/`shiftR`。`shift` は負なら逆向き)。
      `Integer` の `Bits` はまだない (09-libraries.md)
- [ ] 互換の計測: numrun013 が pass になる。T18499 は `Numeric.Natural`・`GHC.Exception.Type` がなければ module のまま (分類を記録する)

## 受け入れ条件

- [ ] GHC との差分テスト (除算・シフトの `Overflow` を捕まえる・捕まらなければ `arithmetic overflow` で終了コード 1)
- [ ] 除算を回すベンチの命令数が変わらない (または差を記録する)
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- FEAT-0145 の設計の中で切り出した。今のコード生成は MIR の `quot`・`rem` で `-1` を特別に扱い (`sdiv` の前の `select`)、CirkaLang の
  意味 (折り返し) を保つ。aCHC の検査はその前の Core に置く。
