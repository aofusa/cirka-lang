# FEAT-1046: CI で、コミットのネイティブ速度を基準のコミットと比べる (`ci-bench`)

- 状態: in-progress
- トラック: 共通基盤
- マイルストーン: P2 (Phase 2B/2C の受け入れ条件)
- 優先度: P1
- 依存: FEAT-1036 (GitHub の CI)、FEAT-1042 (IR のゲート)
- 設計: [10-testing.md](../../design/10-testing.md) §6.4、ADR-287

## 概要

Phase 2B/2C は、ランタイムの Linux のコード (`evloop.rs`・`net.rs`・`os.rs`・新しい `poller.rs`・`exception.rs`・`start.rs`・`tls.rs`、`sys.rs` を `sys/{mod,posix,linux}.rs` に分割) を大きく変えた。

- IR のゲート (FEAT-1042、`tests/ir_hashes.rs`) は、実行ファイルの IR が変わらないことは示すが、ランタイムの速さは示さない。
- ローカルの Docker での計測は、オーナーが許可するまで止まっている。そのため、性能のゲート (Linux ネイティブ `-O2` で退行なし) は GitHub の CI で動かす。
- ランナーは共有で揺れるので、揺れに強い方法にする (順を逆にした 2 回の組、命令数の併用)。

先頭コミットの制御行 `ci-bench: <基準の 40 桁の SHA>` があるときだけ、ジョブ `bench` が `scripts/bench-compare.sh` を動かし、
基準のコミットとこの木のネイティブ速度を比べる表 (成果物 `bench-compare`) を出す。

## 作業内容

- [x] `scripts/ci-plan.py`: 制御行 `ci-bench` (40 桁の小文字の 16 進数だけ)。`ci-shards` がなければ lint と `bench` だけ、あればテストの並列を 1 つ減らす (`ci-cross` と合わせて 2 つ)。`ci-shards: none` は `ci-bench` だけ。出力 `bench`
- [x] `.github/workflows/ci.yml`: ジョブ `bench` (`fmt` のあと。イメージを読み込み、基準のコミットを `git fetch --depth=1` で取り、`scripts/ci-docker.sh run scripts/bench-compare.sh` を動かし、成果物 `bench-compare` とジョブの要約を出す)。`image` のジョブの条件に `bench` を足す
- [x] `scripts/bench-compare.sh`: 基準の木の取り出し (`git archive`)、木ごとに別の `target/` のリリースビルド (各木の `build-runtime.sh` の `pie=` のフラグ)、プログラムのビルドと出力の比較、hyperfine の 2 回の組 (順を逆に)、callgrind の命令数、HTTP サーバの要求/s
- [x] `scripts/bench-compare-report.py`: `report.md`・`report.json`・1 行の要約。印 (`wall slow`・`wall noisy`・`Ir slow`) は失敗にしない。失敗はビルドの失敗・出力の違い・ツールの異常だけ
- [x] `bench/<name>/args.small` (callgrind 用、ネイティブで 0.2 秒ほど) と `args.wall` (時間の測定用。最初の実行が 2 秒を超えるプログラム) を、必要な題材に足す
- [x] 設計書 (10-testing.md §6.4)、ADR-287 (00-overview.md)
- [ ] CI で動かし (基準 = main の 7e5b818079cbf24bcee56f37728503a68e8414e9、対象 = feat/phase2bc)、表を読んで、所要時間と判定をメモに記録する

## 受け入れ条件

- [x] `ci-bench` がなければ、`plan` の出力・ジョブの構成は変わらない (テスト `a_run_without_ci_bench_is_unchanged`)
- [x] SHA は完全な 40 桁の小文字だけ受け付ける (ブランチ名・短い SHA・大文字・余計な文字は `plan` が拒む)
- [x] レーンの合計は 3 ジョブ以内 (`ci-shards` がなければテストなし、あれば並列を減らす)
- [x] 2 つの木は別の `target/` を使う (スクリプトのテストが共有の変数を見張る)
- [x] 出力か終了コードが違うプログラムは時間を測らず、報告して失敗にする。印は失敗にしない
- [x] CI の実行で、表 (`report.md`) が出て、全プログラムが「ok」か理由付きの「no-base」「skipped」になる (実行 51770233712: 24 本すべて比較、印 0、失敗 0)
- [x] 実行の所要時間が約 45 分に収まる (収まらなければ引数かラウンドの数を見直し、メモに書く) (実行 51770233712 の `bench` のジョブは 10 分)
- [x] テストを追加し `scripts/ci.sh` が通る (`misc` の `cross_build`。CI で確かめる)

## メモ

### 設計の判断

- **測るもの**: `bench/` の `main.cirka`・`direct.cirka`・`own.chs`・`plain.hs` (11 ディレクトリの 23 本)、そして `bench/http-server` (16 接続の要求/s)。
  `bench/ffi` は C のドライバと専用のスクリプトが要るので測らない。手書き MIR (`bench/binary-trees/mir*`) は、コンパイラを通らないので、ランタイムの速さは `main.cirka` が示す。
