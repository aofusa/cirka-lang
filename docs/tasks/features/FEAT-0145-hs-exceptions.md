# FEAT-0145: Control.Exception と例外の経路の Release (aCHC)

- 状態: done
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
- [x] 3. 効果の境 (`ww::Effects`、ADR-134)。テスト: effect_order.core と ww の単体テスト。ベンチの LLVM IR の前後の差分は
      docs/artifacts/feat0145/ (git 管理外)
  - [x] 手順 1〜3 の見直しの修正: `catch` のあるプログラムでは、プログラムの中のメモリへの書き込みを効果にする。テスト:
        effect_order_write.core と ww の単体テスト (外部関数の種類の形を含む)
- [x] 4. 捕まらなかった例外のフック (Core と MIR の欄・DCE・コード生成・ランタイム・インタプリタ・`cirka_report_error`・
      `cirka_exception_is_message`。05 §6.5)。テスト: `.core` にフックを立てて両方で走らせる Rust のテスト、コード生成の assert、
      ランタイムの単体テスト (フックの有無・再入)
  - テスト: `tests/core/hook` の 6 つ (中止とアンワインドの様式・メッセージ・入れ子・終了コード 0) を最適化の前後でインタプリタと
    ネイティブで走らせる `core_uncaught_hook` と R4 の `uncaught_hook_leaves_what_exit_leaves` (tests/core.rs)、コード生成の
    `uncaught_hook_entry_and_registration`、ランタイムの `report_with_and_without_a_hook` と R3 の
    `the_hook_gets_a_new_stack_deep_in_one`、Core の DCE と Lint の単体テスト、MIR の検証器 (M0103) とインタプリタの
    `uncaught_hook_is_verified_and_called`
- [x] 5. 例外の型の鍵 (`cirkaExceptionType`、E0625) と `Cirka.Base` の例外の中心、脱糖器の `$uncaught`。テスト: exc_throw・
      exc_uncaught_custom・exception_param (E0625)
  - テスト: GHC 9.4.7 との差分テスト `tests/achc/diff` の exc_throw (純粋なコードの `throw` は値が要るところで投げる) と
    exc_uncaught_custom (`show` と `displayException` の違う型を `throwIO`。表示は `showsPrec 0`)、`tests/achc/typeck` の
    fail/exception_param (E0625 を 2 つと、鍵を定義した E0201) と ok/exception_key (型検査器が入れた鍵の中身)、
    `tests/achc/fail/compile` の exception_key (本物の基本ライブラリで、`Control.Exception` が出さない鍵の定義も E0201、E0625)、
    tests/achc.rs の `achc_uncaught_hook_only_when_raising` (フックは値を投げるプログラムにだけ残る)、achc-desugar の単体テスト
    `exception_primitives` (`catch`・`cleanup`・`evaluate`・メッセージの見分けを最適化の前後でリーク 0) と
    `file_descriptor_primitives` (記述子の関数)。tests/achc.rs の実行テストは、`.stderr` があればネイティブ (release) の
    標準エラーも比べる (フックの表示をネイティブでも確かめる)
  - [x] 手順 4〜5 の見直しの修正
    - [x] フックの引数はサンクでありうる (評価済みとしない)。テスト: `tests/core/hook` の thunk (中止の様式)・thunk_unwind
          (アンワインドの様式)、差分テストの exc_uncaught_lazy・exc_uncaught_newtype (-O0 と -O2)、Core の単体テスト
          `the_hook_parameter_is_never_taken_as_evaluated`
    - [x] newtype が導出 (GND) した `Exception` のスーパークラスの `Show` が表現型のものだった (BUG-0049): GND の辞書を GHC と同じく
          メソッドごとのキャストにし、スーパークラスは newtype 自身のインスタンスにした。テスト: 差分テストの exc_newtype_show
          (見直しの h6x・h6p の形)・newtype_deriving_super (`Exception` でないクラス)、fail/compile の gnd_superclass (E0608)
    - [x] 0〜255 の外の終了コード (BUG-0050): ランタイムとインタプリタが一つの規則 (0〜255 はそのまま、ほかは 255。05 §7) で終わり、
          aCHC の `exitWith` は GHC 9.4 と同じく -127〜-1 でシグナルで終わる (`cirka_exit_signal`)。CLI の `run` はシグナルによる終了を
          128 + シグナル番号で返す。テスト: `tests/core/run` の exit_code_256・exit_code_wide・main_code_256・exit_signal・
          exit_signal_stop (両 CLI の `run` でも)、`tests/core/hook` の hook_code_256・hook_code_negative、差分テストの exit_code_256・
          exit_signal・exit_signal_stop、ランタイム・インタプリタ・ハーネス・`cirka-driver` の単体テスト
    - [x] フックにスレッドと C からのコールバックの中から届く経路のテスト: `tests/core/hook` の callback_abort・callback_unwind
          (qsort の比較のコールバックで投げる。中止の様式と、`cirka_uncaught_exit` を通るアンワインドの様式)・thread_abort・
          thread_unwind (`cirka_thread_spawn` のスレッドで投げる。`cirka_call_1` の入口)、差分テストの exc_callback (qsort の比較から
          利用者の例外を `throwIO`。-O0 と -O2)。`core_uncaught_hook` は `; skip-backend: interp` のテストをネイティブだけで確かめ、
          aCHC の実行テストは `skip-backend: interp` のテストでも `.stderr` をネイティブの出力と比べる
- [x] 6. `Control.Exception` (ランタイムのメッセージの表、`alloca` などの後始末)。テスト: exc_catch・exc_bracket・exc_evaluate・
      exc_runtime_texts・h5/exc_alloca
- [x] 7. `IOException` と `System.IO.Error` (記述子の関数の上のファイル・`Foreign.C.Error`・`ioError`/`fail` の `throwIO`・`do` の束縛の
      失敗の文言と位置・`Handle` の移動)。テスト: exc_io_error・exc_uncaught_user・exc_precise_throw・exc_errno・exc_uncaught_eof、
      h2/file_error は変わらない
- [x] 8. 例外としての `ExitCode` (`exitWith (ExitFailure 0)` は GHC 9.4 の文言) とフックの `ExitCode`。テスト: exc_exit、h2/exit・
      diff/exit_failure・diff/exit_success_when は変わらない
- [x] 9. `do` の残りの全体を包む例外に対して安全な `Release` (`Unsafe.Ownership`、`Scope::DoRest`)。テスト: raii_exception (範囲)・
      raii_abort、h3/raii は変わらない
- [x] 10. 後で消費する値の守りと W0305。テスト: raii_exception (守り)・raii_exception_uncaught・w0305・水準ごとのテスト
- [x] 11. IO の正確な例外・ゼロコストの確認・互換の計測。テスト: exc_precise_io、zerocost/io_after_effect と io_after_effect_catch の組、
      baseline.tsv
- [x] 12. 費用の計測 (bench-report.md とこのチケットの数値)、完了の処理

