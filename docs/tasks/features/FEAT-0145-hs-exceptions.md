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
  - R6: メッセージの表は文言で型を決める (利用者の `errorWithoutStackTrace "divide by zero"` は `DivideByZero`。02 §10)。
  - R7: `cirkaCast` の型推論が、スコープ付きの型変数なしで代理の型を `Maybe e` に結び付けられるか (型検査を通して確かめる)。
  - R8: E0625 の失敗テストは `tests/achc/typeck/lib` の小さなライブラリに隠れたメソッドを持つ `Exception` を置けなければ、実行の失敗テストにする。
  - 互換の見込み (手順 11 で確かめる): `jules_xref2` が pass になる。T20291・StrictPats は `TypeApplications` (`try @…`)、T10284 は遅延した
    型エラーが要る。arith011・numrun013・T18499 は分類が変わる (Overflow は FEAT-0147)。