- **http-server を入れた理由**: P2B/P2C の変更は、イベントループ・ネットワーク・poller に集中していて、`bench/http-server` だけがそれを通す。ループバックの 6 ラウンド (1 分ほど) で安い。
  揺れるので、判定は他の題材と同じ (2 回の組の両方で 5% 超)。
- **2 つの指標**: 時間 (ランナーの揺れが大きい) と命令数 (揺れない。ただし生成コードの配置は見えない)。どちらかだけでは足りない。
  時間の `slow` と命令数の `Ir slow` が同じプログラムに出れば退行、`Ir` が同じで時間だけなら配置の揺らぎ (FEAT-0085) を疑う。
- **引数**: 両方の木に同じ引数 (この木の `args`)。時間の測定は、最初の実行が 2 秒を超えるプログラムだけ `args.wall` (なければ `args.small`) に落とす。callgrind は `args.small` (なければ `args`、240 秒で打ち切り)。
  `args.small` の大きさは、`docs/design/bench-report.md` の命令数 (FEAT-0045) と v0.1.0 の時間から見積もった。**この環境では動かして確かめていない。** 大きさが外れていたら、CI の表の「timeout」と所要時間から直す。
- **ソース**: 各木のもの。基準の木にないプログラムは「no-base」。同じソースかどうかは見ない (P2B/P2C は `bench/` を変えていない)。
- **基準の木**: `git archive` (`.git` なし)。aCHC の `ACHC_COMMIT` (ビルドスクリプトの `git rev-parse`) は、取り出し先が現在のチェックアウトの下にあるので現在の HEAD の名前になる。バージョン表示だけに効く。
- **キャッシュ**: cargo のレジストリだけ。ほかのジョブの `target/` はデバッグビルドで、リリースのビルドは使えない。ビルドの時間は毎回かかる (見積もり: 2 つで 15〜25 分)。

### 所要時間の見積もり (CI の実行で見直す)

| 段階 | 見積もり | 根拠 |
|------|---------:|------|
| 2 つのリリースビルド | 15〜25 分 | 4 コアのランナー。キャッシュなし。ワークスペースのリリースビルド |
| プログラムのビルド (23 本 × 2 木) | 3〜6 分 | 1 本 2〜6 秒、2 つの木は並行 |
| 時間 | 8〜12 分 | 1 本あたり 2 回の組 × 2 実行ファイル × 10〜20 回 + 暖機。約 0.3〜1 秒の実行 |
| 命令数 | 5〜8 分 | 1〜3 億命令、callgrind は 20〜50 倍 |
| HTTP サーバ | 1 分 | 6 ラウンド × 2 木 × 3 秒 |
| 合計 | 約 45 分 | 上限 80 分。測定の予算 (時間 1500 秒・命令数 900 秒) を使い切ると、残りは「skipped」 |

### CI で確かめること

- 制御行 (主セッションが基準の SHA を入れる): `ci-bench: <main の 7e5b818079cbf24bcee56f37728503a68e8414e9 の完全な SHA>`。ほかの行は要らない (lint と `bench` だけが動く)。
- `plan` の出力、`bench` のジョブの構成、成果物 `bench-compare`。
- 実行ファイルの出力が両方の木で一致すること (一致しなければ表の「mismatch」)。
- 2026-12-25 初回の CI (実行 51770233712、c85d8eb7。基準 = main 7e5b818、対象 = feat/p2-bench = feat/phase2bc 7e42334a に bench の
  スクリプトとテストを足したもの。コンパイラとランタイムは phase2bc と同じ): `bench` のジョブは 10 分 (10:27〜10:37 UTC)。24 本すべて比較、
  印 0、失敗 0。命令数の比の幾何平均 0.9976 (最悪 1.0000)、時間の比の幾何平均 1.008 (最悪 1.061、`session.cirka-direct` は揺れの印 `noisy`)。
  見積もりの 45 分より短いのは、リリースビルドが CI のキャッシュを使えたため。同じ実行で `tests/cross_build.rs` が補助関数 `write_all` の
  二重定義でコンパイルできず、`write_texts` に改めた (908347dd、実行 51774014195 で lint・misc 成功)。
- 2026-12-25 独立レビュー (読み取りだけ): 重いもの 1 つ。`ci-bench` と `ci-cross` を同時に求めると、`bench` (fmt のあと) とクロスのジョブ
  (plan のあと) が `clippy`・ビルドと並び、レーンで 4 ジョブになる。`plan` が断るようにした (テスト `ci_bench_and_ci_cross_are_refused_together`)。
  報告の頭に、命令数は `CIRKA_ALLOC=system` で測ること、head は CI が動かしたコミット (レーンの枝では同じ木のコミット) であることを書いた。
  残す: 80 分の上限に対するスクリプト全体の時間の守り (実測 10 分なので見送り)、`too-slow` の状態は「比べなかった」に数える。
  対象を feat/phase2bc そのものにした実行 (受け入れ条件の 1 つ目) は、統合のあとに phase2bc の先頭で行う。