## 受け入れ条件

- [x] `catch`・`bracket`・`finally`・`try`・`evaluate`・`throwIO` の実行テストと GHC との差分テスト
- [x] `.chs` の `Release` が例外の経路で実行されることを出力で確認、例外の経路でもリーク 0
- [x] W0305 の診断テスト
- [x] 互換の計測を更新 (`Control.Exception` を使うプログラム)
- [x] `catch` を使わないプログラムは中止の様式のままで、今ある実行テストの標準エラー出力・終了コードが変わらない
- [x] テストを追加し `scripts/ci.sh` が通る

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
- 手順 3 で確かめたこと:
  - 計画 (効果をすべて境にし、本体の正格性が発散の「失敗するだけの大域」を除く) ではなく、06 §1.8 のとおり既知の関数 (トップレベル・
    局所。`cast` の下の λ も数えるので `IO` のアクションも) の呼び出しは、その関数が効果を持ちうるとき (最小不動点) だけ境にした。
    呼び出しの要求は呼ばれた関数の正格性 (それ自体が最初の効果の前までの要求) なので、R1 の改良 (呼ぶ関数の効果の前の正格性) は
    この手順に含まれる。状態トークンを取る純粋な補助関数や `return` のアクションも境にならない。
  - `ww::Catching` は `Effects` に含まれる (`catch` は効果の一つ) ので消した。`Catching::runs` は式の中のすべての言及を見ていた
    (作るだけのクロージャも境) が、`Effects::eff` は評価が効果を持ちうるかを見る (λ と部分適用は値)。
  - 計画になかった境: 呼び出しの引数に効果があれば (unboxed の型の引数は呼び出しで評価される。boxed の引数も安全側に数える)、
    呼び出しは何も要求しない。`need (tell 6) b` で `b` の要求が `tell` の出力の前へ動いていた (effect_order.core の 6)。
    `strictify` が正格な引数を先に評価するのも同じ条件で止める。
  - 効果にしない実行時の関数に、計画の一覧のほかバイト列 (`cirka_bytes_*`)・C の文字列 (`cirka_cstring_*`)・リージョンの作成と
    解放・`cirka_panic_bytes` を入れた。記号のアドレスとコールバックの関数ポインタは呼び出しでない。一覧と照らすのは C の型の注釈の
    ない宣言だけ (利用者が同じ名前の C の関数を宣言しても効果のまま)。
  - effect_order.core の失敗する要求はトップレベルのサンク (`boom`) にした。中止の様式で失敗すると、インタプリタは評価中だった
    局所のサンクを生きているオブジェクトに数えるが、tests/core.rs はいつもリーク 0 を求める (tests/achc.rs と tests/cirkalang.rs は
    失敗で終わるときリークを見ない)。
  - `catch` の型引数は boxed に限る (Core Lint はプリミティブの型引数をすべて boxed とする)。06 §1.8 の MIR への変換の
    「`T` が unboxed なら」は Lint を通った Core からは届かないので、06 を直した。
  - 変異で確かめた: `barrier` をいつも偽にすると新しい単体テスト 3 つ・`strictify_does_not_move_evaluation_before_a_catch`
    (FEAT-0040)・`tests/core/run` の catch_strict・effect_order・effect_order_catch が失敗する。呼び出しの引数の境だけを外すと
    単体テスト 2 つと effect_order が失敗する。局所の関数と `cast` の下の λ を未知の関数として扱うと、効果のないアクションを
    トークンで実行する形 (`ret`) が失敗する。
  - 費用 (docs/artifacts/feat0145/barrier/、git 管理外): ベンチの 25 個 (`main.cirka`・`direct.cirka`・`server.cirka`・`own.chs`・
    `plain.hs`) を前後のコンパイラで -O2 で作り、最適化した Core と LLVM IR を比べた。変わったのは binary-trees の `own.chs` と
    `plain.hs` の `Main.main` だけで、`getArgs` の後の `read` の結果と `maxd` が 2 つのサンクになり、最初の `putStrLn` の出力の
    途中で評価される (-O0・GHC と同じ順番)。時間は 0.997 倍と 0.999 倍 (10 回)、命令数は +414 と +328 (1 度だけの評価)。
    cli-grep を含むほかの 22 個は一致 (array-sort の `plain.hs` は前後ともコンパイルできない)。R1 (2 % を超えて遅くなるベンチ) は
    起こらなかった。aCHC のコンパイル時間は約 1 % 増える (`Effects::of` がすべてのプログラムで正格性解析ごとに走る)。
- 手順 1〜3 の見直しの修正で確かめたこと (見直しの探査は docs/artifacts/feat0145/review/、修正の探査は docs/artifacts/feat0145/fix/、
  git 管理外):
  - 見直しの m1 (`catch` の中で `IORef` に 1 を書いてから、失敗する `x` を表示する) と m3 (計画の `evaluate` の形 `let! y = x` を
    書き込みの後に置く。引数 (worker/wrapper) と遅延の局所の束縛 (strictify) の 2 通り) は、最適化すると `x` の評価が書き込みの前へ
    動き、`catch` の後で古い中身を表示していた (`9 0`。最適化しなければ `9 1`)。GHC 9.4 (`-O2`) は `print` と `evaluate` の前の
    書き込みを保つ (g1・g3 は `9 1`)。書き込みを失うのは裸の `seq` (g2 は `-O2` で `9 0`) だけで、06 §1.8 の「GHC でも基本演算は
    境にならない」はこの場合だった (06 §1.8 と ADR-134 を直した)。
  - 直し方: `catch` のあるプログラム (`opt::has_catch`。`resolve_cleanups` と同じく、DCE の後に `catch` が残るか) では、プログラムの
    メモリへの書き込み (`ww::WRITE_EXTERNS` の 7 つの実行時の関数) を効果にする。読み出しと確保は効果にしない。リージョンの解放
    (`cirka_region_free`) も効果にしない (解放しないまま落とされたリージョンはファイナライザが片付けるので、例外の経路でも解放される)。
  - 決めた一覧のほか、可変の借用を通した格納 (`array_set_shared`・`bytes_set64_shared`・`bytes_setf_shared`、FEAT-0124) も
    `catch` のあるプログラムでは効果にした。持ち主と共有するオブジェクトを書き換えるので、`catch` の後で読める
    (effect_order_write.core の store_after。効果にしないと最適化した出力が変わる)。一意なオブジェクトへの格納 (`array_set` など)
    は効果にしない。`cirka_bytes_copy`・`cirka_bytes_fill` は一意なバイト列に書くので、効果にするのは安全側。
  - `catch` のないプログラムの生成コードは変わらない: 効果にしない実行時の関数の集まりは前と同じ 44 個 (`QUIET_EXTERNS` の 37 と
    `WRITE_EXTERNS` の 7)。ベンチの 24 個を -O2 で作り、最適化した Core と LLVM IR が手順 3 の出力とすべて一致した
    (array-sort の `plain.hs` は前と同じく `Control.Monad.ST` がなくてコンパイルできない)。
  - `evaluate` は `let!` のままでよく、GHC の `seq#` に当たる別のプリミティブは要らない: m1 と m3 の 2 通りは
    effect_order_write.core の print_after・eval_after・local_after として通り、見直しの探査のクレートでも最適化した m1 は `9 1`、
    m3 は `9 1 9 1` になった (効果の境だけを見る m2 は前と同じ `5 9 0`)。
  - 見直しの指摘 2 の形 (`:dynamic` の呼び出しの後は遅延のまま、`:addr` と `:callback` の後は正格のまま、C の型の注釈のある宣言は
    一覧の名前でも効果) を正格性の単体テストに足した。指摘 3 のとおり、06 §1.8 とコードの注釈を「呼び出しの引数のどれかに効果が
    あれば境」に直した (コードは前からそうだった)。
  - 変異で確かめた: `catch` があっても書き込みを効果にしないと単体テスト 2 つと effect_order_write (最適化の前後の出力) が、
    可変の借用の格納を効果にしないと単体テスト 1 つと effect_order_write が失敗する。C の型の注釈を見ない・`:dynamic` の呼び出しを
    効果にしない・`:addr` と `:callback` を効果にする、のどれでも単体テストが 1 つ失敗する。
