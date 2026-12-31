# FEAT-0354: 配布 D5: ビルド用のイメージの macOS の SDK を Open SDK にする

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0346, FEAT-0345 (配布は 5A の後)
- 設計: [23-distribution.md](../../design/23-distribution.md) §5.8

## 概要

今の `docker/Dockerfile.macos` が使う `MacOSX11.3.sdk` (第三者の置き場から来た Apple の SDK) を、Open SDK 11.3 で置き換えられるかを確かめ、引数で切り替えられるようにする。公開する macOS の `cirka` も、できれば Open SDK で作るほうが、Windows で決めた方針 (Microsoft のファイルを使わない) と合う。そのため、**この確認は FEAT-0347 の前に行う**。検査が同じ結果になれば、公開する macOS の `cirka` とランタイムは Open SDK で作る。うまくいかないときは、公開を止める条件にはしない。理由をメモに書き、査読者に知らせる (公開する `cirka` は今の SDK で作る)。

## 作業内容

- [ ] `docker/Dockerfile.macos` に SDK を選ぶ引数を足し、固定した Open SDK で `cirka` と macOS のランタイムをビルドする
- [ ] `scripts/check-cross-artifacts.py` の検査が、今の SDK と同じ結果になるかを確かめる
- [ ] 同じなら、公開する macOS の `cirka` とランタイムを Open SDK で作るようにする (FEAT-0347 の macOS のアーカイブ)。CI の `ci-cross` の既定を替えるかは査読者と決める

## 受け入れ条件

- [ ] 引数で、今の SDK と Open SDK を切り替えてビルドできる
- [ ] Open SDK でのビルドで、`check-cross-artifacts.py` が今と同じ結果になる (CI の `ci-cross: macos`)。ならないときは、その理由がメモにあり、査読者に知らせてある
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 起票: 2026-12-28 (FEAT-0346 のレビューのあと)。配布の実装は Phase 5A の後に行う (11-roadmap §5.2)。
