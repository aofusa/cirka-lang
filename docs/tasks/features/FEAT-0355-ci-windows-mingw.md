# FEAT-0355: CI の Windows のビルドを mingw-w64 にする (配布 D6)

- 状態: todo
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P2
- 依存: FEAT-0351
- 設計: [23-distribution.md](../../design/23-distribution.md) §3・§4.6

## 概要

今の CI の Windows のビルド (`docker/Dockerfile.windows`、cargo-xwin) は、Visual Studio のビルドツールの条件の下で Microsoft の SDK を取っている (23 §3)。D2 (FEAT-0351) で選んだ mingw-w64 の形に、CI の Windows のビルドも切り替えられるかを調べ、切り替える。配布の公開の条件ではない。

## 作業内容

- [ ] `ci-cross` の Windows のビルドと試験が使うものを、D2 の形 (`cirka.exe` は gnullvm、ランタイムは D2 で選んだ形) で作れるかを調べる
- [ ] 切り替えられるなら、`docker/Dockerfile.windows` を替え (または新しい Dockerfile にし)、CI の試験の数が切り替え前と一致することを確かめる
- [ ] 切り替えられない部分があれば、理由と残す範囲をメモに書く

## 受け入れ条件

- [ ] CI の Windows のビルドと試験が xwin なしで通り、成功・失敗・スキップの数が切り替え前と一致する
- [ ] イメージとキャッシュに Microsoft の SDK が残らない
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 起票: 2026-12-28 (FEAT-0346 のレビューのあと)。配布の実装は Phase 5A の後に行う (11-roadmap §5.2)。
