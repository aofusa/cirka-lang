# BUG-0352: mingw の形のリンクで lld の警告が利用者に見えない (疑似再配置の範囲の警告を見落とし、起動時に止まりうる)

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0351 (D2) の単位 4b のレビュー (2026-12-31 の定期確認 3)
- 関連: FEAT-0351, FEAT-0347

## 現象

mingw の形 (ADR-426) で Windows 向けにリンクするとき、ドライバの `run_tool` (`crates/cirka-driver/src/native.rs`) は、ツールが成功すると標準エラーを捨てる (失敗したときだけ報告する)。lld の警告は利用者に見えない。

とくに次の筋道で、黙って起動時に止まるプログラムができうる (ソースから読んだ筋道で、試していない):

1. 利用者の FFI の C のオブジェクトが、`lgamma` か `lgammaf` を dllimport なしで参照する。
2. 固定した `libucrt.a` は、この 2 つを DATA の import (`__imp_` だけ) としてしか持たない (固定したソースの `mingw-w64-crt/lib-common/ucrtbase-common.def.in` の 2442・2443 行が `lgamma DATA`・`lgammaf DATA`)。D2 が Cephes の 10 メンバーを抜いたので、`libmingwex.a` の定義もない (23 §4.5 の決定 1)。
3. lld は自動 import の 32 ビットの疑似再配置を作り、「… is too narrow (only 32 bits wide); this can fail at runtime depending on memory layout」と警告する (`llvmorg-23.1.8` の `lld/COFF/Chunks.cpp` の 699〜702 行)。リンクは成功し、警告は捨てられる。
4. 実行時に DLL が 2 GB より遠くに置かれると、固定した mingw-w64 の `mingw-w64-crt/crt/pseudo-reloc.c` (520 行) が「%d bit pseudo relocation at %p out of range」で起動を止める。

## 期待される動作

利用者が、このリンクの警告を見る。または、この疑似再配置がリンクの誤りになる。どちらにしても、黙って起動時に止まるプログラムを作らない。

## 原因

- `run_tool` は、成功したときの標準エラーを返さない。mingw の形の 3 つの実行 (コンパイル・shim・リンク) も、msvc の形のリンクも同じ。
- 23 §4.5 の決定 1 と、同梱の変更の通知 (`dist/licenses/mingw-w64/CHANGE-NOTICE-libmingwex.a.txt`) は「lld が警告する」と書くが、その警告はドライバで止まる。

## 修正

- [x] 方針を決める (レビュー。2027-01-01 の定期確認 4 が (C) を承認。ADR-429)。
  - (A) mingw の形のリンクの標準エラーを、成功したときも警告として利用者に見せる。
  - (B) 疑似再配置を要る自動 import をリンクの誤りにする (`llvmorg-23.1.8` の lld の MinGW のドライバの `--disable-runtime-pseudo-reloc`。`lld/MinGW/Options.td` の 69 行)。先に、今の CI のプログラム (windows-mingw のジョブの 379 件) が疑似再配置を使わないことを確かめる。
  - (C) 両方。
  - 推し: (C)。(B) でこの筋道を確実に止め、(A) でほかの警告も失わない。(B) が既存のプログラムを壊すなら (A) だけにし、理由を書く。
- [x] 回帰テスト (CI で通った: 53070394747 と 53081445477): `lgamma` を dllimport なしで呼ぶ C のオブジェクトを FFI でリンクし、(A) なら警告が出る、(B) なら誤りになる (CI の windows-mingw のジョブ)。
- [x] `dist/mingw-w64-removed-members.txt` の「`lgamma` and `lgammaf` are also in libucrt.a」を、「libucrt.a には DATA の import (`__imp_` だけ) としてしかない」に直す (レビューの指摘)。
- [x] 23 §4.5 の決定 1 と同梱の変更の通知の「lld が警告する」を、直した後の動作に合わせる。

## メモ

