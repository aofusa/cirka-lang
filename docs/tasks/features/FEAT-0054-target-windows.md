# FEAT-0054: Windows ターゲットへの移植

- 状態: done
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P2
- 依存: FEAT-0052, FEAT-0045
- 設計: [15-gpu-and-remote.md](../../design/15-gpu-and-remote.md) §3.2, [07-backend.md](../../design/07-backend.md) §6

## 概要

PE/COFF 出力 (x86_64-pc-windows-msvc) とランタイムの Win32 移植。アンワインドは当面 abort。Phase 2C でクロスコンパイルに切り替えた
(ADR-245): (1) Linux 上でのオブジェクトのクロスコンパイルと CI での確認 (第 1 段、本チケット)、(2) ランタイムの OS 層 (第 2 段、
本チケット)、(3) Docker でのツールチェーンのクロスビルド (P2C-3)、(4) 遠隔ホストでの実行の確認 (P2C-4)。
ツールチェーンは Docker でクロスビルドし (cargo-xwin、`+crt-static`)、遠隔ホストには実行ファイルを置く (ADR-252)。

## 作業内容

- [x] ターゲットの切り替え (`--target=x86_64-pc-windows-msvc`、ターゲットの表、ADR-242)
- [x] COFF のオブジェクトのクロスコンパイルと CI でのヘッダの確認 (`tests/targets.rs`)
- [x] Microsoft x64 の `tailcc` の引数のレジスタ (ADR-243)、C の小さな整数の扱い、生成できない機能の診断 (ADR-244)
- [x] コンパイラ (`cirka`・`achc`) が Windows でビルドでき、`--version`・`check`・`run --interp` が動くように、Unix 専用のコードを整理する (ADR-253、P2C-3)
- [x] `docker/Dockerfile.windows` (cargo-xwin、`+crt-static`)・`scripts/build-cross.sh`・`scripts/check-cross-artifacts.py` (P2C-3)
- [x] CI のクロスビルドのジョブ (制御行 `ci-cross`、ADR-254、P2C-3)
- [x] リンク (P2C-3 の Docker のツールチェーン。CI run 51749104791: 60 のプログラムを静的な CRT でリンクし、どれも `KERNEL32.dll` だけを import する)
- [x] VirtualAlloc・スレッド・コンソール I/O・スタックサイズ (ランタイムの OS 層、第 2 段の 1。動かしての確認は第 2 段の 2)
- [x] ソケット・イベントループ・プロセス・シグナルは FEAT-1043 に移した (このチケットの範囲外)
- [x] 遠隔でのテスト実行 (P2C-4。2026-12-25 のホストの実行: 61 件中 59 件が通り、`v006/libm_link` の 2 件は `libm_link.windows.stdout` の追加後に通る)

## 受け入れ条件

- [x] 遠隔の Windows で run テストの主要部が通る (`windows-smoke.txt` の 30 のプログラム × release・debug の 2 つのランタイム = 60 件と、ランタイムの単体テスト。含めていない分類は `windows-smoke.txt` に入れていないもの (ソケット・イベントループ・プロセス・シグナルなど、FEAT-1043))
- [x] テストを追加し `scripts/ci.sh` が通る (CI run 51749104791 の全体、2b-2b の後は run 51755509318 の lint・misc・`windows-tests`)

## メモ

### 第 1 段: オブジェクトのクロスコンパイル (2026-12-24、P2C-2 の 1 回目)

- ターゲットの表、`--target`、IR の先頭の行、CI のテストは FEAT-0053 のメモと共通。
- x86_64-pc-windows-msvc の制限 (診断で止める):
  - C の構造体・共用体の値渡しと値返し (Microsoft x64 は 1・2・4・8 バイトのものを整数のレジスタで、それ以外を参照で渡し、
    System V の分類と違う)。
  - 例外の捕捉 (アンワインドのモード: `catch`、または `--unwind`)。ランタイムは Itanium の ABI (`_Unwind_RaiseException`) で巻き戻す。
    捕捉しない例外 (中断) は使える。
- C の小さな整数 (`i8`・`i16`) には `signext`/`zeroext` を付けない (clang も付けない。呼ばれた側の結果の上位ビットは不定で、
  生成コードが自分で拡張する)。コールバックの引数も同じ。
