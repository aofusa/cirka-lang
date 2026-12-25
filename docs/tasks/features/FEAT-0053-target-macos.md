# FEAT-0053: macOS ターゲットへの移植

- 状態: done
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P2
- 依存: FEAT-0052, FEAT-0045
- 設計: [15-gpu-and-remote.md](../../design/15-gpu-and-remote.md) §3.2, [07-backend.md](../../design/07-backend.md) §6

## 概要

Mach-O 出力 (x86_64-apple-darwin・aarch64-apple-darwin) とランタイムの POSIX 移植 (kqueue)。Phase 2C でクロスコンパイルに切り替えた
(ADR-245): (1) Linux 上でのオブジェクトのクロスコンパイルと CI での確認 (第 1 段、本チケット)、(2) ランタイムの OS 層 (第 2 段、
本チケット)、(3) Docker でのツールチェーンのクロスビルド (P2C-3)、(4) 遠隔ホストでの実行の確認 (P2C-4)。
ツールチェーンは Docker でクロスビルドし (cargo-zigbuild、universal2)、遠隔ホストには実行ファイルを置く (ADR-252)。

## 作業内容

- [x] ターゲットの表 (`cirka-codegen-llvm` の `target.rs`、ADR-242) と `--target=<triple>` / `--target <triple>` (`CIRKA_TARGET` より優先)
- [x] IR の `target datalayout` と `target triple` (既定のターゲットの IR は変えない)
- [x] Mach-O のオブジェクトのクロスコンパイル (x86-64・AArch64) と CI でのヘッダの確認 (`tests/targets.rs`)
- [x] AArch64 の `tailcc` の引数のレジスタ (ADR-243)、生成できない機能の診断 (ADR-244)
- [x] ランタイムのプラットフォーム層 (`sys/{mod,posix,linux,macos}.rs`、ADR-258) と macOS の核: メモリ・スレッドとロック・TLS
  (モジュールが定義、ADR-260)・I/O・時計・乱数・環境と引数・終了・シグナルとスタック・errno (Linux の番号、ADR-259)・例外と
  `call_on_stack`・コールバックのスタブ (x86-64、ADR-261)
- [x] 既定のターゲットをホストのものにし、ホストのターゲットへのネイティブのリンク (macOS は `-dead_strip`、ADR-262)
- [x] CI で macOS の 2 つのターゲット向けにランタイムをコンパイル (clippy・release・debug、`scripts/ci.sh runtime-targets`)
- [x] kqueue のバックエンド (イベントループの登録・再武装・待ち・スレッド間の起こし。`EVFILT_USER`、`EV_CLEAR`。`poller.rs`、ADR-270)
- [x] signalfd の代わり (`EVFILT_SIGNAL`)、時間の限りのある `sigtimedwait` (ADR-269)。子の待ちは `waitpid` のままで足りる
- [x] macOS での単体テストの全体 (evloop・net・os のテストは macOS でも動かす。exception と tests.rs の生の I/O・`copy_bytes` は Linux だけ)。Mac での確認 5 (2026-12-25、2a-5 回目の時点) で 110 通過・0 失敗・1 無視
- [x] コンパイラ (`cirka`・`achc`) が macOS (x86_64・arm64) でビルドでき、`--version`・`check`・`run --interp` が動くように、Unix 専用のコードを整理する (ADR-253、P2C-3)
- [x] `docker/Dockerfile.macos` (cargo-zigbuild、universal2)・`scripts/build-cross.sh`・`scripts/check-cross-artifacts.py` (P2C-3)
- [x] CI のクロスビルドのジョブ (制御行 `ci-cross`、ADR-254、P2C-3)
- [x] Docker でのランタイム (`libcirka_rt.a`) のビルド (`docker/Dockerfile.macos` の `BUILD_RUNTIME`、`scripts/build-cross.sh macos --runtime`)
- [x] 遠隔でのテスト実行 (P2C-4)

## 受け入れ条件

- [x] 遠隔の macOS で run テストの主要部が通る
- [x] テストを追加し `scripts/ci.sh` が通る

## メモ

### 第 1 段: オブジェクトのクロスコンパイル (2026-12-24、P2C-2 の 1 回目)

