# FEAT-0145: Control.Exception と例外の経路の Release (aCHC)

- 状態: in-progress
- トラック: aCHC
- マイルストーン: H5 高度な型システム (CirkaLang v0.0.4 の後)
- 優先度: P1
- 依存: FEAT-0040, FEAT-0140
- 設計: [14-achc-advanced.md](../../design/14-achc-advanced.md) §2.2, [06-ir.md](../../design/06-ir.md) §1.8, [05-runtime.md](../../design/05-runtime.md) §6.5, [03-type-system.md](../../design/03-type-system.md) §3.1・§8, [09-libraries.md](../../design/09-libraries.md) §1.2, [02-language-extensions.md](../../design/02-language-extensions.md) §10, ADR-131〜135

## 概要

FEAT-0040 の `raise`/`catch` の上に、GHC 互換の `Control.Exception` (`catch`・`handle`・`try`・`throw`・`throwIO`・`evaluate`・`bracket`・
`finally`・`onException`) と `System.IO.Error` を作る。`error`・パターンの失敗・`ioError`・`exitWith` を捕まえられる例外にし、
捕まらない例外の表示 (GHC の書式) をライブラリの最上位の処理で行う。`.chs` の `Release`/`Drop` を例外の経路でも実行し、
W0305 (例外の経路で漏れうる線形の値) を実装する。`SomeException` は存在型 (FEAT-0140) で GHC と同じ形にする。

## 作業内容

手順ごとに 1 コミット (テスト付き、`scripts/ci.sh` が通る)。

- [x] 1. 設計: ADR-131〜135 と 14 §2.2・06 §1.8・05 §6.5・03 §3.1/§8・02・09・11 の更新、残りのチケット FEAT-0147〜0149
- [x] 2. Core の `raise_io`・`cleanup` と `opt::resolve_cleanups` (06 §1.8)。テスト: `tests/core/run` の raise_io・cleanup_abort・
      cleanup_unwind・cleanup_uncaught、`tests/core/fail` の cleanup_linear・exception_prim_types、Lint と opt の単体テスト
- [ ] 3. 効果の境 (`ww::Effects`、ADR-134)。テスト: effect_order.core と ww の単体テスト。ベンチの LLVM IR の前後の差分は
      docs/artifacts/feat0145/ (git 管理外)
- [ ] 4. 捕まらなかった例外のフック (Core と MIR の欄・DCE・コード生成・ランタイム・インタプリタ・`cirka_report_error`・
      `cirka_exception_is_message`。05 §6.5)。テスト: `.core` にフックを立てて両方で走らせる Rust のテスト、コード生成の assert、
      ランタイムの単体テスト (フックの有無・再入)
- [ ] 5. 例外の型の鍵 (`cirkaExceptionType`、E0625) と `Cirka.Base` の例外の中心、脱糖器の `$uncaught`。テスト: exc_throw・
      exc_uncaught_custom・exception_param (E0625)
- [ ] 6. `Control.Exception` (ランタイムのメッセージの表、`alloca` などの後始末)。テスト: exc_catch・exc_bracket・exc_evaluate・
      exc_runtime_texts
- [ ] 7. `IOException` と `System.IO.Error` (記述子の関数の上のファイル・`Foreign.C.Error`・`ioError`/`fail` の `throwIO`・`do` の束縛の
      失敗の文言と位置・`Handle` の移動)。テスト: exc_io_error・exc_uncaught_user・exc_precise_throw、h2/file_error は変わらない
- [ ] 8. 例外としての `ExitCode` (`exitWith (ExitFailure 0)` は GHC 9.4 の文言) とフックの `ExitCode`。テスト: exc_exit、h2/exit・
      diff/exit_failure・diff/exit_success_when は変わらない
- [ ] 9. `do` の残りの全体を包む例外に対して安全な `Release` (`Unsafe.Ownership`、`Scope::DoRest`)。テスト: raii_exception (範囲)・
      raii_abort、h3/raii は変わらない
- [ ] 10. 後で消費する値の守りと W0305。テスト: raii_exception (守り)・raii_exception_uncaught・w0305・水準ごとのテスト
- [ ] 11. IO の正確な例外・ゼロコストの確認・互換の計測。テスト: exc_precise_io、zerocost/io_after_effect の組、baseline.tsv
- [ ] 12. 費用の計測 (bench-report.md とこのチケットの数値)、完了の処理

## 受け入れ条件

- [ ] `catch`・`bracket`・`finally`・`try`・`evaluate`・`throwIO` の実行テストと GHC との差分テスト
- [ ] `.chs` の `Release` が例外の経路で実行されることを出力で確認、例外の経路でもリーク 0
- [ ] W0305 の診断テスト
- [ ] 互換の計測を更新 (`Control.Exception` を使うプログラム)
- [ ] `catch` を使わないプログラムは中止の様式のままで、今ある実行テストの標準エラー出力・終了コードが変わらない
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 互換の集まりでは 10 ファイルが `Control.Exception` を使う (`jules_xref2` は `IOException` と `catch` だけが足りない)。
- 設計の前に GHC 9.4.7 で確かめた挙動 (探査は docs/artifacts/feat0145/ghc/、git 管理外):
  - 最上位の処理は `showsPrec 0 e ""` を表示する (`displayException` ではない)。表示に使う `show` が投げた例外も、もう一度
    最上位の処理で表示する。
  - `exitWith (ExitFailure 0)` は `exitWith: invalid argument (ExitFailure 0)` を表示して終了コード 1 (今の aCHC の
    `Control.Exception.Base.` の接頭辞はない)。
  - `show (e :: ErrorCall)` は `CallStack` の行を含む (aCHC は含まない: FEAT-0149)。
  - `do` の束縛のパターンの失敗は `user error (Pattern match failure in 'do' block at pat.hs:10:3-8)` (今の aCHC は
    `do expression` で位置がない)。
  - レコードの選択子の失敗は `RecSelError` (`No match in record selector fa`)、欠けたフィールドは `RecConError`
    (`<位置>: Missing field in record construction fa` と末尾の改行)、更新の失敗は `PatternMatchFail`
    (`<位置>: Non-exhaustive patterns in record update` と改行)。遅延パターンと `case` の失敗も `PatternMatchFail` (末尾に改行)。
    `1 % 0` は `ArithException` (`Ratio has zero denominator`)、`div` の 0 は `divide by zero`、`head []` は base の呼び出し履歴を含む。