- スカラーだけのコールバックは生成する (`nest` のレジスタは Microsoft x64 でも R10)。ランタイムのスタブの移植は第 2 段。
- `hidden` (`@cirka_tls_block`) は COFF では LLVM が無視する。TLS の宣言 (`localexec`) は変えず、オブジェクトにはなる。
- C の `long` は Windows では 32 ビット。`cirka-bindgen` はホスト (Linux) の型の大きさで読むので、Windows 向けのヘッダの取り込みは
  第 2 段以降の課題 (今は宣言を手で書く)。
- キャッシュのキー: これまでターゲットはキー (`cache.rs::key_text`) になかった。IR はコード生成の固定のトリプルで、`CIRKA_TARGET` は
  キャッシュの後 (リンク) でしか読まれなかったので、潜在的な不具合ではなかった。この作業で IR がターゲットを名指すようになったため、
  `Options::target` と `CIRKA_TARGET` の値をキーに入れた。

### 第 1 段の修正 (2026-12-24、P2C-2 の 1b 回目)

- CI (run 51677996279) で、Windows のオブジェクトが run テストの 258 件で clang-23 の `fatal error: error in backend: Can't handle
  guaranteed tail call under win64 yet` で落ちた。Microsoft x64 の `tailcc` はレジスタが 4 つしかなく、5 つ以上の引数を取る関数は
  スタック引数を取る。それより少ない引数の関数からの `musttail` は戻りアドレスを動かす必要があり、LLVM の X86 はそれを
  Win64 で生成できない。Microsoft x64 では、4 つを超える引数をいつもスレッドの領域 (`@cirka.xargs`) で渡すようにした (ADR-243)。
  どの `tailcc` 関数もスタック引数を取らない (シャドウ領域だけ)。直接・間接・クロージャの呼び出し、`cirka_apply_N`、
  コールバックのトランポリンはすべて同じ経路 (`pass_args`・`take_params`・`split_args`) を通る。macOS の 2 つのターゲットでは
  落ちたものはなかった。
- すべての関数に `uwtable` を付けた (葉でない関数には .pdata・.xdata が要る。clang と同じ)。
  → CI (run 51690872572) で aCHC の 15 のプログラムのサンクの入口が clang-23 で `Missing .seh_endepilogue` と止まったので、当面外した
  (BUG-0159、07-backend.md §6)。
- リンクの段 (P2C-3) に残す制限:
  - C のデータの `extern` (`@sym = external global`) に `dllimport` を付けていない。MSVC の link.exe は DLL のデータを自動では
    取り込めない。DLL のデータを使うには `dllimport` (`__imp_` 経由) が要る。
  - `tests/core/run/c_ffi.core` は `labs` を `i64` で宣言しているが、Windows の `long` は 32 ビット。オブジェクトには影響しないが、
    リンクして動かすときは `i32` の宣言が要る (`cirka-bindgen` もホストの型の大きさで読む)。
- `run --interp --target=…` は誤りにした (`--interp` はこの機械で実行するので、ターゲットは無視されていた)。

### P2C-3: クロスビルド (ADR-252〜254)

- ビルドの方法を改めた。Windows ホストにはクロスビルドした `cirka.exe`・`achc.exe` を置く (ホストに clang も Rust も要らない)。理由は [15-gpu-and-remote.md](../../design/15-gpu-and-remote.md) §3.2。
- `+crt-static` で C ランタイムを静的にリンクし、`VCRUNTIME140.dll` に依存しない。`scripts/check-cross-artifacts.py` が import の表を見て確かめる。
- `docker/Dockerfile.windows` のランタイムのステージ (`cirka_rt.lib`) は `BUILD_RUNTIME=0` で無効にしてある。P2C-2 の 2 回目の後、`scripts/build-cross.sh windows --runtime` で有効にし、フラグ (`RUNTIME_RUSTFLAGS`) を合わせる。
- Windows で動かないもの (実行時に「対応していない」と報告する): インタプリタの C 関数の呼び出しと OS 層 (ディレクトリ・作業ディレクトリ・ホスト名・子プロセス、BUG-0165)、`bindgen` の libclang。ネイティブの実行ファイルは、ランタイムの移植と、clang のあるホストでのリンクが要る (ホストに clang がない)。
- CI の結果 (実行 51682607236): クロスビルドは通り、`cirka.exe`・`achc.exe` は x86-64 のコンソールの PE で、C ランタイムの DLL を import しない。リンクの LNK4099 の警告は `/ignore:4099` で消す。
- **ランタイムのライブラリは、CI でまだビルドも検査もしない** (`--runtime` を付けない)。P2C-2 の 2 回目 (macOS は 2a、Windows は 2b) でランタイムの移植が入ってから有効にする。