- ターゲットの表は 4 つ: x86_64-unknown-linux-gnu (既定)・x86_64-apple-darwin・aarch64-apple-darwin・x86_64-pc-windows-msvc。
  データレイアウトは LLVM の `llvm/lib/TargetParser/TargetDataLayout.cpp` から写し、`tests/targets.rs` の
  `data_layouts_are_those_of_clang` が clang の出力と比べる。
- 既定のターゲットの IR はバイト単位で変えない (単体テスト `linux_ir_is_unchanged`)。x86_64-apple-darwin の IR は先頭の 2 行のほかは
  Linux と同じ (`intel_macos_code_is_that_of_linux`)。
- x86_64-apple-darwin は System V なので、Linux で生成できるものはすべて生成できる (CI の掃引で拒否 0 件を確かめる)。
- aarch64-apple-darwin の制限 (診断で止める):
  - C の構造体・共用体の値渡しと値返し (FFI は System V の分類で下ろしている。AAPCS64 では HFA、16 バイトを超えるものの参照渡し、
    `sret` の X8 が違う)。
  - C のコールバック (ランタイムのスタブは R10 で環境を渡す。AArch64 の `nest` のレジスタ X18 は Apple が予約している)。
- Apple の AArch64 では、小さな整数の引数を呼ぶ側が 32 ビットに拡張する。`signext`/`zeroext` は System V と同じく付ける。
- TLS の宣言 (`@cirka_tls_block`、`localexec`) は変えていない。Mach-O でもオブジェクトにはなる (LLVM が TLV に下ろす) が、
  リンクには第 2 段のランタイムが要る。既定以外のターゲットのリンクは誤りにした (`pipeline::check_linkable`)。
- `cirka-bindgen` は C ヘッダをホスト (Linux) の型の大きさで読む。macOS では `long` も 64 ビットなので差はないが、
  ターゲットを渡すのは第 2 段以降。
- キャッシュのキー: これまでターゲットはキー (`cache.rs::key_text`) になかった。IR はコード生成の固定のトリプルで、`CIRKA_TARGET` は
  キャッシュの後 (リンク) でしか読まれなかったので、潜在的な不具合ではなかった。この作業で IR がターゲットを名指すようになったため、
  `Options::target` と `CIRKA_TARGET` の値をキーに入れた。
- CI の掃引 (`run_tests_compile_to_objects_for_each_target`) は、`tests/cirkalang/run`・`tests/achc/run`・`tests/core/run` の各プログラムの
  MIR を一度作り、ターゲットごとに `emit_for` の IR を `clang --target=<triple> -Wno-override-module -O1 -c` でオブジェクトにする。
  件数 (オブジェクト・拒否) は CI のログの `[targets-sweep]` の行に出る。

### 第 1 段の修正 (2026-12-24、P2C-2 の 1b 回目)

- aarch64-apple-darwin のすべての関数に `"frame-pointer"="non-leaf"` を付けた (Apple の arm64 の ABI は X29 に有効なフレーム
  レコードを求める。clang と同じ)。
- ADR-242 の根拠を直した: clang は IR の入力ではモジュールのデータレイアウトを対象のもので上書きするので、表の誤りは
  `data_layouts_are_those_of_clang` だけが見つける。
- `CIRKA_TARGET` は既定のトリプルの別の綴り (`x86_64-pc-linux-gnu`・`x86_64-linux-gnu`・`x86_64-unknown-linux`) を受け付ける。
  表にないものは誤りのまま。
- 既定のターゲットの IR を見本のモジュール 5 つ (`crates/cirka-codegen-llvm/tests/golden/*.ll`) で固定した。ファイルは CI の bless で作る。
- 掃引は、aarch64-apple-darwin でデバッグのランタイムとアンワインドのモード (`--runtime=debug --unwind`) の IR もオブジェクトにする。
- `Unsupported` の診断は、プログラムの誤りではなくこのターゲットでのコード生成の制限だと明記する (MIR には位置がない)。
  `addr` (アドレスだけ) の `extern` は、集成体の署名でも拒まない (呼び出しを作らない)。

### P2C-3: クロスビルド (ADR-252〜254)

