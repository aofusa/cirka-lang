# FEAT-0053: macOS ターゲットへの移植

- 状態: in-progress
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P2
- 依存: FEAT-0052, FEAT-0045
- 設計: [15-gpu-and-remote.md](../../design/15-gpu-and-remote.md) §3.2, [07-backend.md](../../design/07-backend.md) §6

## 概要

Mach-O 出力 (x86_64-apple-darwin・aarch64-apple-darwin) とランタイムの POSIX 移植 (kqueue)。Phase 2C でクロスコンパイルに切り替えた
(ADR-245): (1) Linux 上でのオブジェクトのクロスコンパイルと CI での確認 (第 1 段、本チケット)、(2) ランタイムの OS 層 (第 2 段、
本チケット)、(3) Docker でのツールチェーンのクロスビルド (P2C-3)、(4) 遠隔ホストでの実行の確認 (P2C-4)。

## 作業内容

- [x] ターゲットの表 (`cirka-codegen-llvm` の `target.rs`、ADR-242) と `--target=<triple>` / `--target <triple>` (`CIRKA_TARGET` より優先)
- [x] IR の `target datalayout` と `target triple` (既定のターゲットの IR は変えない)
- [x] Mach-O のオブジェクトのクロスコンパイル (x86-64・AArch64) と CI でのヘッダの確認 (`tests/targets.rs`)
- [x] AArch64 の `tailcc` の引数のレジスタ (ADR-243)、生成できない機能の診断 (ADR-244)
- [ ] ランタイムの OS 抽象化層 (`sys/{linux,macos,windows}`、第 2 段)
- [ ] kqueue
- [ ] Docker でのツールチェーンのクロスビルドとリンク (P2C-3)
- [ ] 遠隔でのテスト実行 (P2C-4)

## 受け入れ条件

- [ ] 遠隔の macOS で run テストの主要部が通る
- [ ] テストを追加し `scripts/ci.sh` が通る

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
