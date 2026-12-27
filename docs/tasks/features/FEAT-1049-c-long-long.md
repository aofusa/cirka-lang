# FEAT-1049: どのターゲットでも 64 ビットの C の整数型 (`CLLong`・`CULLong`) と、Windows の GUI の見本のライブラリから C の `long` をなくす

- 状態: in-progress
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P1
- 依存: BUG-0200
- 関連: FEAT-1045, FEAT-0335
- 設計: [08-ffi.md](../../design/08-ffi.md) §7.5、ADR-388

## 概要

LLP64 の Windows では C の `long` は 32 ビット。CirkaLang の `CLong`・`CULong` はいつも 64 ビットで渡るので、コンパイラは
x86_64-pc-windows-msvc で、これらを C の型に持つ使われた extern・書き出し・構造体・共用体を拒む (BUG-0200、ADR-244、08-ffi.md §7.5)。

SDL3 の見本の最初の Windows のクロスビルド (P4-4f) はこれで止まった。

- Vulkan の束縛は `uint64_t`・`int64_t` (`VkDeviceSize`・ハンドル・待ち時間など) を `CULong`・`CLong` で書く (`vkAllocateMemory`・
  `vkMapMemory`・構造体 `VkBufferCopy`・`VkBufferImageCopy` など)。
- `Gui.Sdl.Sys` は SDL の `Uint64` とランタイムの `uint64_t` の入口 (`cirka_main_thread_call`・`_cstr`・`_copy`) を `CULong` で書く。
- `Vulkan.cirka` の `fileLength` と `Vulkan/Image.cirka` の `readBytes` は、本物の C の `long` を使う `fseek`・`ftell` を呼ぶ。

`CLong` の意味は変えずに 64 ビットの型を足し、§7.5 の拒否はそのまま残す。ファイルは測らずに終わりまで読む (ADR-388)。
C の `long` をターゲットに合わせて下ろすのは FEAT-1045 (後の別の票) のまま。FEAT-1045 の Vulkan と bindgen の項目はこの票に移した。

## 作業内容

- [ ] 設計: 08-ffi.md §7.5 (型の表・束縛の規則)、§6 の型の表、spec の `Foreign` の型の一覧、ADR-388、21-gui-input-audio.md §8.2
- [ ] `Foreign`: `CLLong`・`CULLong`、`fromCLLong`・`fromCULLong`、`Storable` (8 バイト、整列 8)
- [ ] コンパイラ: `foreign_cty` (`i64`・`u64`)、`FOREIGN_SCALARS`、`c_literal_type` (`CLong`・`CULong` と同じ範囲)、`foreign_c_name`
  (`long long`・`unsigned long long`、`sizeof(long)` の検査なし)。`c_long_uses` は新しい型を記録しない
- [ ] bindgen: `long`・`unsigned long` だけを `CLong`・`CULong` に、ほかの 8 バイトの整数を `CLLong`・`CULLong` にする。`TAKEN` に 2 つの名前
- [ ] ライブラリの型: `Vulkan.Sys` (bindgen の出力)、`Vulkan`、`Gui.Sdl`、`Gui.Sdl.Sys`、`Std.Net.Tls` の `SSL_CTX_set_options`
- [ ] ライブラリの読み込み: `Vulkan` の SPIR-V のファイルと `Vulkan.Image` の `readBytes` を、`fread` で終わりまで読む形にする。
  `fseek`・`ftell` の extern を消す
- [ ] テスト: lowering の単体テスト、`check_target` の CLI のテスト、elab と C ヘッダのテスト、bindgen のテスト、2 つの読み込みの run
  テスト、`CLLong`・`CULLong` の run テスト

## 受け入れ条件

- [ ] `CLLong` の extern を持つプログラムが x86_64-pc-windows-msvc で受け付けられ、`CLong` のものはまだ拒まれる
- [ ] 型だけの段で Linux の IR が変わらない (FEAT-1042 のゲート)
- [ ] 読み込みはディレクトリ・空のファイル・短いファイル・塊の境目とその前後で、今と同じ結果と誤りの文を返し、リークしない
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