- ビルドの方法を改めた。macOS ホストでネイティブにビルドせず、Docker で cargo-zigbuild を使って universal2 の `cirka`・`achc` を作る。ホストには実行ファイルと、`scripts/remote.sh` が同期した `lib/` を置く。理由と代わりの手段は [15-gpu-and-remote.md](../../design/15-gpu-and-remote.md) §3.2。
- `docker/Dockerfile.macos` のランタイムのステージ (`libcirka_rt.a`) は `BUILD_RUNTIME=0` で無効にしてある。P2C-2 の 2 回目 (ランタイムの移植) の後、`scripts/build-cross.sh macos --runtime` で有効にし、フラグ (`RUNTIME_RUSTFLAGS`) を `scripts/build-runtime.sh` に合わせる。
- 標準ライブラリの場所は、ビルドしたソースの場所がなければ、実行ファイルと現在のディレクトリの祖先から `lib/cirkalang`・`lib/cirka-base` を探す (`cirka_driver::config::dir_in_checkout`)。`CIRKA_LIB_DIR`・`ACHC_LIB_DIR` で指定もできる。
- macOS で動かないもの: arm64 のインタプリタの C 関数の呼び出し (BUG-0166)。インタプリタの OS 層は macOS の値に直したが、動かして確かめていない部分が残る (BUG-0169)。ランタイムの移植が終わるまで、ネイティブの実行ファイル (`run`・`build`) も動かない。
- CI の結果 (実行 51682607236): クロスビルドは通り、`cirka`・`achc` は fat の Mach-O (arm64・x86_64)。arm64 のスライスは Zig のリンカが ad hoc に署名する。`scripts/check-cross-artifacts.py` は arm64 のスライスの `LC_CODE_SIGNATURE` を要求する。
- **ランタイムのライブラリは、CI でまだビルドも検査もしない** (`--runtime` を付けない)。P2C-2 の 2 回目 (macOS は 2a、Windows は 2b) でランタイムの移植が入ってから有効にする。

### 第 2 段 (2026-12-25、P2C-2 の 2a 回目): プラットフォーム層と macOS の核

- 構成と方針は 05-runtime.md §12 と ADR-258〜262 に書いた。Linux の振る舞いは変えない (生のシステムコール・glibc の配置・リンク行・IR)。
- macOS の値は SDK のヘッダの値を記憶から書いた。ヘッダと突き合わせられなかったもの (遠隔の確認で見る):
  `pthread_mutex_t`・`pthread_cond_t` の初期値の署名 (0x32AAABA7・0x3CB0B1BB)、`SO_NOSIGPIPE` (0x1022)、`SO_ERROR` (0x1007)、
  `SO_REUSEPORT` (0x200)、`MSG_DONTWAIT` (0x80)、`_SC_NPROCESSORS_ONLN` (58)、`CLOCK_MONOTONIC` (6)、`RLIMIT_NOFILE` (8)、
  `SS_DISABLE` (4)、`siginfo_t` の配置 (104 バイト)、`stat` (144) と `dirent` (1048、名前は 21 バイト目) の配置、errno の表 (36〜106)。
  構造体の大きさとオフセットは `const` の検査で固めたが、検査の数そのものも同じ記憶による。
- 判断 (brief の外): errno を Linux の番号に写す (ADR-259。brief は macOS の文の表を挙げていた)。シグナルの番号は OS のままにし、
  プログラムの見え方の違いを BUG-0160 に起票した。`sigtimedwait` は時間 0 と無限の待ちだけを `sigpending`・`sigwait` で作った。
- 単体テスト: `tls::tests::block_size` (624、コード生成の `TLS_BLOCK_SIZE` と同じ)、コード生成の
  `the_module_defines_the_thread_block_outside_linux`、`target::host_tests::host_target_is_the_machines`、ドライバの
  `other_targets_do_not_link_yet` をホストに相対にした。macOS の構造体は `const` の検査。
- Apple の clang 17 (LLVM 19 系) で読めない IR の構文を生成器から探した (`captures(`・`samesign`・`initializes(`・GEP と `trunc` の
  `nuw`/`nusw`・`range(`・`nneg`・`disjoint`・`memory(`・`nofpclass`・`dead_on_unwind`・`writable`・`noalias.addrspace` など): どれも出していない。
  出すのは不透明なポインタ (LLVM 15)・`llvm.threadlocal.address` (16)・`tailcc`/`musttail`・`hot`/`cold`・`"frame-pointer"`・`!prof`
  など LLVM 17 以前のものだけ。データレイアウトの `Fn32` と `i128:128` は新しい clang の値で、LLVM 19 は読めるが自分の値で上書きする
  (`-Wno-override-module`)。この回では何も変えず、遠隔の確認で実際に見る。