- コードで確かめたこと:
  - MIR インタプリタは `cirka_fs_open`・`cirka_fd_read`・`cirka_fd_write`・`cirka_fd_close`・`cirka_errno`・`cirka_strerror` を実装している。
    `cirka_strerror(2)` は `No such file or directory` で、h2/file_error の今の文言と同じ。`cirka_errno` は C の `errno` を読む。
  - prims.core は `cirka_errno`・`cirka_strerror` を宣言済みで、記述子の関数は宣言していない。`cirka_mutvar_read` などの `IORef` の操作も
    外部関数 (効果の境で効果にしない一覧に入れる)。
  - `prim$exit` を使うのは `System.Exit` の `exitWith` だけ。
  - `Cirka.Ownership` の `instance Drop (Unique a)` はメモリを返すだけで、ライブラリにある唯一の `Drop`。aCHC の Core の束縛はすべて ω
    なので、守りの `h` が線形の値を捕捉しても Core Lint は通る。
  - 型検査器は `error` の呼び出し位置の書き換えからライブラリのモジュールを除くので、`Cirka.Base` の `error "Ratio has zero denominator"` は
    表の文言そのものになる。
  - aCHC と CirkaLang はまだ `raise`・`catch` を使っていない (今フックが付くプログラムはない)。
  - `Int` の `div minBound (-1)` はコード生成が折り返した `minBound` を返す (GHC は `Overflow`。FEAT-0147)。
- 手順 2 で確かめたこと:
  - `resolve_cleanups` はパイプラインのほか `opt::optimize` も最初に呼ぶ (正格性解析が `cleanup` からできた `catch` を見るため。
    パイプラインの後では何もしない)。Core を最適化せずに MIR にするテストの道 (tests/core.rs、tests/achc.rs の `achc_mir`、
    achc-desugar の単体テストの `run`、`cirka-mir` コマンドの `.core`) も呼ぶ。
  - 中止の様式の書き換えは `let! w' = w in act w'` (`act` の引数は ω なので、線形のトークンでも Lint を通る)。
  - `raise_io.core` は、`raise_io` を解析で底にすると最適化した出力が変わる (`x` の 5 が 7 より先に出る) ことを確かめた。
    worker/wrapper が引数の箱を外すのは正格なフィールドの箱 (`I# !Int#`、`ww::box_of`) だけなので、正格性の誤りを出力で
    確かめるテスト (手順 3 の effect_order.core など) はそう宣言する。
- 危険と未確定の点:
  - R1: 効果の境で IO の多いプログラム (cli-grep など) が遅くなりうる。`evaluated_params` と投機的な評価が抑えるはず。2 % を超えて遅く
    なったベンチは原因とともに記録し、呼ぶ関数の効果の前の正格性を使う改良を別のチケットにする。CirkaLang のベンチも測る。
    `IO` なしで宣言した C の関数も効果として扱うので、純粋な FFI の呼び出しを回すループの正格性を失いうる (今のベンチにはない)。
  - R2: E0625 は GHC が受け付ける型引数付きの例外を拒む (まれ。FEAT-0149)。
  - R3: 中止の様式ではフックが投げた位置の深いスタックで走るので、スタックの限界の近くで投げるとフックの中であふれうる。
  - R4: 中止の様式で深い所から投げた `ExitSuccess` は、今の `cirka_exit` と同じ生存集合を残さなければならない (diff/exit_success_when の
    リークの検査)。フックの確保は返る前に解放されていること。
  - R5: 守りの `catch` の `h` は例外の経路でだけ作るので、正常な経路の参照の数は変わらないはず。可変の借用のループの形で確かめる。
  - R6: メッセージの表は文言で型を決める (利用者の `errorWithoutStackTrace "divide by zero"` は `DivideByZero`。02 §10)。
  - R7: `cirkaCast` の型推論が、スコープ付きの型変数なしで代理の型を `Maybe e` に結び付けられるか (型検査を通して確かめる)。
  - R8: E0625 の失敗テストは `tests/achc/typeck/lib` の小さなライブラリに隠れたメソッドを持つ `Exception` を置けなければ、実行の失敗テストにする。
  - 互換の見込み (手順 11 で確かめる): `jules_xref2` が pass になる。T20291・StrictPats は `TypeApplications` (`try @…`)、T10284 は遅延した
    型エラーが要る。arith011・numrun013・T18499 は分類が変わる (Overflow は FEAT-0147)。
