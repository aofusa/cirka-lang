# FEAT-0352: 配布 D3: Linux から macOS へのリンク (Open SDK)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0346, FEAT-0345 (配布は 5A の後)
- 設計: [23-distribution.md](../../design/23-distribution.md) §5 (ADR-404)

## 概要

Linux の上で、Open SDK 11.3 (`dist/pins.toml` で固定) を使って macOS の 2 つの CPU 向けにリンクできるようにする。今は ADR-262 により、Linux から macOS へのリンクを誤りにしている。

## 作業内容

- [ ] ドライバ: `clang --target=<arm64|x86_64>-apple-macosx11.0.0 -isysroot <sysroot>/macos/MacOSX11.3.sdk` と `ld64.lld` でのリンク (23 §5.9)。利用者が `SDKROOT` を与えたときは、それを使う (23 §5.7)
- [ ] ADR-262 を改める (`00-overview.md`・`07-backend.md`)
- [ ] 署名: arm64 の出力に要る ad-hoc の署名を、`ld64.lld` が付けるか、別に付けるかを決める (23 §5.7)
- [ ] ランタイムが使う libSystem の記号の一覧を試験にする (23 §5.5)
- [ ] 出力に SDK 由来のオブジェクトが入らない (stub だけにリンクする) ことの検査
- [ ] Open SDK が使えないときの代案 (23 §5.2: 自作の stub → `SDKROOT` → オブジェクトだけ) の用意

## 受け入れ条件

- [ ] Linux の上で、macOS の 2 つの CPU 向けに、hello と例題がリンクできる (試験)
- [ ] **アーカイブの `ld64.lld` (`lld` への記号リンク。llvm-mingw に `ld64.lld` はなく、Linux・macOS のアーカイブとクロスイメージが足す。23 §8.1・ADR-422) でリンクした macOS のプログラムが、D3 の検査 (この受け入れ条件の各項と、FEAT-0353 の実機の確認の前提) を通る。clang が `-fuse-ld=lld` で `ld64.lld` を見つけることもここで確かめる** (D1a では未確認)
- [ ] 出力が参照する記号が試験の一覧に収まり、SDK のオブジェクトが入っていない (試験)
- [ ] `SDKROOT` を与えたとき、それが使われる (試験)
- [ ] ADR-262 と設計書が改められている
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 起票: 2026-12-28 (FEAT-0346 のレビューのあと)。配布の実装は Phase 5A の後に行う (11-roadmap §5.2)。
- 本物の Mac での確認は FEAT-0353 (D4) で行う。