- 遠隔の確認の手順 (Mac、`scripts/remote.sh`): ツールチェーンのネイティブのビルド、`scripts/build-runtime.sh`、`cargo test -p cirka-runtime`、
  `cirka run` で 2〜3 のプログラム (CirkaLang の fib・adt、aCHC の fact)。`CIRKA_CLANG=clang` (Apple の clang)。

### 第 2 段 (2026-12-25、P2C-2 の 2a-2 回目): レビューの修正と kqueue

- レビューの修正 (ADR-268): 生成コードが `cirka_errno` を直接読むのは Linux だけ (macOS では C の errno が OS の番号なので、
  直接読むと EAGAIN が 35 と 11 に揺れた)。子は `POSIX_SPAWN_CLOEXEC_DEFAULT` で起こし、そのまま渡す 0〜2 を
  `posix_spawn_file_actions_addinherit_np` で名指す。`cirka_fd_limit_raise` は `OPEN_MAX` まで。ドライバのランタイムの `RUSTFLAGS` は
  build-runtime.sh と同じく OS ごと。AArch64 の `call_on_stack` に自分の SAFETY の注釈。
- 時間 0 の `sigtimedwait` を `sigpending`・`sigwait` で作っていたのをやめ、`EVFILT_SIGNAL` の kqueue を先に作る形にした (ADR-269)。
  `communicate` は `F_SETNOSIGPIPE`。
- イベントループのバックエンドを `poller.rs` に分け、macOS は kqueue (ADR-270、05 §12)。ループで受けるシグナルは kqueue の
  `EVFILT_SIGNAL` で、ブロックしたまま (brief の案 (a))。子の待ちはライブラリが `waitpid` で待つので kqueue は要らない
  (brief は os.rs が子を `sigtimedwait` で待つと見ていたが、使っていたのは `communicate` の SIGPIPE とシグナルの待ちだけ)。
- `cirka_fd_handle` は macOS でソケットに `SO_NOSIGPIPE` を付ける (ランタイムが作っていないソケットへの送信で SIGPIPE が出ないように)。
- テスト: `poller::tests` (kqueue のイベントの写しと `dispatch` の不変条件、どの OS でも動く)、`net::limit_tests::fd_limit_is_clamped`、
  コード生成の `errno_is_read_inline_only_on_linux`、ドライバの `runtime_flags_are_those_of_the_build_script` に macOS の行。
  evloop・net・os のテストのモジュールを macOS でも動かす (os のテストはシグナルの番号を `sys` から取る)。
- 確かめきれていないこと (Mac の結果で見る): kqueue の記述子を別の kqueue の `EVFILT_READ` で待てること (シグナルの記述子)、
  `EV_ADD` が登録済みのフィルタの今の状態を報告すること (問い直し)、`EVFILT_WRITE` を持たない記述子の `EV_RECEIPT` の結果。
- レビューの 5 (スレッドのブロックの整列): Mac の結果を待たずに直した (Linux 以外では `align_of::<Tls>()` を確かめる。どちらの結果でも成り立つ)。

### 第 3 段 (2026-12-25、P2C-2 の 2a-3 回目): レビューと Mac での初の実行の修正

- `rust-toolchain.toml` の `targets` はホストの x86_64-unknown-linux-gnu だけにした (ADR-262)。rustup は tree の中で cargo を
  動かすたびに書かれたターゲットを入れるので、`cargo fmt` だけで 3 つの標準ライブラリ (約 410 MB) を落としていた。ほかのトリプル向けの
  コンパイルは自分で `rustup target add` する: Docker の像、`scripts/ci.sh runtime-targets`、`scripts/build-runtime.sh --target`。
- errno (ADR-273、BUG-0170・0171): 写しをすべての値の置換にした。前の逆写しは 0 を 67 にしたので、成功の後の errno が 1067 になり、
  std_stdin と、errno 0 で終わりや空を示す net_tcp (止まる)・net_recv_empty (空のデータグラムが誤り) が落ちたと考える。テストの
  コールバックの表明は `crate::guard` で記録し、テストの終わりに落とす (バイナリを止めない)。
