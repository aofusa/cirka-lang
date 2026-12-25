# FEAT-0313: CirkaLang の `export "C" fn` (C から呼べる関数)・C の ABI の検査・C ヘッダの生成

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-1040, FEAT-0307
- 設計: [08-ffi.md](../../design/08-ffi.md)・[spec-v0.1.0.md](../../design/cirkalang/spec-v0.1.0.md)

## 概要

CirkaLang の関数を、C の名前と ABI で書き出す宣言 `export "C" fn name(x : A) -> R { … }` を足す。
渡せる型は C の ABI に合うもの (C のスカラー・`Ptr`・`extern` の構造体・関数ポインタ) に限り、それを検査する。`--emit-header` で C ヘッダを出力する。
C から呼ばれたときにランタイムが初期化されていない場合と、例外や panic が C へ抜ける場合を、未定義の動作なしに扱う。
Phase 2B の 2 番目の単位 (P2B-2) である。

## 作業内容

- [x] 構文 (v2) `export "C" fn`。spec-v0.1.0.md §5.5 と 08-ffi.md を更新し、ADR を書く。版を `v0.1.1-dev` にするかどうかも ADR に記録する
- [x] C の ABI の適合性の検査: C に合わない型・型引数・可変長引数・C の名前の衝突を、診断の誤りにする
- [x] `--emit-header <path.h>`: `extern "C"` の囲みと構造体の定義を持つ C ヘッダ
- [x] ランタイムが初期化されていないときの呼び出しと、C へ抜ける例外・panic の扱い (未定義の動作なし)

## 受け入れ条件

- [x] 正常系と異常系 (C に合わない型の拒否・名前の衝突・panic の境界) のテストが CI で通る (CI run 51749460841 の全体、統合の枝では run 51756118767)
- [x] テストを追加し `scripts/ci.sh` が通る (同上)

## メモ

- 2026-12-24 に Phase 2B の指示 (P2B-2) で起票した。
- 2026-12-25 (P2B-2): 構文・検査・診断 (E1274〜E1276、ADR-247〜ADR-251、spec-v0.1.1.md) と、スカラー・`Ptr`・`FunPtr`・包むデータ型の C の入口・
  ランタイムの補助 (`cirka_export_enter`・`cirka_export_leave`・`cirka_export_uncaught`)・`cdylib` の版のスクリプトを実装した。
  アンワインドしない様式には「例外の欄」がないので、致命的な経路が TLS の `export` を見て同じ文言で中止する (ADR-248)。
  残り: 構造体と共用体の値渡しの C のホストのテスト、`--emit-header`、ランタイムのスレッドからのコールバックのテスト、
  `cirka_lib.h` の -2 の注記、版の表示 `v0.1.1-dev`、08-ffi §10・05 §7.1 の更新。
- 2026-12-25 (P2B-2 第 2 回): 独立したレビューの指摘を直した。
  - 中止の経路のテスト: CirkaLang には `raise` がないので、例外を出す Core のハンドラに `Program::exports` を手で付けて静的ライブラリにし、
    アンワインドしない様式 (`cirka_raise_abort`) と `--unwind` (`invoke` と全部を捕まえる pad、`catch` を持つハンドラ) を C のホストで確かめる。
    入れ子の書き出し (`outer` → C → `inner`) と、コード生成の入口の IR を両方の様式で固定する単体テストも足した。
  - 記号の検査 (E1274): `_` で始まるもの全部、C のキーワード、C11 附属書 B の名前、ランタイムが呼ぶ POSIX の関数 (`c_names.rs`)、
    生成コードが宣言か定義する記号 (`cirka_codegen_llvm::module_symbols`。単体テストで IR と突き合わせる。名前解決は codegen に依存せず、写しの `GENERATED_SYMBOLS` を持ち、`tests/workspace.rs` が照合する)。
  - 証明や精緻型の欄を持つ包むデータ型は、書き出す関数の仮引数にできない (E1275)。結果にはできる。
  - 実行ファイルで C が起動したスレッドからの呼び出しは、正確な文言で中止する (途中から MT にするのは健全でない)。ADR-249 を直した。
  - 構造体 (各 System V の分類) と共用体の値渡しを C のホストで確かめた。ランタイムのスレッドの C のコールバック (`cirka_rt_init` が -2、
    書き出した関数は動く) のテスト、`cirka_lib.h` の -2 の注記、版の表示 `v0.1.1-dev`、08-ffi §10.2・05 §7.1 の更新も済んだ。
  - 残り: `--emit-header` (ADR-250) とその黄金のファイル・C と C++ のコンパイルの検査。
