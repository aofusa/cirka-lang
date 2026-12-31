# BUG-0352: mingw の形のリンクで lld の警告が利用者に見えない (疑似再配置の範囲の警告を見落とし、起動時に止まりうる)

- 状態: todo
- 重大度: major
- 発見箇所: FEAT-0351 (D2) の単位 4b のレビュー (2026-12-31 の定期確認 3)
- 関連: FEAT-0351, FEAT-0347

## 現象

mingw の形 (ADR-426) で Windows 向けにリンクするとき、ドライバの `run_tool` (`crates/cirka-driver/src/native.rs`) は、ツールが成功すると標準エラーを捨てる (失敗したときだけ報告する)。lld の警告は利用者に見えない。

とくに次の筋道で、黙って起動時に止まるプログラムができうる (ソースから読んだ筋道で、試していない):

1. 利用者の FFI の C のオブジェクトが、`lgamma` か `lgammaf` を dllimport なしで参照する。
2. 固定した `libucrt.a` は、この 2 つを DATA の import (`__imp_` だけ) としてしか持たない (固定したソースの `mingw-w64-crt/lib-common/ucrtbase-common.def.in` の 2442・2443 行が `lgamma DATA`・`lgammaf DATA`)。D2 が Cephes の 10 メンバーを抜いたので、`libmingwex.a` の定義もない (23 §4.5 の決定 1)。
3. lld は自動 import の 32 ビットの疑似再配置を作り、「… is too narrow (only 32 bits wide); this can fail at runtime depending on memory layout」と警告する (`llvmorg-23.1.8` の `lld/COFF/Chunks.cpp` の 699〜702 行)。リンクは成功し、警告は捨てられる。
4. 実行時に DLL が 2 GB より遠くに置かれると、固定した mingw-w64 の `mingw-w64-crt/crt/pseudo-reloc.c` (520 行) が「%d bit pseudo relocation at %p out of range」で起動を止める。

## 期待される動作

利用者が、このリンクの警告を見る。または、この疑似再配置がリンクの誤りになる。どちらにしても、黙って起動時に止まるプログラムを作らない。

## 原因

- `run_tool` は、成功したときの標準エラーを返さない。mingw の形の 3 つの実行 (コンパイル・shim・リンク) も、msvc の形のリンクも同じ。
- 23 §4.5 の決定 1 と、同梱の変更の通知 (`dist/licenses/mingw-w64/CHANGE-NOTICE-libmingwex.a.txt`) は「lld が警告する」と書くが、その警告はドライバで止まる。

## 修正

- [ ] 方針を決める (レビュー)。
  - (A) mingw の形のリンクの標準エラーを、成功したときも警告として利用者に見せる。
  - (B) 疑似再配置を要る自動 import をリンクの誤りにする (`llvmorg-23.1.8` の lld の MinGW のドライバの `--disable-runtime-pseudo-reloc`。`lld/MinGW/Options.td` の 69 行)。先に、今の CI のプログラム (windows-mingw のジョブの 379 件) が疑似再配置を使わないことを確かめる。
  - (C) 両方。
  - 推し: (C)。(B) でこの筋道を確実に止め、(A) でほかの警告も失わない。(B) が既存のプログラムを壊すなら (A) だけにし、理由を書く。
- [ ] 回帰テスト: `lgamma` を dllimport なしで呼ぶ C のオブジェクトを FFI でリンクし、(A) なら警告が出る、(B) なら誤りになる (CI の windows-mingw のジョブ)。
- [ ] `dist/mingw-w64-removed-members.txt` の「`lgamma` and `lgammaf` are also in libucrt.a」を、「libucrt.a には DATA の import (`__imp_` だけ) としてしかない」に直す (レビューの指摘)。
- [ ] 23 §4.5 の決定 1 と同梱の変更の通知の「lld が警告する」を、直した後の動作に合わせる。

## メモ

- レビューの定期確認 3 (2026-12-31) の追加の指摘。D2 は止めず、配布 (FEAT-0347) の前に直す。