### 第 2 段の 1: ランタイムの OS 層 (2026-12-25、P2C-2 の 2b-1 回目)

- `cirka-runtime` が `x86_64-pc-windows-msvc` に release と debug-rt でコンパイルできるようにした (CI の `runtime-targets` に
  clippy `-D warnings` とビルドを足した)。設計は 05-runtime.md §12.1、ADR-278〜280。
- `sys/windows.rs`: UCRT と kernel32・bcrypt を手で宣言した POSIX の形の見かけ。メモリ (`VirtualAlloc`、コミットする)、スレッド
  (`CreateThread`、スタックの保証 64 KiB)、`SRWLOCK`・`CONDITION_VARIABLE`、UCRT の記述子と UTF-16 のパス、コンソールへの
  `WriteConsoleW`、UTF-8 の引数と環境、時計、`BCryptGenRandom`、中断の 134。移植していないもの (ソケット・イベントループ・プロセス・
  シグナル・捕捉) は同じ名前の代わりの関数が `unsupported` で終える (FEAT-1043)。
- `sys/windows_errno.rs` (UCRT の errno の置換、Win32 のエラーの表) と `sys/windows_util.rs` (UTF-8/16、コマンドラインの分割、
  時計の算術) はどの OS でもコンパイルし、単体テストは Linux で回る。
- `start.rs` (引数・エラーモード・ベクタ化例外ハンドラ・未処理の例外のフィルタ)、`exception.rs` (Microsoft x64 の `call_on_stack`、
  Windows の `cirka_personality` は `unsupported`)、`callback.rs` (COFF のスタブ)、`poller.rs` (`poller/windows.rs`)、`os.rs`
  (`signalfd_read` を代わりの関数から取り、`open` に 3 つ目の引数) を変えた。Linux と macOS の動作と IR は変えていない。
- `mmap` の使い方と大きさ (Windows は過剰コミットしない): 割り当て器の領域 64 GiB〜1 GiB (`MAP_NORESERVE`)、例外のフックのスタック
  (スレッドのスタック + 64 KiB、既定でメイン 512 MiB・`spawn` 64 MiB、`MAP_NORESERVE`)、ファイルの写像 (ファイルの大きさ、読むだけ)。
  256 MiB を超える `MAP_NORESERVE` は断るので、割り当て器は `malloc` の様式になり、メインのスレッドの例外のフックはその場で走る。
  一部だけを外す呼び出しはない。遅延コミットは設計していない。
- 決めたこと: パニック (内部の誤り) は Linux と同じ 3 のまま (134 は `sys::abort` の経路)。スレッドのブロックはランタイムに定義せず
  (ADR-260 のとおり生成コードが定義する)、TLS のディレクトリは MSVC の CRT が与える。`fcntl` は C の可変長引数の宣言にし、
  記号を `global_asm!` の跳び先 (`unsupported`) に向けた (Rust は可変長引数の関数を定義できない)。
- ランタイムにビルドスクリプトはなく、C を Windows 向けにコンパイルするものはない。
- 残り (第 2 段の 2): ドライバのリンク (lld-link と P2C-3 の CRT・SDK、kernel32.lib・bcrypt.lib)、遠隔での実行、
  `windows_*` のテストを遠隔で回すこと。

### 第 2 段の 1b: 独立したレビューの指摘 (2026-12-25、P2C-2 の 2b-1b 回目)

- 重大 1 件・軽微 4 件・細かい点 4 件をすべて直した。設計は 05-runtime.md §12.1、ADR-282。
- テストのハーネスでは不正な引数のハンドラがなく、記述子を 2 度閉じるテストがテストのバイナリごと落ちていた。プロセスの設定を
  `sys::process_setup` (一度だけ) に分け、`windows_*` のテストが最初に呼び、記述子を使うものは `test_lock` を取る。
- 例外のフックは Windows ではファイバーで走る (ADR-282)。Windows の `call_on_stack` は消した。
- `open` は `CreateFileW` (読み・書き・削除を共有) と `_open_osfhandle` にし、開いたファイルと写したファイルの `unlink`・`rename` が
  成功する。標準出力・標準エラーがコンソールかどうかは最初の使用で一度だけ決める。コンソールの標準入力の `\r\n` は限界として
  書き、FEAT-1043 に足した。