- レビューの定期確認 3 (2026-12-31) の追加の指摘。D2 は止めず、配布 (FEAT-0347) の前に直す。
- 2027-01-01 (実装。ここでは何もビルドも実行もしていない。試験は CI が流す):
  - **(A) 警告:** `native::run_tool_said` が成功した実行の標準エラーを返し、`link_mingw` (3 回。`mingw form, run N of 3, <何>`)・`link_msvc` (`msvc form`) が `linker_said` で 1 行ごとの警告にする。`link_ir` は `Result<Vec<String>, String>`、`pipeline::link` は `Result<Vec<Diagnostic>, Vec<Diagnostic>>` を返し、`cli` が成功のあとに警告として出す (ソースの範囲なし・コードなし・終了コードは変えない。human・json とも)。失敗の道は変えない。`build_mir` (試験の道具) は警告を捨てる。**Linux と macOS のリンクも、成功したリンクの標準エラーを捨てる (今までどおり。この直しの範囲外。別の直しの候補)。**
  - **(B) 旗 (独立したコミット。外せる):** `mingw_link_commands` が `-Wl,--disable-runtime-pseudo-reloc` を `windows_ffi_args` の前に置く。lld の MinGW のドライバは対を `hasFlag(OPT_enable_runtime_pseudo_reloc, OPT_disable_runtime_pseudo_reloc, true)` で読み (`lld/MinGW/Driver.cpp` 420〜424 行)、`ArgList::hasFlag` のコメントは「両方あれば最後のものが勝つ」(`llvm/include/llvm/Option/ArgList.h`。どちらも `llvmorg-23.1.8` を取得して確かめた)。`windows_ffi_args` は `-Wl,` の引数をそのまま通す。誤りの文に `requires pseudo relocations` があれば `pseudo_reloc_help` の 1 行を足す (そのときだけ)。
  - **CI の試験:** `docker/Dockerfile.windows-mingw` の `link` のステージが `scripts/check-mingw-pseudo-reloc.sh` を流す (`tests/cirkalang/windows-link/` の `lgamma_call.c` と `pseudo_reloc.cirka`)。1 回目は追加の引数なしで `cirka build` が非 0 で終わり、標準エラーに `requires pseudo relocations` と助けの行があること。2 回目は `-Wl,--enable-runtime-pseudo-reloc` 付きで成功し、標準エラーに lld の `is too narrow` が警告としてあること。**(B) を外すなら:** 1 回目を 2 回目の期待 (旗なしで成功し、警告がある) に替える。
  - **見つけたもの (実装のときに読んだ入力):** ランタイムの `sys/windows.rs` の UCRT の宣言 (`extern "C"` の 20 個足らず) はすべて関数で、DLL のデータ (`_environ`・`_fmode` など) の宣言も `static` の外部もない。shim は自分で定義する 2 つの弱い記号だけ。コード生成の `ExternKind::Addr` の `@sym = external global i8` は利用者の FFI が関数のアドレスを取るときだけで、標準ライブラリに `lgamma`・`lgammaf` の `extern` はない。Windows 向けの `compiler_builtins` は `lgamma` を定義しない (`lgamma_r`・`lgammaf_r` だけ。nightly の `library/compiler-builtins/compiler-builtins/src/math/mod.rs` の `partial_availability`)。よって `cirka_rt.lib` は `lgamma` を満たさず、試験の C のファイルの `lgamma` は DATA の import (`__imp_lgamma`) にしか行かない。**mingw-w64 の起動のコード (`crt2.o`・`libmingw32.a`) と `libmingwex.a` の残りが疑似再配置を要するかは、ここでは読めない。CI の `windows-mingw` の 379 件が (B) でリンクできるかで決まる。失敗したら、記号とファイルを報告して (B) のコミットを外す。**
- 2027-01-01 (レビューの 1 回目の直し): `pipeline::link` の戻り値の型が `Result<(), _>` のままでコンパイルできなかったので `Result<Vec<Diagnostic>, Vec<Diagnostic>>` に直した (A のコミット)。`mingw_link_commands` のドキュメントコメントの折り返しを元に戻し、(B) の旗を一覧に足した (B のコミット)。`link_ir`・`link_library`・`build_mir`・`pipeline::link` の呼び出し元を全部読み直した。
- 2027-01-01 (CI の結果と閉じる):
  - 統合の全体の実行 53070394747 (main + BUG-0352 + FEAT-0347 R1 の 2d90bb3e) の windows-mingw のジョブ:
    - **(B) は 379 件のどれも壊さなかった** (チェッカーの ok 85 行、`manifest.tsv: 379 entries, 75 executables`)。
    - `check-mingw-pseudo-reloc.sh` は、1 回目に lld の「automatic dllimport of lgamma … requires pseudo relocations」と助けの行で拒んだ。2 回目は `-Wl,--enable-runtime-pseudo-reloc` 付きで通り、lld の警告 (A) が見えた。
    - 単体の `a_user_can_allow_pseudo_relocations`・`the_pseudo_relocation_error_has_a_help_line`、misc の `the_mingw_image_tests_that_a_pseudo_relocation_is_refused` は通った。
  - レビューの定期確認 5 が PASS。53081445477 がすべて緑 (bench は skip) で、木が同じ c263323d が main に入った。
  - Linux と macOS のリンクが、成功したリンクの標準エラーを捨てる件は、BUG-0353 に起票した。
