# BUG-0200: Windows (LLP64) で C の `long` を 64 ビットで渡す (対応するまで拒む)

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0313 から FEAT-0054 へのメモ (2026-12-25、「他のチケットからのメモ」)
- 関連: FEAT-0054, FEAT-0313, ADR-244

## 現象

C の `long` は LP64 (Linux・macOS) で 64 ビット、LLP64 (Windows、x86_64-pc-windows-msvc) で 32 ビット。CirkaLang の `CLong`・`CULong` は
どのターゲットでも 8 バイトになる (`lib/cirkalang/core/Foreign.cirka` は `Int` を包み、`Storable` も 8 バイト。`cirkalang-lower` の
`foreign_cty` は `I64`・`U64` に下ろす)。aCHC の `CLong`・`CULong` (`Int64`・`Word64` の newtype、`achc-desugar` の `ffi.rs`) も同じ。

そのため Windows では、これらを使う extern・コールバック・書き出す関数・C の構造体が、黙って違う幅やレイアウトになる:

- 構造体の欄の位置がずれる。
- `Ptr CLong` が 8 バイト読む。
- 結果の上位の半分がごみになる。

生成するヘッダは、`CLong` を書いたときに `long` の大きさを確かめる (`header.rs` の `Spelled::long`)。Cirka の側には検査がなかった。

## 再現手順

```cirka
module Main;

import Foreign;

extern "C" {
  fn labs(x : CLong) -> CLong;
}

fn main() -> IO () { printInt (fromCLong (labs (MkCLong 42))) }
```

```sh
cirka build --emit=obj --target=x86_64-pc-windows-msvc labs.cirka
```

修正の前は、`labs` を 64 ビットの引数と結果で呼ぶオブジェクトができた。

## 期待される動作

32 ビットで下ろす対応 (FEAT-1045) までは、ADR-244 と同じく、誤ったコードにせずに、ターゲットと宣言を名指す診断で止める。
LP64 のターゲットは何も変わらない (Linux の IR はバイト単位で同じ)。

## 原因

lowering の後の MIR では `CLong` は `I64` で、バックエンドは C の `long` と 64 ビットの整数を区別できない。フロントエンドから
バックエンドへ、C の `long` を使う所を渡す手段がなかった。

## 修正

- [x] 回帰テストを追加
  - `cirka-codegen-llvm` の `target_tests.rs` (`c_long_uses_are_rejected_where_long_is_32_bits`): 記録のあるモジュールは
    x86_64-pc-windows-msvc で宣言ごとに 1 つの診断で拒まれ、x86_64-unknown-linux-gnu・x86_64-apple-darwin・aarch64-apple-darwin では通り
    IR も変わらない。記録のないモジュールはどこでも通る。`target.rs` の表の検査に `data_model` を足した。
  - `cirka-mir` の `lowering_keeps_the_c_long_uses`: Core → MIR が記録を写す。
  - `cirkalang-lower` の `c_long.rs` (`declarations_that_use_c_long_are_recorded`・`programs_without_c_long_record_nothing`): 引数・結果・
    `Ptr` の先・ポインタでたどる構造体の欄 (構造体も)・コールバックの関数・書き出す関数で記録し、`CInt`・`CSize`・`CSSize`・`Int`・
    ランタイムの規約の extern・使わない extern では記録しない。
  - `achc-desugar` の `foreign_imports_that_use_c_long_are_recorded`: 引数・結果・`Ptr` の先・利用者の newtype の中の `CLong`・`CULong`
    と `CWchar` を記録し、`CInt`・`CLLong` では記録しない。
  - `tests/targets.rs` の `clis_build_llvm_ir_for_each_target`: 上の再現の `cirka build --emit=obj --target=x86_64-pc-windows-msvc` が
    診断と終了コード 1 で止まり、ICE にならず、オブジェクトを作らない。
- [x] 修正
  - ターゲットの表 (`target.rs`) に C のデータモデル `data_model` (`Lp64`・`Llp64`) を足した。`Llp64` は Microsoft x64 だけ。
  - 共通 Core の `Program` と MIR の `Module` に `c_long_uses: Vec<CLongUse>` (フロントエンドが設定する。テキスト形式には含めない)。
    `CLongUse` は診断の主語・型の名前・C の型 (`CModelInt`: `long` か `wchar_t`)。Core → MIR が写す。
  - `check_target` は `Llp64` のターゲットで記録ごとに拒む (``extern `labs`: `CLong` (64 bits) for C `long` or `unsigned long`
    (32 bits on this target) is not supported yet …``)。
  - CirkaLang: `cirkalang-lower` の新しいモジュール `c_long.rs` が、lowering した C の規約の extern・書き出す関数・構造体と共用体の型を
    たどって記録する。`externs.rs`・`header.rs` は変えていない (`single_field`・`c_record_field_tys` を呼ぶだけ)。
  - aCHC: `ffi.rs` の `ccall` が、`CLong`・`CULong`・`CWchar` を使う `foreign import` と `.chs` の extern ブロックの関数を記録する。
  - 設計: 07-backend.md §6 (拒む機能の一覧)、08-ffi.md §7.5 (新設) と §10.2 の注、00-overview.md の ADR-244 の行。

