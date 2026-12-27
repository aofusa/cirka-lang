# FEAT-1045: LLP64 (Windows) の C の `long` を 32 ビットで扱う

- 状態: todo
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P2
- 依存: BUG-0200, FEAT-0054
- 設計: [08-ffi.md](../../design/08-ffi.md) §7.5、[07-backend.md](../../design/07-backend.md) §6

## 概要

C の `long`・`unsigned long` は LP64 (Linux・macOS) で 64 ビット、LLP64 (Windows) で 32 ビット。CirkaLang と aCHC の `CLong`・`CULong` は
どのターゲットでも 64 ビットで下ろす。BUG-0200 (第 1 段) は、Windows でこれらを使う宣言を `check_target` で拒んだ。この票は第 2 段で、
ターゲットに合わせて下ろし、その拒否を外す。aCHC の `CWchar` (Windows の `wchar_t` は符号なし 16 ビット) も同じ。

MIR はターゲットに依らない (1 つの MIR から `emit_for` で各ターゲットの IR を作る)。そのため `long` の大きさはコード生成で決める。

## 作業内容

- [ ] C の型: C の `long` を表す型を足す (例: `CTy` の `Long`・`ULong`)。コード生成がターゲットのデータモデル (`Target::data_model`) で
  大きさを決める。LLP64 では `CInt`・`CUInt` と同じく 32 ビットで渡し、受け取るときに符号拡張・ゼロ拡張する。LP64 の IR は変えない。
- [ ] CirkaLang: `foreign_cty` で `CLong`・`CULong` をその型にする。構造体・共用体のレイアウト (`Layout`) を、`long` の欄についてターゲットで
  決める。
- [ ] `Storable`: `CLong`・`CULong` の `sizeOf`・`alignment`・`peek`・`poke` をターゲットに合わせる (例: コード生成が埋めるプリミティブ)。
- [ ] ヘッダ (`--emit-header`): 今は `CLong` を書くと `sizeof(long) == 8` を確かめる (`header.rs` の `Spelled::long`)。Windows 用の
  ヘッダでは `long` を 32 ビットとして書く。
- [ ] aCHC: `CLong`・`CULong` (`Int64`・`Word64` の newtype) を Windows で 32 ビットで渡す。`CWchar` は Windows で符号なし 16 ビット
  (`Word16` 相当) にする。`Storable` の大きさも同じ。
- [ ] Vulkan の束縛: `uint64_t` の typedef (`VkDeviceSize`・`VkDeviceAddress`、`lib/cirkalang/vulkan/Vulkan/Sys.cirka`) は `CULong` で
  書いてある。`CULong` を 32 ビットにする前に、64 ビットの型 (`CULLong`。CirkaLang の `Foreign` にはまだないので足す) にする。
- [ ] bindgen: `cirka bindgen` (`print_cirka.rs` の `prim`) は 8 バイトの整数 (`long long`・`int64_t`・`uint64_t` も) をすべて `CLong`・
  `CULong` と書く。C の `long` だけをそう書き、ほかは `CLLong`・`CULLong` にする (Vulkan の束縛はこれで作り直す)。
- [ ] BUG-0200 の拒否 (`check_target` の `c_long_uses`) を外す。記録 (`Program::c_long_uses`) が要らなくなれば消す。

## 受け入れ条件

- [ ] x86_64-pc-windows-msvc の IR で、`CLong` の引数・結果が `i32` になり、`long` の欄を持つ構造体のレイアウトが MSVC と同じになる
  (clang の `offsetof`・`sizeof` と比べる)
- [ ] Linux の IR がバイト単位で変わらない (FEAT-1042 の比較)
- [ ] 遠隔の Windows で、`labs`・`long` の欄を持つ構造体・`Ptr CLong`・コールバックの run テストが通る (任意の遠隔検証)
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- BUG-0200 の時点では、core と std に `CLong`・`CULong` を使う C の宣言はない。Windows の cross job の 30 個のプログラムも使わない。
- CirkaLang の `CLong`・`CULong` は `Int` を包む。Windows で 32 ビットにしても、値は CirkaLang の中では `Int` のまま持ち、境界で
  切り詰める・広げる形にできる (`CInt` と同じ)。
- 2026-12-27: Vulkan の束縛と bindgen の 2 つの項目は FEAT-1049 に移した (`CLLong`・`CULLong` を足し、`long` 以外の 64 ビットの整数をそれで書く。ADR-388)。この票に残るのは、C の `long` をターゲットに合わせて下ろすことと拒否を外すこと。