- 手順 6 への申し送り (見直しの指摘 1。FEAT-0145 より前からの動作で、BUG-0048 に起票し、02 §10 に GHC との違いとして書いた):
  - aCHC の IO のアクションの結果と `IORef` に格納する値は、アクションを実行した時点で WHNF に評価される (`return x` は
    `return $! x`)。exc_evaluate・exc_catch の GHC との差分テストは、`return ⊥`・`try (return ⊥)`・`writeIORef r ⊥` が評価されない
    ことに頼らない (`try (return ⊥)` は aCHC では `Left`、GHC では `Right ⊥`)。この形を確かめるなら、期待出力を aCHC の動作で書く
    `tests/achc/run` のテストにし、`tests/achc/diff` には置かない。
  - exc_evaluate には見直しの g1 (`writeIORef r 1; print x`) と g3 (`writeIORef r 1; _ <- evaluate x`) の形を入れる (`catch` の中で
    `x` が失敗し、ハンドラの後の `readIORef r` が 1。GHC の `-O2` と同じ)。g2 (書き込みの後の裸の `seq`) は GHC の `-O2` が
    書き込みを失う (`-O0` とも違う) ので、GHC との差分テストにしない。
- 手順 4 で確かめたこと (探査は docs/artifacts/feat0145/hook/、git 管理外):
  - Core Lint にフックの規則 (型 `(-> Any Int#)` の λ のトップレベルの束縛) を足した (計画になかった)。各パスの後の Lint が、最適化で
    フックの束縛の型や形が変わることを捕まえる。MIR の検証器は M0103 (引数が `ptr` 1 つ、結果が `i64`)。MIR の欄は計画の `FuncId`
    ではなく関数の名前 (コールバックの `ExternKind::Callback` と同じ)。
  - `cirka_exception_is_message` は、計画では `pure_extern` に入れるが入れない。`ww::PURE_EXTERNS` は `Int#`・`Double#` だけを取る
    関数を投機的に評価するための一覧で、この関数は手順 3 で効果にしない一覧 (`QUIET_EXTERNS`) に入れた (06 §1.8 の「純粋」は
    これで足りる)。外部関数の引数は MIR への変換で WHNF に評価されるので、値は評価済みで届く。ランタイムの `report` は投げた値
    そのもので見分ける (サンクはフックに渡り、フックが評価して見分ける。インタプリタも同じ)。
  - Perceus の借用の推論は、テストのフックの引数をすべて借用にした (入口が呼んだ後に drop する)。所有する場合の入口はコード生成の
    単体テストで確かめた。
  - R3 (確かめた。r3-probe.log): `CIRKA_STACK_SIZE=1M` で、`deep n` (1 段 約 32 バイト) が投げられる深さは約 32,000 段。投げた深さと
    同じ深さだけフックが再帰するプログラムは、深さが限界の 10・40・60・75・90 % のどれでもフックが最後まで走った (60 % からは
    合わせて 120〜180 % で、投げた位置のスタックではあふれる)。フックが限界の 120 % まで再帰すると、新しいスタックの上で
    `stack overflow` (終了コード 2) と報告された (スタックの境界が新しいスタックを指す)。直し方は、残りが半分より少なければ新しい
    スタックで呼ぶこと (05 §6.5、ADR-132)。いつも新しいスタックにしないのは、普通の場合の動きを変えないため。
  - valgrind (確かめた。vgprobe2.log): スタックの 75 % を使う深さ (`deep 100000`) で投げ、フックが新しいスタックの上で 2,000 個を
    確保して解放するプログラムは、memcheck (`CIRKA_ALLOC=system`) でエラー 0 (フックは自分の確保と例外をすべて解放した)。
    valgrind は切り替えと戻りで `client switching stacks?` と警告するが、エラーには数えず、テストの `-q` では表示しない。
    `scripts/memcheck.sh core_uncaught_hook` (tests/core/hook の 6 つ) も通る。
  - R4 (確かめた): 中止の様式でフックが 0 を返すプログラム (abort_exit0.core、リークの検査あり) はリーク 0。100 段の各フレームが
    リストのセルを持つ所で終わるプログラムは、フックで終わっても `cirka_exit 0` で終わっても、インタプリタの生存オブジェクト (200) と
    debug ランタイムの `allocs - frees`・リークの報告が同じ。`report` は確保しない。
  - 中止の様式でフックの中の `raise` で終わると、入口が借用していた最初の例外が残る (nested_abort。終了コード 1 なので数えない。
    `exit` と同じ)。アンワインドの様式では入口の landing pad が drop するので、入れ子でもリーク 0 (nested_unwind)。
  - フックのないプログラムの生成コードは変わらない: ベンチの 24 個を -O2 で作り、最適化した Core と LLVM IR が手順 1〜3 の見直しの
    修正の出力とすべて一致した (compare.log。array-sort の `plain.hs` は前と同じく `Control.Monad.ST` がなくてコンパイルできない)。
    aCHC と CirkaLang はまだフックを立てないので、フックの付くプログラムはまだない。