- 2026-12-25 (P2B-2 第 3 回):
  - 層の修正: 第 2 回で `cirkalang-resolve` が `cirka-codegen-llvm` に依存し、フロントエンドの全部のクレートがコード生成器と MIR を
    引き込んでいた。名前解決は生成コードの記号の写し `GENERATED_SYMBOLS` (整列済み、`binary_search` で引くので検査ごとの確保はない) を持ち、
    `tests/workspace.rs` の `generated_symbols_match` が `module_symbols()` と照合する。同じファイルの `front_end_does_not_reach_the_back_end` が、
    フロントエンド (`cirkalang-syntax` から `-lsp` まで) が `cirka-codegen-llvm`・`cirka-driver`・`cirka-runtime` に推移的にも依存しないことを
    確かめる (01-architecture.md §3)。ほかに依存していたクレートはなかった。
  - `--emit-header` (ADR-250 を実装に合わせて直した、08-ffi.md §10.3、spec-v0.1.1.md §3): フロントエンドが推敲済みの型から作り
    (`cirkalang_lower::c_header`)、ドライバがコンパイルの通った後に書く。構造体と共用体は前方宣言・名前の順の定義・レイアウトの
    `static_assert`、関数ポインタは typedef、プロトタイプは記号の順で、宣言の順によらない。書けないパスは診断、`build` 以外と aCHC・Core は拒む。
  - テスト: `tests/driver.rs` の `emitted_header_compiles_and_links` (黄金のファイル `tests/driver/exports/header_api.h` は CI の bless で作る、
    2 回のビルドと順を変えたプログラムで同じバイト列、C11 と C++17 の `-Wall -Wextra -Werror -pedantic`、各種の書き出しを呼ぶ C のホストを
    リークチェック付きで)、`emit_header_errors_are_diagnostics`、ドライバの引数の単体テスト、ヘッダの補助関数の単体テスト。
- 2026-12-25 (P2B-2 第 4 回): 独立したレビューの指摘を直した。
  - 内部エラーの修正: `FunPtr f` の `f` を書き出しでは確かめておらず、`FunPtr (String -> IO ())` の仮引数や、`Ptr` でたどれる構造体の
    そのような欄が推敲を通って `--emit-header` で ICE になった。書き出しの型 (欄・ポインタの先・包む型・関数型の中も) の `f` が、
    取り込みの `"dynamic"`・`"wrapper"` と同じ述語 (`extern_call_bad`) で C の関数型でなければ E1277 にする。取り込みは変えない。
  - ヘッダの名前: 構造体・共用体・欄・typedef の名前を記号と同じ規則で確かめる (E1278。予約の一覧に標準の型の名前と C++20 の
    キーワードを足した)。同じ C の名前の構造体 (位置付きに)、違う型の同じ typedef の名前、記号か構造体と同じ typedef の名前は E1279。
    同じ型の typedef は 1 度だけ書く。`CLong`・`CULong` を使うヘッダは `sizeof(long) == 8` を確かめる (LLP64 は FEAT-0054)。
  - インクルードガードは `CIRKA_<名前>_H`。`record_order` を自由な関数にした (clippy の `only_used_in_recursion`)。
  - テスト: `fail/type/export_funptr` (仮引数と、`Ptr` でたどれる構造体の欄)、`tests/driver.rs` の `emit_header_names_and_clashes`
    (`class` と `x'` の欄、2 種の typedef の衝突、2 つのモジュールの `struct Pt`、共有される typedef と `long` の検査)、ヘッダの単体テスト
    `header_spells_records_and_scalars` (packed・`FunPtr` の欄・入れ子の配列・`CBool`・符号なしの型)。`header.cirka` に名前の順と依存の順が
    違う構造体 (`Frame` が後の `Size` を持つ) を足した。`export_funptr.stderr` と `header_api.h` は CI の bless で作る。