## メモ

- 記録はフロントエンドが行う。lowering の後の `i64` からは `long` を見分けられないため。`exports`・`uncaught_hook` と同じ形で、
  共通基盤はフロントエンドに依存しない (`CLongUse` の `ty` はフロントエンドの型の名前の文字列)。`CType` と Core・MIR のテキスト形式は
  変えていない。
- 使わない extern: CirkaLang では、プログラムが使わない extern ブロックの項目 (extern の関数も) は elab が外し lowering しないので、
  記録もしない。aCHC はどの `foreign import` も記録する。MIR はプログラムのどの extern も残す (`dce_globals` は束縛だけを消す) ので、
  集成体の規則と同じく、使わない取り込みも拒む。ADR-244 と同じ扱いで、そのままにした。
- ランタイムの規約 (`extern "cirka"`) は、どのターゲットでも `Int` を `int64_t` で渡すので記録しない (`"dynamic"`・`"wrapper"` は
  `extern "C"` だけ)。
- CirkaLang には `CLLong` がない (aCHC にはある)。CirkaLang のテストは `CInt`・`CSize`・`CSSize`・`Int` で「記録しない」を確かめた。
- core と std には `CLong`・`CULong` を使う C の宣言がない (`Std.Os` の `cResultLong` は C の宣言ではない)。Windows の cross job の
  30 個のプログラム (`tests/cirkalang/windows-smoke.txt`) はどれも `CLong`・`CULong` を使わず、拒まれない。
- Vulkan の束縛は `fseek`・`ftell` で C の `long` を正しく書いているが、`uint64_t` の typedef (`VkDeviceSize`・`VkDeviceAddress`、
  `lib/cirkalang/vulkan/Vulkan/Sys.cirka`) も `CULong` で書く (LP64 でだけ正しい)。この票で Vulkan のプログラムは Windows では拒まれる。
  Windows の Vulkan はまだないので構わない。FEAT-1045 で、`CULong` を 32 ビットにする前に 64 ビットの型 (`CULLong`) にする。
  `cirka bindgen` は 8 バイトの整数 (`int64_t`・`uint64_t`・`long long`) をすべて `CLong`・`CULong` と書くので、その出力も Windows では
  拒まれる (安全側に倒れる)。
- インタプリタの C の呼び出しは Unix だけ (`cirka-mir` の `ffi.rs`、`#[cfg(unix)]` の `dlsym`) なので、Windows の `--interp` は C を
  呼ばない。`--interp` と VM は `check_target` を通らず、何も要らない。
- `tests/targets.rs` の掃引 (`run_tests_compile_to_objects_for_each_target`) では、C の宣言に `CLong`・`CULong` を使う run テスト
  (CirkaLang の v006 の `extern_records`・`extern_callbacks`・`many_params`・`zlib`、aCHC の h2 の `ffi`・`ffi_callbacks` と
  h4 の `extern_raii`) が x86_64-pc-windows-msvc で拒まれる (ほかの規則ですでに拒まれていたものもある)。掃引が Windows に求めるのは
  「半分より多くがオブジェクトになる」ことだけで、x86_64-apple-darwin (拒まないこと) は変わらない。
- 見るのは宣言の型だけ。v006 の `storable` は `CLong` を `sizeOf` にしか使わないので拒まない。`castPtr` で `Ptr CLong` にしたポインタで
  C の `long` を読むと Windows では 8 バイト読むが、宣言からは見えない。`Storable` の大きさを直す FEAT-1045 の範囲とした。
- 期待出力の bless は要らない (IR とテキスト形式は変わらない)。
- 2026-12-25 独立レビュー (opus): 阻むものと大はなし (C の規約の全経路・aCHC・バックエンドの表・Linux の IR の不変・試験)。
  小 1 件を直した: 利用者のコードも `extern "cirka"` を書け、記号名を書けないだけなので、`extern "cirka" { fn labs(CLong) -> CLong; }` が
  Windows で通り、C の `labs` を 64 ビットで呼んでいた。ランタイムの規約の extern も記録する (ランタイムの関数は `CLong` を取らない)。
  `declarations_that_use_c_long_are_recorded` は `cirka_long_test` を記録の側へ移した (9 件)。
  細 (直さない): 型の深さ 32 を超えた先と、評価の燃料が尽きた型は記録しない。深さの打ち切りを記録にすると、型引数のある再帰的な型
  (`data Node(a : Type) { MkNode (Ptr (Node a)); }`) を使う正しいプログラムまで Windows で断るため (08-ffi.md §7.5 に書いた)。
- 2026-12-25 CI (681e32d2): 全体の実行 51769900370 (`ci-cross: windows-tests` 付き。ハーネス 2967/0/20、Windows のクロスビルドとテストの
  実行ファイルも成功)。IR のゲート 51778183233: 基準 (phase2bc の基準 3) と同じ (795 行、`IRHASH-TOTAL 407 6 8637f1e6aed51e2f`)。
  実行ファイルの LLVM IR は変わらない。feat/phase2bc に統合した (1b7b47ec)。