- 手順 5 で確かめたこと (探査と比較は docs/artifacts/feat0145/keys/ と keys2/、git 管理外):
  - `Exn` は 14 §2.2 のとおり Core の `Any` の newtype (`(data Exn () :newtype (Exn# Any))`)。プリミティブは値を `cast` だけで
    受け渡す (newtype の `case` は値を評価するが、投げられた値はサンクでありうる。評価するのは `exn_is_message` の外部関数の引数
    だけ)。`catch` のハンドラは関数の `cast` で `Any` を取る形にし、`cleanup` のハンドラ (`IO ()`) は結果の `Unit` を捨てて
    トークンを返す λ で包む (Core の `cleanup` のハンドラは `Unit#` を返す)。
  - 型の鍵: 型検査器の辞書関数が `cirkaExceptionType` に `\_ -> "<頭部の型の修飾名>"` を入れる (NoMethodError の代わりの隣)。
    `Exception` は `wired("Prelude.Exception")` (`Cirka.Base` か小さなライブラリ) で見分ける。インスタンスで鍵を定義すると E0201
    (計画になかった。ほかの型の名前を名乗れて `cast` が健全でなくなる。名前解決はインスタンスの束縛をクラスのメソッドすべてと照らす
    ので、`Control.Exception` が隠しても届く。14 §2.2 と 03 の表に書いた)。E0625 は頭部が型構築子だけでないとき。
  - R8: 小さなライブラリの `Prelude` にクラスを置くと、型検査器の新しい名前の番号 (`$a42` など) がずれて
    `tests/achc/typeck/ok` の .tc がほとんど変わる。そこでクラスは小さなライブラリの `Cirka/Base.hs` に置き、鍵のテストだけが
    import する (`wired` が `Cirka.Base.Exception` を見つける。名前解決が `Cirka.Base` に結ぶのは負の数の `negate` だけで、
    このテストは使わない)。
  - `Control.Exception` は計画では手順 6 だが、手順 5 の GHC との差分テストが `Exception`・`throw`・`throwIO` を import するので、
    今ある型・クラス (鍵を除く)・`throw`・`throwIO` だけを再エクスポートする最小のモジュールをこの手順で作った (`catch` などは手順 6)。
    `cirkaSomeException` のメッセージの枝は、表 (手順 6) までは `ErrorCall` にする (フックにはメッセージが届かないので、表示は
    変わらない)。`ExitCode` の移動とフックの `ExitCode` の枝は手順 8。
  - 脱糖器は `Cirka.Base.cirkaUncaught` があるとき (小さなライブラリにはない) だけ `$uncaught x = case cirkaUncaught (cast x Exn)
    unit of I# n -> n` を足して `Program.uncaught_hook` にする。DCE が `raise`・`raise_io` の生きていないプログラムから消す。
    exc_throw のネイティブの IR は `@cirka.uncaught_hook` を登録し、中止の様式のまま (landing pad も `cirka_exception_enable` もない)。
    インタプリタ・ネイティブ (debug・release)・GHC 9.4.7 の出力・標準エラー・終了コードが一致する。
  - 計画 §3.1 の記述子の関数 (`primFsOpen`・`primFdRead`・`primFdWrite`・`primFdClose`。外部関数 `cirka_fs_open`・`cirka_fd_read`・
    `cirka_fd_write`・`cirka_fd_close`) もこの手順で `Cirka.Prim` に足した (使うのは手順 7 のファイル)。どれも投げずに記述子か 0、
    失敗は `-errno` を返し、`primFdRead` は失敗で空の文字列を返して `errno` を残す (CirkaLang の Std.Fs と同じ使い方)。外部関数の
    結果は `let!` で受けるので、読み込みはアクションを実行したときに起こり、続く `primErrno` がその `errno` を読む。単体テストで
    インタプリタの書き込み・追記・読み戻し・ないファイル (-2)・ディレクトリ (開けるが、読むと `errno` 21)・閉じた記述子 (-9) を確かめた。
  - 基本ライブラリの宣言が増えるので (`prims.core` の定義・`Cirka.Prim`・`Cirka.Base` の型とインスタンス)、脱糖器の Core の番号
    (`a~757`) とインスタンスの番号 (`$fDrop174`) がずれる。tests/achc/desugar の 7 つと tests/achc/mir/drop.mir の期待出力を
    更新した。番号を出てきた順に付け直すと前の期待出力と一致する (番号の付け替えだけ) ことをスクリプトで確かめた (FEAT-0127 と同じ)。
    実行テストと差分テストの標準出力・標準エラー・終了コード・警告の期待はどれも変わらない (`cargo test --test achc` の 12 個が通る)。
  - 値を投げないプログラムの生成コードは変わらない: ベンチの 25 個を -O2 で作り、手順 4 (ee3f435) の出力 (hook/dumps) と比べた
    (keys2/compare.log・compare_exe.log)。CirkaLang の 14 個は最適化した Core と LLVM IR がバイトごとに一致。aCHC の 10 個は、
    基本ライブラリの宣言が増えて番号 (インスタンス・Core・文字列の定数) が付け替わるので、名前の付け替えを除いて比べた
    (compare_ir.py: 定義ごとに、参照する定義のラベルで細分を繰り返したラベルの多重集合を比べる。同一と一貫した付け替えは「同じ」、
    呼び出し先・定数・文字列・Core の定義の変更と `declare` の追加は「違う」と判定することを変異で確かめた)。Core と LLVM の定義は
    すべて一致し、違いは使われない宣言だけ (Core の新しいデータ型と外部関数の宣言、LLVM IR の `declare` 6 つ。LLVM IR は前から、
    使わない外部関数も `cirka_errno` などを含めて宣言している)。LLVM IR の行の違いは、この `declare` 6 行と、binary-trees の 2 つの
    定数の名前 (`@con.14.0` が `@con.21.0`。データ型の番号) だけ。実行ファイルは 24 個すべてで、読み込まれる節 (コードとデータ) が
    同じ番地と大きさでバイトごとに一致した (違うのはビルド ID だけ。ビルドの場所がデバッグ情報に入るので、IR の一致する CirkaLang
    でも違う)。array-sort の `plain.hs` は前と同じく `Control.Monad.ST` などがなくてコンパイルできない。
  - CI の最適化したランタイムの単体テストで、手順 4 の `the_hook_gets_a_new_stack_deep_in_one` がときどき落ちた (単体テスト全体を
    15 回走らせて 1 回)。ランタイムではなくテストの誤り: スレッドのスタックを `hi` (クロージャの局所変数の番地) から下の 8 MiB と
    見ていたが、`hi` はスタックの割り当ての上端より数 KiB 下にあるので、その範囲はスレッドのガードページを越えて下に届く。フックの
    新しいスタックがスレッドのスタックのすぐ下 (ガードページ 1 枚の下) に割り当てられると、その上端の近くで動くフックが
    「スレッドのスタックの上」と判定された。テストはスレッドの本当のスタック (`pthread_getattr_np`) で判定するように直した
    (別のコミット)。keys2/flaky2.log: 70 回のうち 12 回で新しいスタックがすぐ下に置かれ、前の判定なら落ち、新しい判定ではどれも通った。
