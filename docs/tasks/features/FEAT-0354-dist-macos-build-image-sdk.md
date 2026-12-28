# FEAT-0354: 配布 D5: ビルド用のイメージの macOS の SDK を Open SDK にする

- 状態: todo
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P2
- 依存: FEAT-0346, FEAT-0345 (配布は 5A の後)
- 設計: [23-distribution.md](../../design/23-distribution.md) §5.8

## 概要

今の `docker/Dockerfile.macos` が使う `MacOSX11.3.sdk` を、Open SDK 11.3 で置き換えられるかを確かめ、引数で切り替えられるようにする。配布の公開の条件ではない。

## 作業内容

- [ ] `docker/Dockerfile.macos` に SDK を選ぶ引数を足し、固定した Open SDK で `cirka` と macOS のランタイムをビルドする
- [ ] `scripts/check-cross-artifacts.py` の検査が、今の SDK と同じ結果になるかを確かめる
- [ ] 同じなら、既定を Open SDK にするかを査読者と決める

## 受け入れ条件

- [ ] 引数で、今の SDK と Open SDK を切り替えてビルドできる
- [ ] Open SDK でのビルドで、`check-cross-artifacts.py` が今と同じ結果になる (CI の `ci-cross: macos`)
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 起票: 2026-12-28 (FEAT-0346 のレビューのあと)。配布の実装は Phase 5A の後に行う (11-roadmap §5.2)。