- Apple の clang (ADR-274、BUG-0172): `-Xclang -fno-split-cold-code` を Apple の clang だけに付ける。macOS のトリプルは
  `arm64-apple-macosx11.0.0`・`x86_64-apple-macosx11.0.0` (`Target::llvm_triple`、展開先 macOS 11.0)。
- kqueue の写し (ADR-275、BUG-0180): 記述子の種類で epoll と同じものを出す。通常のファイルは `EPERM`。レビューの C・D・F と
  待ちの 8 KiB の初期化をなくすこと、シグナルの登録を 1 回の `kevent` にまとめることも直した。kqueue の寿命 (受け箱の最後の参照で閉じる) は
  Linux の eventfd と同じなので変えていない。
- シグナル (ADR-273、BUG-0181): `sigpending` で決めず、報告された `s` を `{s}` の `sigwait` で取る (xnu の kern_sig.c で `__sigwait` が
  すべてのスレッドの保留を取ることを確かめた)。開始時の保留は `EVFILT_USER` で報告する (E)。限界は 05 §12 (G を含む)。
- libm_link と run 1 のランタイムのテスト 3 つ (BUG-0182): libm_link の期待の出力は bless が要る。
- Mac で見るテスト: `evloop::tests::{a_watch_runs_once_per_readiness, a_pipe_without_readers_fails_its_writer,
  a_socket_shut_down_for_writing_stays_writable, a_socket_whose_peer_ended_is_readable, a_regular_file_cannot_be_watched,
  dev_null_is_refused_or_ready_at_once}`、`os::tests::{a_signal_sent_to_the_process_reaches_a_waiting_thread,
  a_signal_pending_at_the_start_is_read_once, a_closed_standard_stream_is_not_inherited, signals_waited_for_and_read_from_a_descriptor}`、
  `tls::tests::errno_reads_back_what_was_set`、実行テストの v002/std_stdin・v002/vec・v005/net_tcp・v007/net_recv_empty・v006/libm_link。

### 第 4 段 (2026-12-25、P2C-2 の 2a-4 回目): 追いのレビューと Mac での 3 回目の実行の修正

- libm_link (BUG-0182): 12 桁に丸めると glibc の `3.0000000000000004` と compiler-builtins の写しの `3` が同じに出て、BUG-0028 の
  回帰を Linux でも見逃した。元の文と Linux の `.stdout` に戻し、CirkaLang の実行テストに OS ごとの期待の出力 `<名前>.<os>.stdout`
  (`.exitcode`) を加えた (`Case::expect_file`、10-testing.md §1)。`libm_link.macos.stdout` は Apple の `3`。Mac の手順も同じ規則で読む。
- シグナル (ADR-276、BUG-0181、レビューの小 1・2・4): kqueue を作ってから開始時の保留を見る。報告されたシグナルは動作を一度 `SIG_IGN`
  にして戻して取る (待たない)。knote は消さない。既定で無視するシグナルは見ている間だけ何もしないハンドラを入れる。
- errno (ADR-277、BUG-0170、小 3): Darwin の `ENOTSUP` (45) を Linux の 95 に、`EOPNOTSUPP` (102) を 1102 にした。
- `/dev/null` (BUG-0180): 指示は「Linux の epoll は `/dev/null` を受け付ける」としていたが、Linux の epoll は `EPERM` で断る
  (テストは前から Linux で `EPERM` を求めて通っている)。Linux に合わせるという決定に従い、kqueue の `EINVAL` を `EPERM` にした。
  いつも準備済みの見張りにはしていない。
- データグラム (BUG-0180): ランタイムに `MSG_TRUNC` などの大きさの調べはない。XNU のループバックで遅れて届くと見て、テストが `poll` で待つ。
- extern_nullable (BUG-0182): `setvbuf` で全バッファにした。
- 細かい指摘: 標準の流れを閉じるテストは子でだけ閉じる。fork のテストは眠りに頼らない。テストの guard は走っているコールバックを数え、
  テストの後のコールバックの失敗を次のテストが黙って消さない。`poller.rs` の kqueue の種類の注。
