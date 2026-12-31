# FEAT-0353: 配布 D4: Open SDK でリンクしたプログラムを本物の Mac で確かめる

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0352
- 設計: [23-distribution.md](../../design/23-distribution.md) §5.3・§5.5・§5.6 (ADR-404)

## 概要

D3 (FEAT-0352) で Linux からリンクしたプログラムが、本物の Mac で動くことを確かめる。遠隔の Mac は、ホスト側から `scripts/remote.sh` と今の手順 `scripts/mac-run-tests.sh` で使う。接続先と作業ディレクトリは `.env` の `CIRKA_REMOTE_MAC_*` だけに書き、git 管理下には変数名だけを書く。

## 作業内容

- [ ] Open SDK でリンクした hello・例題と、ランタイムの試験を、遠隔の Mac で動かす (arm64。x86_64 は、その CPU の Mac がなければ Rosetta 2 の上で動かし、そう書く)
- [ ] **その macOS で動くこと** と、**11.0 に記号があること** を分けて確かめる。遠隔の Mac の macOS は 11.0 より新しいので、そこで動いても 11.0 にあることは分からない。
  - その macOS で動くこと: 上の実行で確かめる。
  - 11.0 にあること: ランタイムが使う記号 (23 §5.5。`getentropy` と `_Unwind_*` の「不明」を含む) を、Apple の公開ソースか、文書の availability (導入された版) で確かめる。
  - 確かめられない記号があれば、使わない形に替えるか、対応する macOS の下限を上げるかを、査読者と決める。
- [ ] Open SDK の stub と `SOURCES.md` を突き合わせ、Apple のものを含まないかを確かめる (23 §5.6)
- [ ] 固定した配布物を展開した木のハッシュを再現し、`dist/open-sdk.files.sha256` を作る (23 §5.3)

## 受け入れ条件

- [ ] 遠隔の Mac で、Linux からリンクした hello と例題が動き、ランタイムの試験が通る (ログは `docs/artifacts/remote/mac/`、結論だけをメモに書く)
- [ ] 23 §14 の macOS の「不明」 (記号の存在、Apple のものを含まないこと) の結論が、メモと 23 にある。記号ごとに、11.0 にあることの根拠 (公開ソースか availability) が書かれている
- [ ] `dist/open-sdk.files.sha256` があり、2 回の展開で同じ木になる (試験)
- [ ] 遠隔のホストの名前・ssh の別名・パスが、git 管理下に書かれていない
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 起票: 2026-12-28 (FEAT-0346 のレビューのあと)。配布の実装は Phase 5A の後に行う (11-roadmap §5.2)。