- 2026-12-25 (P2B-2 第 6 回): 続くレビューの指摘を直した。
  - 書き出しの記号もヘッダの名前の規則で確かめる (E1278、記号の位置)。E1274 は C の規則だけなので、`"class"`・`"size_t"` が通っていた。
  - インクルードガードを `CIRKA_EXPORT_<名前>_H` にした。`lib.h`・`rt.h` が `cirka_lib.h`・`cirka_rt.h` のガードと重なり、ホストから
    `cirka_rt_init` が消えていた。読み込むヘッダの名前 (`NULL`・`INT64_MAX`・`UINT8_C`・`SIZE_MAX`・`int_least8_t`・`CIRKA_`・`cirka_rt_`
    で始まるもの) を形の規則で予約した。仮引数の代わりの名前 `p{i}` がほかと重なれば `_` を足す。
  - 深さ: 推敲 (E1277) とヘッダの `spell` が同じ数え方 (関数ポインタ・構造体か共用体・ポインタ・配列・包む型を 1 段) と同じ上限
    `EXPORT_TYPE_DEPTH` (16、`tt.rs`) を使い、推敲は上限で拒む (安全側)。8 段の入れ子の `FunPtr` (以前は `spell` が 1 段に 2 つ数えて ICE)
    はヘッダに書け、18 の構造体の連なりは E1277。自分へのポインタを持つ包む型は、ポインタを通る循環なら最初の所で確かめる。
  - E1277 のラベル: 重なっていた「the function」をやめ、関数ポインタを持つ欄を副ラベルで指し、たどった道を注記に書く。
  - `Ptr (FunPtr f)` の `f` も `--emit-header` なしで確かめる規則を 08-ffi.md §10.2 と spec-v0.1.1.md §1.2 に書いた (書き出しは未リリース)。
  - テスト: `emit_header_names_and_clashes` に `header_symbols.cirka` (E1278)・`header_deep_chain.cirka` (E1277)・`header_deep.cirka`
    (8 段がヘッダに書ける) を足し、`fail/type/export_funptr` に結果・共用体の欄・配列の要素・入れ子の `FunPtr` を足した。ヘッダの単体テストに
    ガード (`lib.h`・`rt.h`)・名前の形・仮引数の名前を足した。`export_funptr.stderr` と `header_api.h` は CI の bless で作り直す。
- 6 回目の独立レビュー (2026-12-25、5bfaba7f): 前回の指摘はすべて直り、新しい blocker・major はない。残りの minor 2 つと nit 3 つは BUG-0194 に起票した。
- 2026-12-25 (統合ブランチとのマージ): macOS の第 2a 回 (ターゲットごとの C の規約) と合わせ、`ffi::trampoline` がターゲットと入口の両方を取る。
  書き出しの入口もターゲットの規約で下ろし、`check_target` は x86-64 System V の外で構造体・共用体の値渡しの書き出しを拒む
  (08-ffi.md §10.2。テストは `target_tests.rs` の `exports_with_aggregates_are_rejected_outside_system_v`・`scalar_exports_compile_for_every_target`)。
- 2026-12-25 完了: P2B-2 の枝の全体の CI (run 51749460841、e4d8eeb0: cargo 1552/0/10、ハーネス 2961/0/20) と IR の門 (run 51753813439:
  実行ファイルの IR は macOS の門 6 と 795 行すべて同じ) を通り、統合の枝 feat/phase2bc に入れた (abe88088)。統合の枝の全体の CI
  (run 51756118767、976043e1: cargo 1553/0/10、ハーネス 2967/0/20) も通った。残りの細部は BUG-0194 (検査とヘッダの残り)、BUG-0199
  (入れ子の幅に対する指数時間)、BUG-0200 (LLP64 の Windows の `long`) で扱う。
