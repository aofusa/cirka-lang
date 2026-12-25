# FEAT-1044: Windows での割り当て器の領域 (予約して、伸びるにつれてコミットする)

- 状態: todo
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P2
- 依存: FEAT-0054
- 設計: [05-runtime.md](../../design/05-runtime.md) §12.1

## 概要

Windows は過剰コミットしないので、`sys/windows.rs` の `mmap` は 256 MiB (`NORESERVE_LIMIT`) を超える `MAP_NORESERVE` を断る。
割り当て器の領域 (`alloc.rs`、64 GiB から半分ずつ 1 GiB まで) はどの大きさも断られ、Windows ではいつもシステムの割り当て器
(`malloc`、様式 2) で動く。大きさのクラスと領域の判定 (1 回の比較) が使えず、性能の限界になっている (FEAT-0054 第 2 段の 1b)。
領域をアドレス空間だけ予約し、使うにつれてコミットする形にして、Windows でも様式 1 で動かす。

## 設計の素案

- `sys` に予約とコミットを分けた関数を足す: `reserve(len) -> base` (Windows は `VirtualAlloc(MEM_RESERVE, PAGE_NOACCESS)`、
  Linux と macOS は今の `mmap(MAP_NORESERVE)` のまま) と `commit(p, len)` (Windows は `VirtualAlloc(MEM_COMMIT, PAGE_READWRITE)`、
  Linux と macOS は何もしない)。Linux と macOS の動作と IR は変えない。
- `alloc.rs` の `Region` に「コミットした終わり」(`committed`) を持つ。ページを渡す `refill` は `next_page` が `committed` を
  越えるときだけ、まとめて (たとえば 1 MiB か 16 ページずつ) `commit` する。`HEAP_LOCK` の下なので競合しない。
- コミットに失敗したら (コミットの上限、`ERROR_COMMITMENT_LIMIT`)、Linux で物理メモリが尽きたときと同じく記憶不足の経路
  (`sys::abort`、134) に入る。小さい領域への縮退 (`reserve` の半分ずつ) は予約の段の話なので、今の形のまま使える。
- 予約の大きさは Linux と同じ 64 GiB でよい (Win64 のユーザーのアドレス空間は 128 TiB)。返す (デコミットする) ことは
  しない (Linux の領域もページを OS に返さない)。
- 例外のフックのスタックは ADR-282 でファイバーにしたので、この票の範囲ではない。

## 作業内容

- [ ] `sys` の予約・コミットの関数 (Windows・Linux・macOS)
- [ ] `alloc.rs` の `refill` で伸びるにつれてコミットする
- [ ] Windows で `NORESERVE_LIMIT` の断りに頼る呼び手が残っていないか確かめる
- [ ] 05-runtime.md §12.1 の限界の記述を直す

## 受け入れ条件

- [ ] 遠隔の Windows で、割り当て器が様式 1 (自分の領域) で動き、run テストが通る
- [ ] Linux と macOS の IR と動作が変わらない (IR のゲート)
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