- Mac で見るテスト: `os::tests::{a_signal_sent_twice_is_read_once_and_again_after_the_read,
  a_signal_pending_at_the_start_then_sent_is_read_twice, a_watched_signal_ignored_by_default_stays_pending,
  a_signal_pending_at_the_start_is_read_once, a_signal_sent_to_the_process_reaches_a_waiting_thread,
  a_closed_standard_stream_is_not_inherited, signals_waited_for_and_read_from_a_descriptor}`、
  `evloop::tests::dev_null_is_refused_as_by_epoll`、`net::tests::datagrams_and_their_sender`、`sys::darwin_errno::tests`、
  実行テストの v006/libm_link (`.macos.stdout`) と aCHC の h4/extern_nullable。

### 第 5 段 (2026-12-25、P2C-2 の 2a-5 回目): 追いのレビューのシグナルの指摘

- 大: 取りの一時の `SIG_IGN` で、XNU が SIGCHLD の子を刈り取った (`P_NOCLDWAIT`)。既定で無視するシグナルと SIGCONT は `SIG_DFL` で取る
  (ADR-276)。SIGCHLD の旗は元のまま。もう `SIG_IGN` のものは触らない。
- 小: 開始時の `EVFILT_USER` の報告の読みも取る。SIGUSR2 のテストは fork した子で、ブロックして保留のまま読む (前は無視していて、
  取りが試されていなかった)。別のスレッドに保留のものを読みが取るテストを加えた。
- 小: 何もしないハンドラで EINTR になる待ち。`sigwait_one` をやり直すようにした (Darwin の `sigwait` は EINTR をシグナルなしの 0 にする)。
  ほかの待ちは前からやり直していた。`cirka_os_signal_action` は取りと同じ錠で変える。Linux の道は変えていない。
- Mac で見るテスト: `os::tests::{children_watched_through_sigchld_are_all_waited_for,
  a_signal_pending_at_the_start_and_sent_again_is_taken_by_the_first_read, a_read_takes_a_signal_pending_on_another_thread,
  signal_waits_go_on_while_a_handler_runs, signals_waited_for_and_read_from_a_descriptor,
  a_signal_sent_twice_is_read_once_and_again_after_the_read, a_signal_pending_at_the_start_then_sent_is_read_twice}`。

### 第 6 段 (2026-12-25、P2C-2 の 2a-6 回目): macOS の clippy と追いのレビューの小と細

- clippy: 使っていない `getpid` の宣言を消した (x86_64-apple-darwin の `-D warnings` が dead code で止まった)。ほかに macOS だけの
  コードで使われない項目はない。
- 小: fork した子のテストは、ランタイムの錠を持ったまま fork する (`fork_with_runtime_locks`)。順はシグナルの動作の錠 (`ACTIONS`、macOS)、
  デバッグランタイムの一覧の錠 (`LOCK`、`debug-rt`)、ヒープの錠 (`HEAP_LOCK`)。どれもほかの錠の中では取らないので、決まった順で
  止まらない。親と子がそれぞれ外す。前はテストの錠を取らないテストのスレッドがヒープの錠を持つ間に fork すると、子が `alarm` まで回った。
  子が panic したら、その文を記述子 2 に直接書いて `_exit(1)` する (前はハーネスの捕まえた出力と一緒に失われた)。
  `a_closed_standard_stream_is_not_inherited` と `a_signal_sent_to_the_process_reaches_a_waiting_thread` も同じ fork にした。
- 小: Linux だけのテスト `a_signal_raised_after_the_start_is_read_on_linux` を戻した (開始の後に `raise` したスレッドへのシグナルを
  記述子で読む。どのテストも fork した子で `kill` するようになって、これを試すものがなくなっていた)。
- 小・細: 読みの取りが別のスレッドへの `raise`・`pthread_kill` の保留も消すこと、`SIG_IGN` でブロックされた SIGCONT が XNU で保留に
  残ることを 05 §12 の限界に書いた。SIGCHLD のテストは読み手のスレッドが休まず読む間に 10 回 32 個の子を終わらせ、`true` と `false` の
  状態をそれぞれの `waitpid` で見る。`keep_pending` の古い注釈 (「動かない」) を直した。
- ランタイムの Linux の道は変えていない。変えた Linux のテスト: `children_watched_through_sigchld_are_all_waited_for` (書き直し)、
  `a_closed_standard_stream_is_not_inherited` と `in_child` を使うテスト (fork の仕方)、`a_signal_raised_after_the_start_is_read_on_linux` (新規)。

