# BUG-0050: 0〜255 の外の終了コードが成功 (0) などになり、インタプリタとネイティブで違う

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0145 の手順 4〜5 の見直し (指摘 1。探査は docs/artifacts/feat0145/review2/core/c1.core・c1n.core・c1b.core)
- 関連: FEAT-0145, FEAT-0040, ADR-132

## 現象

終了コード (`main : Int#` の結果、`cirka_exit` の引数、捕まらなかった例外のフックの結果) が 0〜255 の外のとき、ネイティブのプログラムは
`_exit` に渡した値の下位 8 ビットで終わり、MIR インタプリタはその値のまま終わる。256 は成功 (0) になる。ランタイムは途中で `i32` に
切り詰めるので、2^32 も 0 になる。

| 終了コード | ネイティブ | インタプリタ | GHC 9.4.7 の `exitWith (ExitFailure n)` |
|---|---|---|---|
| 256 (フックの結果・`main` の結果) | 0 | 256 | 255 |
| -1 (フックの結果) | 255 | -1 | シグナル 1 (SIGHUP) で終わる |
| 2^32 (`cirka_exit`) | 0 | 0 | 255 |

aCHC の `exitWith (ExitFailure n)` は n をそのまま `cirka_exit` に渡すので、`exitWith (ExitFailure 256)` が成功で終わる。GHC 9.4 の
`exitHelper` は 0〜255 をそのまま、-127〜-1 をシグナル -n による終了 (`exitBySignal`: 既定の動作に戻してブロックを外し、自分に送る。
停止・再開のシグナルと、送っても終わらないシグナルは 255)、ほかを 255 にする (docs/artifacts/feat0145/fix3/ghc/ で確かめた)。

## 再現手順

```sh
# フックが 256 を返す Core のプログラム: インタプリタは 256、ネイティブは 0
docs/artifacts/feat0145/review2/all.sh   # log/core.txt の c1・c1n・c1b
```

## 期待される動作

インタプリタとネイティブが一つの規則で終わる: 終了コードは 0〜255 ならそのまま、それ以外は 255。aCHC の `exitWith` は GHC 9.4 の
`exitHelper` と同じく、-127〜-1 ではシグナルで終わる。

## 原因

- ランタイムの `finish` が終了コードを `i32` で受け取り、`_exit` にそのまま渡していた (`cirka_exit`・`main` の結果・`report` の結果を
  `as i32` で切り詰める)。インタプリタの `RunResult::exit_code` は値そのもの。共通の規則が 05-runtime.md になかった。
- aCHC の `System.Exit.exitWith` は `ExitFailure n` の n を確かめずに `primExit n` を呼んでいた。

## 修正

- [x] 回帰テストを追加
  - `tests/core/run` の exit_code_256 (`cirka_exit 256`)・exit_code_wide (`cirka_exit 4294967296`)・main_code_256 (`main` の結果 256)・
    exit_signal (`cirka_exit_signal 1`: SIGHUP、出力はフラッシュされる)・exit_signal_stop (`cirka_exit_signal 20`: 停止のシグナルは 255):
    インタプリタとネイティブが同じ終了コード。tests/driver.rs の `both_clis_agree_on_core_input` で、両 CLI の `run` も同じ終了コード
    (シグナルによる終了は 128 + シグナル番号)。
  - `tests/core/hook` の hook_code_256 (中止の様式でフックが 256 を返す)・hook_code_negative (アンワインドの様式で -1): 255。
  - `tests/achc/diff` の exit_code_256 (`exitWith (ExitFailure 256)`: 255)・exit_signal (`ExitFailure (-1)`: SIGHUP で終わり、
    ハーネスは 128 + 1)・exit_signal_stop (`ExitFailure (-20)`: 255)。GHC 9.4.7 と一致。
  - ランタイムの単体テスト (終了コードの規則とシグナルの表)、インタプリタの単体テスト (同じ表)、ハーネスの自己テスト (シグナルによる
    終了は 128 + シグナル番号)、`cirka-driver` の単体テスト (`run` が渡す終了コード)。Core の実行テスト (`core_run`) はインタプリタの
    終了コードも `.exitcode` と比べる (前はネイティブとの一致だけ。`main` の結果 3 で終わる data_misc に `.exitcode` を足した)。
- [x] 修正: ランタイムは終了コードを `i64` のまま `finish` まで運び、`exit_status` (0〜255 はそのまま、ほかは 255) で終える。新しい
  `cirka_exit_signal(sig)` は終了の後始末の後、既定の動作でプロセスが終わるシグナルなら既定の動作に戻してブロックを外して自分に送り、
  そうでなければ 255 で終わる。インタプリタは同じ規則 (シグナルの終了は 128 + シグナル番号)、テストのハーネスはシグナルによる終了を
  128 + シグナル番号で表す。CLI の `run` (`achc`・`cirka`・`cirka-mir`) も、シグナルで終わったプログラムの終了コードを 128 + シグナル番号に
  する (前は `achc run`・`cirka run` が 134、`cirka-mir run` が 1)。aCHC の `exitWith (ExitFailure n)` は -127〜-1 で
  `cirka_exit_signal (-n)` (`Cirka.Prim.primExitSignal`)。05-runtime.md §2・§6.5・§7、01-architecture.md §5、06-ir.md §2.4、
  09-libraries.md §1.2、14-achc-advanced.md §2.2、02-language-extensions.md §10、10-testing.md §1、ADR-137。

## メモ

- CirkaLang の `exit` (`Std.Process.exitWith`) も同じ規則になる: v0.0.7 までは 0〜255 の外のコードは下位 8 ビット (256 は成功) だった。
  シグナルによる終了は CirkaLang の `exit` には入れない (負のコードは 255)。v0.1.0 の設計で終了コードの型を決めるとき (FEAT-0300) に
  見直す。
- FEAT-0145 の手順 8 (例外としての `ExitCode`) では、フックが `ExitFailure n` の n を返すので、-127〜-1 のときはフックの中で
  `primExitSignal` を呼んで終える (フックの結果ではシグナルを表さない。05-runtime.md §6.5 の結果の規則は終了コードだけ)。
- テストのハーネス (`cirka_testkit::run_with_stdin`) は、シグナルで終わったプロセスの終了コードを前はどのシグナルでも 137 にしていた。
  137 に頼るテストはなかった。互換計測のハーネス (tests/achc_compat.rs) は自分の対応 (どのシグナルも 137) のままにした (分類だけに使う)。
