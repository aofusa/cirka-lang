# FEAT-1037: CI の書式と clippy を先に検査し、失敗を早く止める

- 状態: in-progress
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P1
- 依存: FEAT-1036
- 設計: [10-testing.md](../../design/10-testing.md) §6.1

## 概要

所有者の依頼 (2026-12-24) による。12/22〜12/24 の CI は 78 回中 31 回が失敗し、うち 16 回は書式 (9 回) かコンパイル・clippy (7 回) だった。
lint がビルドの後に始まるため、失敗が分かるまでに 6〜10 分かかっていた。

- push の前にローカルで `cargo fmt --all` を実行し、差分をコミットに含める (コンパイルは要らない)。
- ワークフローの lint を build を待たずに始める: 書式の検査を最初に行い、落ちたらそこで終える。clippy は build と並べてよい。テストは書式と
  clippy の両方が通ってから始める。bless の実行と、`ci-shards` で lint を外した調査用の実行は、前の動きを保つ。同時に動くジョブは全レーンの
  合計で 6 までを守る。
- `ci-filter` に `--nocapture` を書かない (テストのジョブが自分で付けるため、二重になって失敗する。2 回起きた)。

変えないこと: 試験の範囲、`report` の照合、独立したレビュー、性能のゲート。ローカルの clippy・ビルド・試験は増やさない (端末のメモリに
余裕がないため)。失敗を確かめる実行は続けてよく、コミットの件名に `expect red` と書いて集計から分ける。AGENTS.md は編集しない。

## 作業内容

- [x] `scripts/ci-plan.py`: test モードで `lint` を選んだら表から外し (`early=1`)、テストのジョブが残らないとき (`tests=0`) は置き場の 1 件にする。
  `ci-filter` の `--nocapture` は取り除いて記録する
- [x] `.github/workflows/ci.yml`: `fmt` (最初。落ちたら以降を止める) と `clippy` (build と並べて。直前のビルドのキャッシュを読むだけで
  保存しない) のジョブ。`build` (`lint` だけの実行では動かない)・`test`・`report` の条件
- [x] 10-testing.md §6.1 に順序と規則を書く
- [x] 主セッションの push の道具で、push の前に `cargo fmt --all --check` を確かめ、`ci-filter` の `--nocapture` を拒む
- [x] 書式の誤り・clippy の誤り・正常の 3 通りを CI で流し、想定どおりに止まるか進むかを確かめる
- [x] 作業中の枝 (Phase 2A の統合と各レーン) に取り込む
      (根拠: 2026-12-24 13:31 UTC に `feat/phase2a`・`feat/p2a-vm`・`feat/p2a-lsp` へマージした。その後のレーン
      (`feat/p2a-interp`・`feat/p2a-guide`) は、これを含む統合の枝から分けた)

## 受け入れ条件

- [x] 書式の誤りの実行は `fmt` で止まり、`clippy`・`build`・テスト・`report` が動かない (run 51591071519)
- [x] clippy の誤りの実行は `fmt` が通り、`clippy` が落ち、テストと `report` が動かない (run 51591476365)
- [x] 正常な実行は `fmt` → `clippy` と `build` → テスト → `report` と進み、成功する。ジョブの件数と結果の照合は前と同じ (run 51593129463)
- [x] bless モードと `ci-shards` で lint を外した実行の動きが前と同じ
      (根拠: bless の run 51600880474 と、`ci-shards: misc` の run 51604036151。下の「bless と lint を外した実行」)
- [ ] 適用から約 24 時間後に、`expect red` を除く失敗の回数と原因を、適用の前と比べて所有者に報告する

## メモ

- ADR の行は足さない (FEAT-1036 と同じく、CI の設計は 10-testing.md §6.1 に書く)。

### 3 通りの確認 (2026-12-24)

- どれも main d151e22 の上の 6a28e0a・73f744a で、`ci/lane-s` で流した。誤りは `crates/cirka/src/main.rs` に足した:
  - 書式の誤り (run 51591071519、b675be3、expect red): `fmt` が push の 1 分 43 秒後に落ち、`clippy`・`build`・テスト・`report` は
    動かなかった;
  - clippy の誤り (run 51591476365、79112b5、expect red): `fmt` は通り、`clippy` が push の 4 分 21 秒後に `len_zero` で落ちた。
    並べて動いた `build` は成功し、テストと `report` は動かなかった;
  - 正常 (run 51593129463、73f744a、`ci-shards: lint,unit`): `fmt` → `clippy` と `build` → `test (unit)` → `report` と進み、成功した。
    unit のテストバイナリ 47 本・成功 719 件・失敗 0・無視 0 は、同じコードの run 51530234744 (main d151e22) と一致した。
- 変更の前は、lint の結果が分かるのは push の約 10 分後だった (7〜8 分のビルドの後の `lint` のジョブ。例: run 51579552911・
  51588111031)。
- 全ジョブの実行では `build` が `fmt` の後に始まるので約 1 分遅れるが、テストの表から `lint` が外れて 1 枠空く。全体の時間は、
  適用後の全ジョブの実行で確かめる。
- 失敗の集計 (適用の前と後で同じ方法にする): `ci/**` の完了した実行のうち件名に `expect red` を含まないものを数え、失敗を最初の
  原因で分ける: 書式・clippy (`lint` の中のコンパイルの誤りを含む)・ビルドのコンパイルの誤り・`ci-filter` の `--nocapture` の重複・
  テスト・そのほか。

### bless と lint を外した実行 (2026-12-24)

- bless (run 51600880474、`feat/p2a-vm` の 6e660cc の上の空のコミット 9cba3da): `fmt` と `clippy` は飛ばされ、`lint` は前と同じく
  ビルドの後のテストのジョブ (`fmt-fix` と `clippy`) として動いた。`lint` は clippy の `unnecessary_sort_by` で落ち (前の流れと
  同じく、ほかのテストのジョブと `report` は動いた)、ほかの 4 つのテストのジョブは成功した。
- `ci-shards: misc` (run 51604036151、`feat/p2a-vm` の 7463912): `fmt` と `clippy` は飛ばされ、`build` → `test (misc)` →
  `report` と進んで成功した。

### 全ジョブの実行の時間

- 適用の後の全ジョブの実行: run 51597032046 (`feat/p2a-lsp` の 5ce1272) は 15 ジョブで 22.5 分 (`fmt` 1 分 13 秒、`clippy` 3 分
  25 秒は 7 分 25 秒の `build` と並んで動いた)。run 51602869915 (`feat/phase2a` の 6c6b084) は 19.8 分。
- 適用の前の同じ規模の実行は 21.8 分と 20.3 分で、全体の時間はほぼ変わらない。
