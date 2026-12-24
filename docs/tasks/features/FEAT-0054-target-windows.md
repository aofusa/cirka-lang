# FEAT-0054: Windows ターゲットへの移植

- 状態: in-progress
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P2
- 依存: FEAT-0052, FEAT-0045
- 設計: [15-gpu-and-remote.md](../../design/15-gpu-and-remote.md) §3.2, [07-backend.md](../../design/07-backend.md) §6

## 概要

PE/COFF 出力 (x86_64-pc-windows-msvc) とランタイムの Win32 移植。アンワインドは当面 abort。Phase 2C でクロスコンパイルに切り替えた
(ADR-245): (1) Linux 上でのオブジェクトのクロスコンパイルと CI での確認 (第 1 段、本チケット)、(2) ランタイムの OS 層 (第 2 段、
本チケット)、(3) Docker でのツールチェーンのクロスビルド (P2C-3)、(4) 遠隔ホストでの実行の確認 (P2C-4)。

## 作業内容

- [x] ターゲットの切り替え (`--target=x86_64-pc-windows-msvc`、ターゲットの表、ADR-242)
- [x] COFF のオブジェクトのクロスコンパイルと CI でのヘッダの確認 (`tests/targets.rs`)
- [x] Microsoft x64 の `tailcc` の引数のレジスタ (ADR-243)、C の小さな整数の扱い、生成できない機能の診断 (ADR-244)
- [ ] リンク (P2C-3 の Docker のツールチェーン)
- [ ] VirtualAlloc・スレッド・コンソール I/O・スタックサイズ (ランタイムの OS 層、第 2 段)
- [ ] 遠隔でのテスト実行 (P2C-4)

## 受け入れ条件

- [ ] 遠隔の Windows で run テストの主要部が通る
- [ ] テストを追加し `scripts/ci.sh` が通る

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