### 第 7 段 (2026-12-25、P2C-2 の 2b 回目): Docker のランタイムと、Mac のテストの一覧とランナー (ADR-286)

- 判断 (ADR-286): Mac は Docker でクロスビルドしたツールチェーン (universal2 の `cirka`・`achc` と、同じビルドのランタイムのアーカイブ) で、
  Apple の clang を使って **Mac の上でネイティブにビルドして** 動かす。Mac で Rust はビルドしない。Apple の clang が読めない IR は、
  失敗にして報告する (飛ばさない)。飛ばすのは codegen が AArch64 で断るもの (`check_target`) だけ。
- Docker のランタイム: `docker/Dockerfile.macos` の `BUILD_RUNTIME` のステージを有効にした (`scripts/build-cross.sh macos --runtime`)。
  aarch64-apple-darwin と x86_64-apple-darwin のそれぞれで release と debug (`--features debug-rt`) を、`scripts/build-runtime.sh --target` と同じフラグ
  (空。`RUSTFLAGS=""`) で、別々のターゲットのディレクトリに作り、`rt/<triple>/libcirka_rt.a` と `rt/<triple>/debug/libcirka_rt.a` に置く
  (ドライバが `$CIRKA_RUNTIME_DIR/libcirka_rt.a` と `debug/` を探す配置)。使われていなかった `RUNTIME_RUSTFLAGS` の引数はなくした。
- 検査: `check-cross-artifacts.py` は macOS のアーカイブの各メンバーを読む (BSD の `ar` の `#1/N` の名前。目次 `__.SYMDEF*` はレビューの後で読むようにした)。
  64 ビットの Mach-O のオブジェクト (`MH_OBJECT`) で、CPU が triple のもの (arm64 0x0100000C、x86_64 0x01000007)、ELF・COFF・ビットコードがないこと。
  `--runtime` は 2 つの triple の release と debug の 4 つを求める。`--self-test` にも足した。
- CI: **制御行は `ci-cross: macos-runtime`** (`all` に入らない。`macos` と並べると `macos-runtime` の 1 つだけ。上限 120 分。`ci-cross: macos` は
  ツールチェーンだけで、前と同じ)。行列に `runtime` の列を足し、ジョブが `--runtime` を build-cross.sh と検査に渡す。ジョブの数の規則は変えていない
  (クロスのジョブは 1 つ。レーンあたり 3 まで)。成果物は `cross-macos` (`rt/` を含む)。`plan` の出力の変更に合わせ、`tests/cross_build.rs` を足した。
- 一覧 `tests/cirkalang/macos-smoke.txt`: 59 のプログラム。Windows の 30 に、ソケット・イベントループ (`v005/async`・`async_task`・`http_echo`・`net_tcp`・
  `net_udp`、`v007/net_recv_empty`)、セッション (`v007/session`・`session_fork`)、配列・文字列・C の呼び出し (libc の `v002/ffi_libc`、システムの zlib の
  `v006/zlib`、`storable`・`uarray_ptr`・`io_after_case`) などを足した。プロセスとシグナルの run テストは `v005/os_tool` だけで、`/tmp` に書くので
  入れていない (ランタイムの単体テストが Mac で動かす)。外した分類とプログラム名はファイルの先頭に書いた。期待する出力は、ハーネスと同じく
  `<名前>.macos.stdout` を先に読む (`v006/libm_link` に既にある)。
- ランナー `scripts/mac-run-tests.sh` (POSIX sh): 15-gpu-and-remote.md §3.2.5。各プログラムを release と debug でビルドして動かし、バイトごとに比べ、
  デバッグのランタイムの漏れの報告を失敗にする。ビルドの失敗は失敗、`check_target` の診断だけ飛ばし。結果は `<WORK>/results/`。時間の上限は perl の監視
  (SIGKILL)。`tests/cross_build.rs` が、Linux の `sh` で偽の `cirka`・`clang` を使って動かし、数え方・飛ばし・失敗・タイムアウト・ガードを確かめる。
