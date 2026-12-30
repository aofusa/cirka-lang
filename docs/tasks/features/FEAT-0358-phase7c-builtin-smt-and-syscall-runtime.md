# FEAT-0358: Phase 7C (Stage III-b): 内蔵の SMT ソルバと、依存のない実行環境 (`FROM scratch`) (親チケット)

- 状態: todo
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P2
- 依存: FEAT-0356, FEAT-0357 (承認された順。技術的には 7C は FEAT-0356 に依る)
- 設計: [24-selfhost-evolution.md](../../design/24-selfhost-evolution.md) §8 (ADR-418・420)、[13-verification.md](../../design/13-verification.md)、[05-runtime.md](../../design/05-runtime.md)

## 概要

外部の `z3` と C のランタイムをなくし、`cirka` の単一のバイナリだけで全機能が動くようにする。

- **SMT ソルバ**: CirkaLang で書く CDCL(T) を内蔵する。`cirka-smt` の今の使われ方 (24 §2: 量化子のない `Int`・`Bool`・非解釈関数。非線形の積が少し混じる) に、ビットベクタと `rlimit` と反例を足して覆う。`--smt=builtin` で内蔵を使い、`--smt=z3` で z3 を検証用の oracle にする (z3 は残す)。
- **Linux**: 生の syscall のランタイム (起動・TLS・メモリ・スレッド・入出力・時刻・シグナル) と、自前の libm (musl の `src/math` に倣う。IEEE-754 に正確)・DNS・TLS・UTF-8。`FROM scratch` のイメージに `cirka` だけを置いて、コンパイル・証明・最適化・実行がすべて動く。
- **Windows・macOS**: OS の標準のライブラリだけを参照する薄い層。

この親チケットは単位の名前と大まかな中身を決める。**単位ごとのチケットは、その単位の前に作る** (ADR-409 の規則)。

## 作業内容

単位 (名前と大まかな中身だけ。順は目安):

- [ ] ソルバの設計と SAT の核 (2 本の見張りのリテラルの CDCL・VSIDS・リスタート・学習した節)。最初に、今の `verify` の式の集まりを記録し、要る理論 (`BitVec` が要るか) を決める
- [ ] 合同閉包 (E-graph)
- [ ] 線形整数算術 (双対シンプレックス法・分枝限定法・Gomory のカット)
- [ ] ビットベクタ (ビットブラスト)
- [ ] 決定的な `rlimit` と、反例の値の取り出し
- [ ] z3 との差分の試験 (`--smt=builtin` と `--smt=z3`)
- [ ] Linux の syscall の層
- [ ] libm
- [ ] DNS・TLS・UTF-8
- [ ] Windows と macOS の層
- [ ] `FROM scratch` の門

## 受け入れ条件

- [ ] 各単位のチケットが、その単位の前に作られ、`tasks.md` にある
- [ ] `verify` の試験が、`--smt=builtin` と `--smt=z3` で一致する (食い違いは不健全として扱う)
- [ ] `rlimit` が決定的で、マシンの速さや負荷に依らない答えになる (13-verification.md §6)
- [ ] `FROM scratch` のイメージに `cirka` の単一のバイナリだけを置いて、コンパイル・証明・最適化・実行がすべて通る
- [ ] 作る Linux の実行ファイルが glibc にも musl にも依らない (静的な PIE)
- [ ] Windows と macOS のバイナリが、OS のライブラリだけに依ることを、依存の一覧で確かめた
- [ ] 23-distribution.md・05-runtime.md・13-verification.md・AGENTS.md §4 が実装と合っている (アーカイブとイメージから clang・lld・z3 がなくなる)
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 起票: 2026-12-30 (所有者の承認、ADR-418・420)。
- 規模の見積り (査読側の設計書、測っていない): ソルバが約 10 000〜15 000 行、syscall の層と標準ライブラリが約 12 000〜18 000 行。
- 参考: MiniSat・CaDiCaL・Z3 の算法の公開された記述、Go の `runtime`・`syscall` (BSD-3-Clause)、musl の `src/math` (MIT。算法を移すときはライセンス文を添える)。24 §3。
- 要確認 (24 §11): ソルバの健全性 (z3 との差分の試験で確かめる)。`BitVec` が要るか (今の `cirka-smt` は `Int` と `Bool` だけを送る)。非線形の積 (`*`。`cirkalang-check` の `measure.rs` が作る) は LIA の外で、どう扱うか (24 §11)。
