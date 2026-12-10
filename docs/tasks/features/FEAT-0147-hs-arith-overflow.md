# FEAT-0147: `Int` の除算と負の量のシフトを `ArithException` の `Overflow` にする

- 状態: done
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

- [x] `div`・`quot` (と `divMod`・`quotRem` の第 1 成分。GHC と同じく組の第 2 成分は 0 のまま評価できる) の `minBound` と `-1` を
      `Overflow` にする。0 での除算と同じくランタイムのメッセージ (`arithmetic overflow`) で投げ、メッセージの表 (14 §2.2、ADR-131) に
      `Overflow` の行を足す。メッセージにするので、`raise` が生きずフックも付かない (`catch` のないプログラムの費用は比較 1 組だけ)
- [x] 検査を置く所を決める (`prims.core` の `prim$int_quot` などの 0 の検査の隣か、`Cirka.Base`・`Data.Int` のインスタンス)。
      除数が定数なら畳まれることを確かめる
- [x] `Int`・`Word` (と `Int8`〜`Word64`) の負の量のシフトを `Overflow` にする (GHC 9 の `shiftL`/`shiftR`。`shift` は負なら逆向き)。
      `Integer` の `Bits` はまだない (09-libraries.md)
- [x] 互換の計測: numrun013 が pass になる。T18499 は `Numeric.Natural`・`GHC.Exception.Type` がなければ module のまま (分類を記録する)

## 受け入れ条件

- [x] GHC との差分テスト (除算・シフトの `Overflow` を捕まえる・捕まらなければ `arithmetic overflow` で終了コード 1)
- [x] 除算を回すベンチの命令数が変わらない (または差を記録する)
- [x] テストを追加し `scripts/ci.sh` が通る

## メモ

- FEAT-0145 の設計の中で切り出した。今のコード生成は MIR の `quot`・`rem` で `-1` を特別に扱い (`sdiv` の前の `select`)、CirkaLang の
  意味 (折り返し) を保つ。aCHC の検査はその前の Core に置く。
- 検査はインスタンスに置いた (`prims.core` の `prim$int_quot` は `Integer`・`Word` の実装と `cirkaMulOverflows` も使い、そこでは
  -1 が溢れないので)。`Cirka.Base` の `cirkaQuotIn lo`・`cirkaDivIn lo` が、除数が -1 なら被除数が最小値 `lo` かを見て
  `cirkaOverflow ()` (`errorWithoutStackTrace "arithmetic overflow"`) を、そうでなければ符号を反転した値を返す。`Int` は
  `lo = minBound`、`Int8`〜`Int32` (`Int` に符号拡張して持つ) は型の最小値で同じ関数を使い (`scripts/gen-foreign-types.py`)、
  `Int64` と C の型は委譲で `Int` の検査を受ける。`rem`・`mod` は MIR の -1 の扱いで 0 のまま。
- 64 ビット未満の型の除算の結果は型の範囲に収まるので、`cirkaToInt8` などで切り詰めない (最小値と -1 は上の検査で除く)。
  符号なしの型は被演算子が非負なので、`div`・`mod` は `primIntQuot`・`primIntRem` そのもの (-1 の検査も符号の調整も要らない)。
- シフト: `Int`・`Word`・`Integer` の `shiftL`・`shiftR` が負の量で `Overflow`。`bit` は `shiftL 1 i` (GHC の `bitDefault`)、
  `testBit` は負の添字で `Overflow` (GHC の `testBitDefault` は `bit` を通る)。大きさのある型は `Int`・`Word` に委譲するので同じ。
  `unsafeShiftL`・`unsafeShiftR` は `Int`・`Word` で検査しない。`Integer` の `testBit` は負の添字なら符号 (GHC の
  `integerTestBit` は添字を `Word` にするので、範囲の外の符号の桁を見る)。`shift` は負なら逆向き (溢れない)。
- 定数の除数は Core の最適化で -1 の検査が畳まれる (``x `quot` 7`` の LLVM IR には MIR の `sdiv` の前の検査だけが残る)。
- 除数が実行時に決まる `div` が遅くなった (CI の段階 C、`docs/artifacts/feat0147/divloop.hs`: 命令数 88,348,739 → 144,838,617、
  時間 9.46 s → 10.99 s)。`Int` の `div` の worker が大きくなり呼び出し元にインライン化されず、結果を箱で返した (除算ごとに確保)。
  原因は 2 つ: (1) `cirkaDivInt` の `div` の 0 の検査 (`prim$int_rem`) の分岐に、case-of-case が外側の `case` の写しを
  `case (panic …) of …` として残し、死んだ写しが関数の大きさに数えられた。Core の単純化に case-of-panic を加えた (06-ir.md §1.3)。
  (2) `cirkaOverflow` (と `cirkaDivZero`) は CAF で、最適化から失敗することが見えず、検査の分岐が `Int` の値を返す形に
  なった。`() -> a` の関数にして、使う所で panic にインライン化する。修正後、ホストで 3 千万回の `divloop` は FEAT-0147 の前
  2.85〜2.98 s・FEAT-0147 4.56〜4.73 s・修正後 2.77〜2.87 s (3 回ずつ)。
- ベンチ: aCHC の 10 本 (`plain.hs` 5 本・`own.chs` 5 本。array-sort の `plain.hs` は `Data.Array.Unboxed` がなく作れない) を
  前後のライブラリで作った -O2 の LLVM IR はバイト単位で同じ (除数がどれも定数か、使わない)。命令数は変わらない。
- 互換の計測 (`scripts/compat.sh`、GHC の testsuite の 321 本、2026-12-09、FEAT-0147 のコードをすべて含む main): 基準
  (`tests/achc/compat/baseline.tsv`) からの変化は numrun013 の output → pass の 1 本だけ。T18499 は module のまま
  (`GHC.Exception.Type` がなく、`Numeric.Natural` の `Natural` も未実装: 09-libraries.md)。どちらもこのチケットの範囲外。
- 完了の確認: 除数が実行時に決まる除算 (divloop) は差を上に記録した (修正前の命令数と、修正後の時間が FEAT-0147 の前と
  同じ水準であること)。aCHC の 10 本のベンチの -O2 の LLVM IR は前後でバイト単位で同じなので、命令数は変わらない。
  `scripts/ci.sh` は Docker で通過した (FEAT-0147 のコードを含む 450da00、BUG-0070 の完了時の全体の CI)。