- 確かめていないこと (Mac の結果で見る): Docker での `cargo zigbuild` の staticlib のビルド (zig が C の部分を作るので、CI の `macos-runtime` で見る)、
  Rust の staticlib のメンバーの名前の形 (`#1/N`) が検査の読みと合うこと、Apple の clang が生成する IR を全部読むこと、`-lz` のリンク (zlib)、
  `v006/storable`・`v007/string_search_paths`・`v005/http_echo` の Mac での結果、`perl` の監視が Mac で働くこと。
- Mac の実行の手順 (主セッションが行う): 15-gpu-and-remote.md §3.2.5 の最後の 5 行。「Docker でのランタイム (`libcirka_rt.a`) のビルド」の印は、
  CI が `ci-cross: macos-runtime` で作った後に付ける。「遠隔でのテスト実行」と受け入れ条件は Mac の結果の後に付ける。
- 2026-12-25 第 2b ラウンドの独立レビュー: 阻むものはなし。大 1 件と小 1 件を直した。
  - 大: ランナーが、終了コードが 0 でないプログラム (`v001/panic`・`v001/exit`・`v002/array_bounds`) の漏れの報告を失敗にしていた。
    ハーネスは `want_code == 0 || orderly` のときだけ漏れを見て、解釈器なしでは終了コード 0 だけを orderly とする (tests/cirkalang.rs)。
    ランナーも、期待する終了コードが 0 のときだけ見る。
  - 小: 監視は直接の子だけを止めていた。ビルドが時間切れになると clang・ld が残る。子を自分のプロセスグループで動かし、グループごと止める
    (監視が HUP・INT・TERM を受けたときも)。
  - `tests/cross_build.rs` に、終了コード 1 で漏れを報告するプログラム (通る) と、時間切れのプログラムの子が残らないことの試験を足した。
    ホストの `sh` (dash) と `bash --posix` で、偽の `cirka` と同じ手順を動かして確かめた (29 件: 11 通過・16 失敗・2 飛ばし、子は残らない)。
  - 小: アーカイブの検査は、オブジェクトが 1 つでも通っていた。目次 (`__.SYMDEF`・`__.SYMDEF SORTED`・`__.SYMDEF_64`、LLVM と Apple の ranlib の
    リトルエンディアンの形) を読み、ランタイムの入口 `_main`・`_cirka_panic` があることを求める (目次のないアーカイブは ld64 がリンクできない)。
    自己試験と `tests/cross_build.rs` に、目次のないもの・入口のないもの・切れた目次の場合を足した。本物のアーカイブでの確かめは CI の
    `macos-runtime` (検査が落ちても成果物は上がる)。
- 2026-12-25 Mac での初の実行 (第 2b ラウンド、arm64、CI の実行 51766663532 の成果物、ランナーとリストは bf22954a): 118 のビルドが
  すべて `achc: unsupported input file` で失敗した (0 通過)。universal2 の `cirka` と `achc` の arm64 のスライスが入れ替わっていた (BUG-0203)。
  `Dockerfile.macos` を 1 回 1 パッケージにし、検査にスライスのプログラムの確認を足した。CI で作り直した成果物で Mac の実行をやり直す。
  - 同じ成果物で、新しい目次の検査は 4 つのアーカイブを通した (rustc は `__.SYMDEF` を書き、1388 の名前に `_main`・`_cirka_panic` がある)。
- 2026-12-25 Mac での 2 回目の実行 (第 2b ラウンド、BUG-0203 の修正後): CI の実行 51776554897 (a9051907、`ci-cross: macos-runtime`) の
  成果物 (universal2 の `cirka`・`achc`、両ターゲットの release・debug のランタイム。`check-cross-artifacts.py` を通る) と、ランナー・一覧
  (8d9a8366) で、arm64 の Mac で `tests/cirkalang/macos-smoke.txt` の 59 のプログラムを release と debug (リークの検査あり) のランタイムで
  ビルドして動かし、118 実行・118 通過・0 失敗・0 飛ばし (79 秒)。x86_64 のスライスは検査 (CPU・ファイルの種類・使い方の文) だけで、
  Mac では動かしていない。CI: 実行 51782370151 (8d9a8366、lint・misc) 成功。ランナーの直し (フィルタを先に)・一覧の先頭の書き方・
  15-gpu-and-remote.md のループバックの書き方は 8d9a8366。feat/phase2bc に統合した (fe2475f5)。完了とする。