- 手順 4〜5 の見直しの修正で確かめたこと (見直しの探査は docs/artifacts/feat0145/review2/、修正の探査は docs/artifacts/feat0145/fix2/・
  fix3/・fix4/、git 管理外):
  - 指摘 0 (この手順の誤り): フックを呼ぶ Core の呼び出しはないので、`ww::params_at_calls` (すべての呼び出しが評価済みを渡す引数の
    最大不動点) はフックの引数を「評価済み」としていた。ランタイムは投げた値をサンクのまま渡すので、MIR への変換がフックの中の
    `force` を省き (`whnf_params`)、worker/wrapper が箱を外した (`evaluated_params`)。見直しの h10 (`throwIO (errs !! i)`) と h6n
    (`Exception` を導出した newtype) は、最適化した aCHC のプログラムで落ちていた。コールバックのハンドラと同じく、フックの引数の
    印をすべて偽にした (06 §1.6・§1.8)。変異で確かめた: 直さないと、単体テストと、Core の thunk・thunk_unwind (最適化の前の
    インタプリタで `switch on a non-constructor object`)、差分テストの exc_uncaught_lazy・exc_uncaught_newtype (-O2 で同じ。-O0 は
    通る) が落ちる。
  - 指摘 2 (前からの誤り、BUG-0049): GND は表現型の辞書全体を `cast` していたので、スーパークラスも表現型のものだった。`Exception` が
    `Show` をスーパークラスに持つ最初のクラスなので、`newtype Outer = Outer Inner deriving (Show, Exception)` の `Exception e` の文脈の
    `show` が `Inner` の `show` になった (GHC は `Outer` のもの)。GND の辞書を GHC と同じく作るように直し (メソッドは表現型のものの
    `cast`、スーパークラスは newtype の頭部で解く。文脈はスーパークラスの要るものも推論する)、インスタンスをすべて登録してから辞書を
    作るようにした (書いたインスタンスのスーパークラスに GND のものを使えなかった: fix2/gnd/order.hs)。鍵もメソッドなので、導出した
    `Exception` は表現型の鍵を共有し、`toException` は表現型の辞書で詰める (捕まらなければ表現型の `show`。GHC と同じ)。差分テストは
    GHC 9.4.7 と一致 (fix3/log/gnd.txt)。GND を使う既存のテスト (h2/ext_newtype_deriving・diff/exc_uncaught_newtype・
    typeck の fail/extensions) は変わらない。
  - 指摘 1 (前からの誤り、BUG-0050): 0〜255 の外の終了コードは、ネイティブでは下位 8 ビット (256 は成功)、インタプリタでは値のまま
    だった。ランタイムとインタプリタを一つの規則 (0〜255 はそのまま、ほかは 255。05 §7) にし、シグナルによる終了の入口
    `cirka_exit_signal` を足した。aCHC の `exitWith` は GHC 9.4 の `exitHelper` と同じく -127〜-1 でシグナル -n で終わる。GHC 9.4.7 で
    確かめた (fix3/ghc/run.log): `ExitFailure (-n)` は、試した n = 1〜6・9・11・13〜16・31・32・34・62・64 でシグナル n で終わり、
    n = 17〜23・28・33・65・100・127・128・200 で 255。`ExitFailure` の 256・300・513・2^32・2^32 + 1・最大値・最小値も 255。
    aCHC は glibc が使うシグナル 32 では終わらずに 255 (02 §10)。両 CLI の `run` と `cirka-mir run` も、シグナルで終わったプログラムの
    終了コードを 128 + シグナル番号にした (前は 134 と 1。tests/driver.rs が tests/core/run の exit_signal を両 CLI で走らせるので、
    そのままでは落ちた)。
  - 手順 8 (例外としての `ExitCode`) への申し送り: フックの結果は終了コードだけを表す (05 §6.5)。`cirkaUncaught` は `ExitSuccess` で 0、
    `ExitFailure n` で n を返し (0〜255 の外はランタイムが 255 にする)、n が -127〜-1 のときは返らずに `primExitSignal (negate n)` で
    終える (今の `System.Exit.exitWith` の枝をフックに移す)。`exitWith (ExitFailure 0)` は今と同じく `IOError` (文言は手順 8 で GHC 9.4 の
    `exitWith: invalid argument (ExitFailure 0)` に合わせる)。差分テストの exit_code_256・exit_signal・exit_signal_stop と
    exit_failure・exit_success_when は変わらないこと。`primExitSignal` (`cirka_exit_signal`) はリークの検査をする終了の処理を通る
    (`cirka_exit` と同じ)。
  - 指摘 3 (テストの不足): フックはスレッドと C からのコールバックの中からも正しく呼ばれていた (見直しの探査 c2・c3・h3・h3q)。
    それをテストにした。中止の様式では投げた位置 (qsort の中・スレッドの上) でフックが走り、その結果でプロセスが終わる (qsort の後の
    文も、`join` を待つ `main` の続きも走らない)。アンワインドの様式では例外がコールバック・スレッドの入口まで戻り、
    `cirka_uncaught_exit` がフックを呼んでその結果で終える。コールバックの例外は qsort の C のフレームを越えて戻らず、スレッドの例外は
    `join` が投げ直さないので、qsort・`join` を囲む `catch` には届かない (ADR-127、05 §6.3・§9.1)。インタプリタは C からの
    コールバックとスレッドを実行しないので、`core_uncaught_hook` は `; skip-backend: interp` のテストを、標準出力・標準エラー・
    終了コードの期待とネイティブ (debug と release のランタイム、最適化の前後) だけで比べるようにした (終了コードが 0 でなければ
    リークは数えない)。
    aCHC の実行テストも `skip-backend: interp` のテストの `.stderr` を見ていなかったので、ネイティブ (release) と比べるようにした。
    exc_callback は見直しの h3q と違い、負の要素そのもの (`Negative (-1)`) を投げる (h3q の `CmpError 4 (-1)` は qsort が最初に
    比べる組で決まり、glibc の qsort の実装に依存する)。GHC 9.4.7 と一致する (fix4/ghc/exc_callback.txt)。イベントループの
    コールバックとスレッドプールの仕事も同じ `cirka_call_1` の入口を通る (別のテストは足していない)。
  - 指摘 1・2 の後のベンチのコード (fix3/build_dumps.sh・summarize.py、手順 5 の keys2/dumps と比べる): CirkaLang の 14 本は最適化した
    Core と LLVM IR がバイトごとに一致する。aCHC の 10 本の違いは、LLVM IR では使われない宣言 `declare void @cirka_exit_signal(i64)`
    の 1 行 (`cirka_exit` などと同じく、prims.core の外部関数の宣言は使われなくても残る)、Core ではその外部関数の宣言と番号の付け替え
    だけ。array-sort の plain.hs は基準と同じく `Control.Monad.ST` がなくてビルドできない。GND を使うベンチはない。実行ファイルは
    ランタイムが変わったので比べない。