- `opendir` は `calloc`、`getcwd`・`gethostname` は呼び手のバッファを先に 0 にする。Windows ではシグナルのスタックを取らない。
  プロセッサの数はアフィニティのマスクのビットの数 (`GetSystemInfo` に縮退)。
- Unix の API を使う単体テストのモジュール (`tests.rs` と `guard`、`io`・`os`・`poller`・`net`・`evloop`) を `cfg(all(test, unix))` で
  Windows のテストのビルドから外し、CI に `--tests` を付けた Windows の clippy を足した。
- 割り当て器が Windows で `malloc` に落ちることを性能の限界として書き、FEAT-1044 (予約して伸びるにつれてコミットする領域) を起票した。
- 第 2 段の 2 の最初の遠隔の実行で見るテスト: `windows_process_setup_is_idempotent_and_keeps_bad_descriptors_errors`、
  `windows_files_write_read_and_stat`、`windows_open_and_mapped_files_can_be_renamed_and_removed`、
  `windows_a_raise_near_the_end_of_the_stack_reports_through_the_hook` (`exception.rs`)。

### 第 2 段の 2a: Docker でのリンクとテストのバイナリ (2026-12-25、P2C-2 の 2b-2a 回目)

- ドライバのリンク (07-backend.md §4.2、ADR-283): `CIRKA_WINDOWS_SDK_DIR` (xwin の配置の CRT と SDK) があれば、Linux の上で
  `clang --target=x86_64-pc-windows-msvc -fuse-ld=lld` (lld-link) でリンクする。ランタイムは `$CIRKA_RUNTIME_DIR/x86_64-pc-windows-msvc/{,debug/}cirka_rt.lib`。
  `--runtime=tsan` は診断。Linux の行と IR は変えていない。
- CRT: 静的な CRT (libcmt・libvcruntime・libucrt) だけ。ランタイムは no_std の staticlib なので、rustc は `+crt-static` のあるなしに
  かかわらず CRT の `/DEFAULTLIB` を書かない。リンクの行が CRT を名指し、DLL 版とデバッグ版の CRT を `/nodefaultlib:` で断るので、
  LNK4098 も 2 つ目の CRT も起きない。ランタイムはイメージの `+crt-static` で作る。
- ライブラリの順序: lld-link は先にあるライブラリから記号を取るので、UCRT をランタイムより前に置き、compiler-builtins の数学関数ではなく
  UCRT のものを使う (BUG-0028 と同じ考え)。CI で `v006/libm_link` の出力が glibc と違えば `libm_link.windows.stdout` を足す。
- スタック: `/stack:` は既定 (1 MiB) のまま。プログラムはランタイムが `CreateThread` で作るスレッド (`CIRKA_STACK_SIZE`、512 MiB の予約) で走り、
  最初のスレッドは待つだけ。例外のフックのファイバー (ADR-282) もスレッドのスタックの大きさから予約する。
- 出力の名前: `-o` がなければ `<stem>.exe`、`-o` はそのまま。`run`・`test` は Linux の上の Windows のターゲットを誤りにする。
- FFI の引数はそのまま clang に渡し (`-l` は `.lib`、`-L` は `-libpath:`)、Linux の `-lm`・`-lpthread`・`-ldl`・`-lc` は落とす。
- `docker/Dockerfile.windows`: ランタイムのステージを有効にし (release と debug)、`check-cross-artifacts.py` が `.lib` の COFF の
  オブジェクトの machine を見る。`tests` のステージ (`build-cross.sh windows --tests`) が、LLVM 23 の clang・lld を apt.llvm.org から入れ、
  Linux の `cirka` で `tests/cirkalang/windows-smoke.txt` の 30 のプログラムを release と debug でリンクし、`cargo xwin test --no-run` の
  ランタイムの単体テストと合わせて `tests-win/` に置く (ADR-284)。CI の制御行は `ci-cross: windows-tests` (成果物 `cross-windows-tests`)。
- `scripts/win-run-tests.ps1` (PowerShell 7): `tests-win/` の中だけで動かし、出力をファイルのリダイレクトでバイトのまま比べ、
  `unsupported` (FEAT-1043) は skip にする。手順は 15-gpu-and-remote.md §3.3。