- 手順 6 で確かめたこと (探査は docs/artifacts/feat0145/step6/、git 管理外):
  - `Control.Exception` に `catch`・`catches`/`Handler`・`catchJust`・`handle`・`handleJust`・`try`・`tryJust`・`evaluate`・
    `mapException`・`bracket`・`bracket_`・`bracketOnError`・`finally`・`onException`・`mask` 系・`interruptible`・`allowInterrupt`
    を足した (14 §2.2 の定義)。`catch` は選別に合わない例外を元の値 (メッセージならメッセージのまま) で投げ直す。
  - メッセージの表 (`cirkaRuntimeException`) の文言は GHC 9.4.7 と比べて決めた。`PatternMatchFail`・`RecConError`・`NoMethodError`
    の `show` は GHC と同じく末尾に改行を持つので、計画の「表の `show` は元のメッセージに戻る」はこの 3 つでは成り立たない
    (ADR-131 と 14 §2.2 を直した。`catch` が投げ直すのは元のメッセージなので、抜けたメッセージの表示は変わらない)。`Ratio` の
    0 の分母は `errorWithoutStackTrace` にした (GHC の `RatioZeroDenominator` と同じく呼び出しの履歴を持たない)。
  - フックは計画では `cirkaSomeException` を通すが、ランタイムとインタプリタはメッセージをフックに渡さないので、値をそのまま
    `SomeException` として読むようにした (計画になかった)。表を通すと、`throwIO` などで値を投げて `catch` を使わないプログラムにも
    表 (型ごとの `Show`・`toException` と文字列の比較) が入る。`achc_uncaught_hook_only_when_raising` が、フックの残るプログラムに
    表の束縛がないことを確かめる (表を通すフックに戻すと失敗する)。
  - `allocaBytes` (`alloca`・`with`・`withCString` などはこれを通る) は `primCleanup` で例外の経路でも `free` する。
    tests/achc/run/h5/exc_alloca (ネイティブだけ。C の側が glibc の `mallinfo2` で mmap された量を読む) で、例外の後に 4 MiB の
    確保が残らないことを確かめた。後始末を外すと `mapped after: 4198400` で失敗する。
  - GHC との差分テスト exc_catch・exc_bracket・exc_evaluate・exc_runtime_texts は、GHC 9.4.7 の出力 (終了コード 0、標準エラーなし)
    と aCHC の -O0・-O2 が一致する。exc_runtime_texts は、位置で始まる文言 (`RecConError`・`NoMethodError`・レコードの更新の
    `PatternMatchFail`) を位置の後だけで比べる (位置の形は BUG-0005)。exc_catch に `mask (\restore -> …)` は入れていない:
    `forall` を持つ引数型の位置に λ やランク 2 の注釈を持つ関数を渡すと E0601 になる (今の `RankNTypes` の制限。FEAT-0143 の
    受け入れ条件に足し、02 §10 と 14 §2.2 に書いた)。
  - tests/achc/desugar と tests/achc/mir の期待出力は変わらない。`cargo test --test achc` の 12 個が通る。
  - ベンチのコード (step6/build_dumps.sh・compare_all.sh。手順 4〜5 の見直しの修正の後の fix3/dumps と比べる): CirkaLang の 14 本は
    最適化した Core と LLVM IR がバイトごとに一致し、aCHC の 10 本は名前の付け替えを除いて一致する (どのベンチも値を投げず、
    `catch` を使わない)。array-sort の plain.hs は基準と同じくビルドできない。
  - `catch` の費用 (step6/cost/): binary-trees・n-body・fannkuch-redux の `plain.hs` の `main` を `catch` で包むと (アンワインドの
    様式になる)、命令数 (callgrind、小さな入力) が +1.2%・+0.9%・+2.0%、`.text` が約 2 倍 (118→235 KB など)、アンワインドの表が
    約 10 倍になる。時間はホストが混んでいて測れなかった (同じ実行ファイルの σ が平均の 16 % に達した)。大きさの原因は
    アンワインドの様式ではなく、ハンドラの中への表示の経路のインライン化と例外の型ごとのコードなので、FEAT-1033 に起票した。
    時間の費用は手順 12 で測り、bench-report.md に記録する。
- 手順 7 で確かめたこと (探査は docs/artifacts/feat0145/step7/、git 管理外):
  - GHC 9.4.7 で確かめた文言 (step7/ghc/。-O0 と -O2 で同じ): ハンドルの `show` は `{handle: <stdin>}` で、今までの aCHC の `<stdin>`
    と違った (`Handle` を `Cirka.Base` へ移すときに合わせた)。`do` の束縛の失敗は `user error (Pattern match failure in 'do' block at
    <ファイル>:<行>:<列>-<列>)` で、位置はパターンの範囲 (型検査器の `ghc_loc`。源の対応がなければ位置なし)。`writeFile` でディレクトリを
    開けない説明は `strerror` の `Is a directory` (`readFile` は GHC 自身の `is a directory`)。書き込みの失敗の `ioeGetHandle` は GHC では
    ファイルのハンドルで、aCHC にはない (02 §10。差分テストは比べない)。
  - errno と種類の対応は、GHC の `errnoToIOError` の 0〜140 の答えから表を作った (`Cirka.Base.cirkaErrnoType`。`OtherError` でない
    番号が 85)。前の `Foreign.C.Error` の対応は 19 (ENODEV) などで GHC と違っていた。説明の文言は、ランタイムの `cirka_strerror` が
    32 の番号しか持たず (インタプリタの表はさらに少なかった) ほかを `Unknown error` にしていたので、glibc の C ロケールの文言の表
    (`crates/cirka-runtime/src/errno_text.rs`。0〜133、41・58 とほかの番号は glibc と同じ `Unknown error N`) にし、インタプリタも
    同じファイルを `#[path]` で使う。ランタイムの単体テスト `strerror_is_glibc_text` が表を C ライブラリの `strerror` と比べ、
    exc_errno が 0〜133 の種類と表示を GHC と比べる。CirkaLang の `Std.IO` の文言も同じ表になる (表にあった番号は変わらない)。
  - ランタイムの `cirka_file_read`・`cirka_file_write` (fs.rs と、それだけが使っていた `fail_msg`)、インタプリタのその実装、
    `prims.core` の `read_file`・`write_file` は使われなくなったので除いた (`raising_extern` からも)。
  - `writeFile`・`appendFile` は書き込み (文字列を強制する) を `primCleanup` で包み、例外でも記述子を閉じる (`catch` のあるプログラム
    だけ。ないプログラムでは動作の実行になる)。`readFile` の読み込みは投げないので包まない。
  - GHC との差分テスト exc_io_error・exc_errno・exc_precise_throw・exc_uncaught_user・exc_uncaught_eof は GHC 9.4.7 と aCHC の
    -O0・-O2 で一致する。h2/file_error の期待出力は変わらない (フックが同じ文言を出す)。
  - 期待出力の変化: tests/achc/typeck/ok/existentials.tc の `do` の束縛の失敗の文言 (このテストは源の対応を持たないので位置なし)。
    tests/achc/desugar の 7 つと tests/achc/mir/drop.mir は番号の付け替えだけ (keys2/renumbered_only.py で確かめた)。
  - `scripts/ci.sh` が通る。ベンチのコード (step7/build_dumps.sh・compare_all.sh。手順 6 の step6/dumps と比べる): CirkaLang の 14 本は
    バイトごとに一致する。aCHC の 9 本の違いは、除いた外部関数 2 つの宣言と、`IOError` のデータの宣言が `IOException`・`IOErrorType`・
    `Handle` に変わったことだけ。array-sort の own.chs は `[s] <- getArgs` の照合の失敗が値を投げるようになり (前はメッセージ)、フックと
    `IOException` の表示のコードが付く (上の費用の (b)。冷たい経路)。ほかの関数の LLVM IR は基本ブロックの名前の番号だけが違う
    (step7/as_own.cmp と、`Main` の関数ごとの比較)。
- 手順 8 で確かめたこと (探査は docs/artifacts/feat0145/step8/、git 管理外):
  - GHC 9.4.7 で確かめた (step8/probe・ghcprobe.sh。-O0 と -O2 で同じ): `exitWith (ExitFailure 0)` の位置は `exitWith` (前の aCHC は
    `Control.Exception.Base.exitWith`) で、表示は `exitWith: invalid argument (ExitFailure 0)`、`isUserError` は偽。捕まらなければ
    `<prog>: ` を付けて表示し 1 で終わる。`SomeException` のハンドラは `exitWith` を捕まえ、`bracket` の解放と `finally` の後始末は
    終了の前に走る。`ExitFailure 300` は 255 (既存の exit_code_256 と同じ)。
  - `ExitCode` を `Cirka.Base` へ移した (`Exception` のインスタンスと、フックが読むため)。`System.Exit` は明示的な公開の一覧にした。
    `exitWith` は `throwIO` で投げ、フックは `ExitSuccess` なら 0、`ExitFailure n` なら -127〜-1 は返らずにシグナルで終え
    (`primExitSignal`)、ほかは n を返す (0〜255 の外はランタイムが 255 にする)。どれも何も表示しない。`prims.core` の `prim$exit` と
    `cirka_exit` の宣言は使われなくなったので除いた (ランタイムの `cirka_exit` は CirkaLang が使う)。
  - 差分テスト exc_exit・exc_exit_bracket・exc_exit_catch_all・exc_exit_failure0 は GHC 9.4.7 と aCHC の -O0・-O2 で一致する。
    h2/exit・diff/exit_failure・exit_success_when (リークの検査も通る)・exit_code_256・exit_signal・exit_signal_stop は変わらない。
    `achc_uncaught_hook_only_when_raising` に exit_failure を足した (`exitWith` を使うプログラムはフックを持ち、メッセージの表は
    持たない)。
  - 期待出力の変化: tests/achc/desugar の 7 つと tests/achc/mir/drop.mir は番号の付け替えだけ (keys2/renumbered_only.py)。
- 手順 9 で確かめたこと (探査は docs/artifacts/feat0145/step9/、git 管理外):
  - 包みの本体 (`finalizeAfter`・`finalizeAfterIO`。解放する関数を引数に取る) を `Unsafe.Ownership` に置き、`Cirka.Ownership` の
    `dropAfter`・`releaseAfter` がインスタンスのメソッドを渡す。設計の「関数を `Unsafe.Ownership` に置き `Cirka.Ownership` が
    再び公開する」は、`Unsafe.Ownership` が `Drop`・`Release` を読み込むと循環する (それらを定義する `Cirka.Ownership` が
    `Unsafe.Ownership` を読み込む) ので、この形にした (03 §3.1・09 を直した)。`Unique` の値は `dropAfterUnique` (前の `dropAfter`
    と同じく、例外の経路では何もしない)。
  - 推論は `do` の束縛と `let` の後の文が 2 つ以上なら、その全体を印で包む (`linear::stmts_span`。1 つならブロックの結果としての
    その文の印を使う)。使用量の検査器の範囲は `Scope::DoRest`、`case` の選択肢の右辺の `do` ブロックは右辺の全体 (`Scope::AltDo`)。
    `tast` の表示は印を出さないので、期待出力 (desugar・mir・typeck) は変わらない。
  - 実行テスト raii_exception (使わない 2 つの資源の逆順の解放・入れ子のブロック・`case` の選択肢が束縛した資源・`div` の 0 による
    除算・`Drop` の値・正常な経路・`exitWith` の前の解放。リーク 0) と raii_abort (`catch` のないプログラムは解放せず 1 で終わる) が
    インタプリタとネイティブ、-O0・-O2 で通る。h3/raii・h4/extern_raii は変わらない。aCHC の実行テスト全体が通る。
- 手順 10 で確かめたこと (探査は docs/artifacts/feat0145/step10/、git 管理外):
  - 後で消費する値は、束縛と消費する文の間の各文 (`let` を除く) を `releaseOnUnwind x s`・`dropOnUnwind x s` で包む (挿入の種類
    `linear::Place::Guard`。本体は `Unsafe.Ownership` の `onUnwindIO`・`onUnwind`)。推論は `IO` の `do` の式の文と束縛の文に印を付ける。
  - W0305 は、検査器が `do` の後ろの文から先に見るので、その場で出すと最後の文になった。文ごとの候補を束縛ごとに集め、検査の終わりに
    ソースで最初の文に出す (`report_w0305`)。線形性の推論の試し (`trial`) には入らない。種 LType の型変数の型では、インスタンスを
    閉じた型についてだけ探すので、note と help を変えた (03 §8)。
  - ライブラリの `dropAfterUnique` は `do` の中で `x` を後の文で消費するので W0305 を出した (型が型変数 `a`)。本体を
    `Unsafe.Ownership.finalizeOnReturn` に移した。
  - 既存のテストで W0305 が出たのは h4/extern_file だけ (`open` が `fopen` の結果 `Maybe (OwnedPtr CFile)` を `free` の 2 文の後で
    返す)。設計どおりの警告なので `.warn` を加え、標準の型の構造的な `Drop`・`Release` を FEAT-0129 に起票した。
  - 実行テスト raii_exception に守りの場合 (後で消費する値・線形の引数・2 つの値の守りの順・正常な経路) を足し、
    raii_exception_uncaught (`catch` のあるプログラムで捕まらない例外。守りと包みが逆順に解放してから 1 で終わる) を加えた。
    型検査のテスト w0305 (束縛の後の最初の文・すぐ消費・`let`・線形の引数・メモリだけの LType・型変数)・w0305_warn (`warn` でも
    警告)・w0305_off (`off` の `.hs` では出さない)。期待出力 (desugar・mir・typeck) は変わらない。aCHC の実行テスト全体が通る。
  - 全体の CI で、bench/binary-trees/own.chs の `Tree` (メモリだけの利用者の LType) に W0305 が出た (ベンチのテストは警告を許さない)。
    メモリだけの値は landing pad が返すので、資源を持ちうる型を、`Unsafe.*` のモジュールの線形専用の型 (`OwnedPtr`) か種 LType の
    型変数を欄に含む型に絞った (利用者の LType と `Unique` は欄を見る。03 §8)。
  - 手順 8〜10 の全体の CI (`scripts/ci.sh`) が通る。ベンチの最適化後の Core と LLVM IR は手順 7 と比べて名前の付け替えを除き同じ。
    違いは `ExitCode` の宣言、`cirka_exit` の宣言の削除、array-sort/own.chs の捕まらない例外のフック (`$uncaught`。冷たい経路) だけ。
    ベンチのプログラムは `catch` を持たないので、包みと守りは動作の実行だけになる。