- 確かめていないこと (CI のクロスのジョブで見る): lld-link の引数 (`-l` の `.lib` への変換、`/nodefaultlib`)、xwin の配置
  (`crt/lib/x86_64` などの名前と大文字小文字)、ベースイメージでの apt.llvm.org (codename と LLVM 23 の版の有無)。
  作業内容の「リンク」は、CI がプログラムをリンクしてから印を付ける。
- 残り: 遠隔での実行 (P2C-4)。`tests-win/` を Windows のホストで動かし、結果をこのメモに書く。

### 第 2 段の 2b: 2a の CI とホストの結果、レビューの指摘 (2026-12-25、P2C-2 の 2b-2b 回目)

- CI run 51749104791 (c884c27b): 緑 (cargo 1568/0/10、ハーネス 2905/0/20)。`cross (windows)` は 6 分 19 秒。60 のプログラムと `runtime-cirka_rt.exe` を作り、
  manifest.tsv は 61 件。プログラムの import は `KERNEL32.dll` だけ。ホストの実行 (`remote.sh win`): 61 件中 59 件が通り、`v006/libm_link` の 2 件
  (UCRT の `cbrt(27)` は `3`、glibc は `3.0000000000000004`) が違った。本体が `libm_link.windows.stdout` を足して 61 件が通る。ランタイムの単体テストは 62 件が通る。
- `check-cross-artifacts.py`: 禁止リストを前置詞で拡げた (大文字小文字を区別しない)。`vcruntime`・`msvcp`・`msvcr`・`concrt`・`vccorlib`・`ucrtbase` で始まる名前
  (デバッグ版と `_1`・`_threads`・`_atomic_wait` を含む)、すべての `api-ms-win-crt-*`、`msvcrt.dll`。`api-ms-win-core-*` は Windows 自身のものとして許す。
  拒んだ DLL と実行ファイルの名前を出す。`KERNEL32.dll` の import も必須 (import が空の PE は失敗)。`--self-test` を足し、cross ジョブが検査の前に走らせる。
- `docker/Dockerfile.windows`: SDK のライブラリ (kernel32・bcrypt と libcmt・libvcruntime・libucrt) を 1 つずつ確かめ、無ければ名前を出して失敗する。
- CI の成果物: テストをビルドするとき、`cross-windows` から `tests-win/` を外した。`cross-windows-tests` がホストの実行の入力。`--tests` の検査はアップロード前のファイルに対して行う。
- `win-run-tests.ps1`: `CIRKA_LEAK_CHECK`・`CIRKA_STATS` は CirkaLang のプログラムだけに渡し、`runtime-*` には渡さない。落ちた終了コード (負、または 255 超) は
  10 進に加えて `0xC0000005` の形で理由の列に書く。引数は引用符なしで渡すので、マニフェストの引数に引用符やタブを含む行は失敗にする。
- `build-cross.sh`: `CIRKA_LLVM_VERSION` があれば (空でなければ) その版を使い、無ければ Dockerfile の `ARG LLVM_VERSION`。使う版を表示する。
- `tests/targets.rs` の `windows_executables_link_on_linux` は SDK を持つ開発者のためのテストとして残す。CI は同じ事実 (x86-64・PE32+・コンソール・C ランタイムの DLL なし) を
  cross ジョブの 30 の実際の実行ファイルで `check-cross-artifacts.py --tests` により確かめる。このためにクロスの段へ cargo のビルドは足さない。
- CI run 51755509318 (50be47c9): 緑 (lint・misc、`ci-cross: windows-tests`。`--self-test` と強めた検査が通り、`cross-windows` に `tests-win/` は入らない)。
  その成果物と新しい `win-run-tests.ps1` でホストを再実行し、61 件がすべて通った (失敗・飛ばしなし)。ランタイムの単体テストは
  `CIRKA_LEAK_CHECK`・`CIRKA_STATS` なしで 62 件が通り 1 件は無視。これで受け入れ条件がそろったので、完了とする (2026-12-25)。

### 他のチケットからのメモ

- 2026-12-25 (FEAT-0313 から): LLP64 の Windows では `long` が 4 バイトなので、`CLong`・`CULong` (今は 8 バイト) はコード生成の対応を変える必要がある。P2C-2 第 2b 回の担当 (`--emit-header` のヘッダは `sizeof(long) == 8` を確かめて止まる)。→ BUG-0200 (拒否)、FEAT-1045 (LLP64 の対応)