- 手順 11 で確かめたこと (探査は docs/artifacts/feat0145/step11/、git 管理外):
  - 差分テスト exc_precise_io: 後の文だけが要求する値の失敗より前に、前の動作の出力が出る (-O0・-O2。GHC と同じ)。
  - ゼロコストの組 io_after_effect (効果の後で累積引数を更新する `IO` のループ。`catch` のないプログラム) と io_after_effect_catch
    (`catch` のあるプログラムで、`IORef` への書き込みも境になる形) が、どちらも感嘆符のパターンで書いた版と -O2 で同じ費用になる
    (累積引数の更新を投機的に評価する)。R1 の `catch` のあるプログラムの形はこれで確かめた。
  - 互換の計測 (baseline.tsv を更新): jules_xref2 が module → pass。numrun013 は module → output (`minBound` の除算の `Overflow`。
    FEAT-0147)、T10284 は module → name (`TypeError`。遅延した型エラーが要る)。arith011 (`Data.Ix`)・T18499 (`Numeric.Natural`) は
    module のまま、T20291 (`CPP`)・StrictPats (`TypeApplications`) は extension のまま。GHC の testsuite の合格は 114。
- 手順 12 で確かめたこと (探査は docs/artifacts/feat0145/step12/、git 管理外。数値は bench-report.md の FEAT-0145 の節):
  - FEAT-0145 の前 (e8d2508) と今のコンパイラで作ったベンチの 24 本 (http-server を除く): 命令数の差は 22 本で ±0.004% 以内。
    session の 2 本 (スレッド) は同じ実行ファイルでも実行ごとに数 % 揺れ (3 回ずつ測った)、前後の差はその中に収まる。aCHC の 9 本の
    時間は 0.82〜1.04 倍 (ホストの書き込みの負荷で σ が平均の 1〜16%。命令数が同じなので揺れ)。R1 はベンチ全体でも起こらなかった。
  - `catch` の費用 (手順 6 の 3 本を今のコンパイラで作り直した): 命令数 +1.2%・+0.9%・+2.0% (手順 6 と同じ)、時間は揺れの中
    (中央値で 0.98・1.02・0.96 倍)、実行ファイルは +15〜16% (FEAT-1033)。
  - 手順 11 で足したテスト (exc_precise_io・ゼロコストの組) は CI と同じ試験で通る。手順 8〜10 の全体の CI の後、コンパイラと
    ライブラリは変わっていない。
  - 後に残したもの: 構造的な `Drop`・`Release` (FEAT-0129)、`Int` の除算の `Overflow` (FEAT-0147)、`System.IO` のハンドル
    (FEAT-0148)、例外の制限 (FEAT-0149)、`catch` のあるプログラムの大きさ (FEAT-1033)。
- 危険と未確定の点:
  - R1: 効果の境で IO の多いプログラム (cli-grep など) が遅くなりうる。`evaluated_params` と投機的な評価が抑えるはず。2 % を超えて遅く
    なったベンチは原因とともに記録し、呼ぶ関数の効果の前の正格性を使う改良を別のチケットにする。CirkaLang のベンチも測る。
    `IO` なしで宣言した C の関数も効果として扱うので、純粋な FFI の呼び出しを回すループの正格性を失いうる (今のベンチにはない)。
    手順 3: ベンチでは起こらず、改良は境の作り方に含めた (上のメモ)。効果の後で累積引数を更新する `IO` のループは、更新を
    投機的に評価できなければ GHC と同じくサンクを作る (手順 11 のゼロコストの組で確かめる)。
    見直しの修正の後は、`catch` のあるプログラムでは `IORef` などへの書き込みも境なので、書き込みの後で累積引数を使うループが
    サンクを作りうる (GHC は書き込みを境にしない)。`catch` のないプログラムは変わらない。手順 11 のゼロコストの組と手順 12 の
    費用の計測で、`catch` のあるプログラムの形も確かめる。
  - R2: E0625 は GHC が受け付ける型引数付きの例外を拒む (まれ。FEAT-0149)。
  - R3: 中止の様式ではフックが投げた位置の深いスタックで走るので、スタックの限界の近くで投げるとフックの中であふれうる。
    手順 4: 確かめて、新しいスタックで直した (上のメモ)。
  - R4: 中止の様式で深い所から投げた `ExitSuccess` は、今の `cirka_exit` と同じ生存集合を残さなければならない (diff/exit_success_when の
    リークの検査)。フックの確保は返る前に解放されていること。手順 4: Core のプログラムで確かめた (上のメモ)。手順 8 で
    exit_success_when の形を確かめる。
  - R5: 守りの `catch` の `h` は例外の経路でだけ作るので、正常な経路の参照の数は変わらないはず。可変の借用のループの形で確かめる。
    手順 10: 守りは `Unique` 以外の資源の値にだけ入り、一意配列の可変の借用のループには入らない。`h` は例外の分岐で作る (06 §1.8 の
    MIR への変換) ので、正常な経路の参照の数は変わらない。費用は手順 12 で測る。
  - R6: メッセージの表は文言で型を決める (利用者の `errorWithoutStackTrace "divide by zero"` は `DivideByZero`。02 §10)。
  - R7: `cirkaCast` の型推論が、スコープ付きの型変数なしで代理の型を `Maybe e` に結び付けられるか (型検査を通して確かめる)。
    手順 5: 確かめた。`cirkaCast :: (Exception x, Exception e) => x -> CirkaProxy e -> Maybe e` の型の注釈が代理の型を結果に結ぶ。
  - R8: E0625 の失敗テストは `tests/achc/typeck/lib` の小さなライブラリに隠れたメソッドを持つ `Exception` を置けなければ、実行の失敗テストにする。
    手順 5: 置けた (小さなライブラリの `Cirka/Base.hs`。上の手順 5 のメモ)。
  - 互換の見込み (手順 11 で確かめる): `jules_xref2` が pass になる。T20291・StrictPats は `TypeApplications` (`try @…`)、T10284 は遅延した
    型エラーが要る。arith011・numrun013・T18499 は分類が変わる (Overflow は FEAT-0147)。
