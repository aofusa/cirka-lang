# FEAT-0351: 配布 D2: mingw-w64 (UCRT) での Windows 向けのリンク

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0346, FEAT-0345 (配布は 5A の後)
- 設計: [23-distribution.md](../../design/23-distribution.md) §1.3・§3・§4 (ADR-403)

## 概要

Windows 向けの既定のリンクを、Microsoft の CRT と SDK を使わない mingw-w64 (UCRT) にする (23 §4.1。Visual Studio のビルドツールの条件が配布に合わないため)。公開する `cirka.exe` とランタイムも、Microsoft の CRT なしで作る。今の `CIRKA_WINDOWS_SDK_DIR` (msvc の形) は残す。

## 作業内容

- [ ] **最初の小さな試し (本体の前に):** 23 §4.2 の 2 つの形を、hello と標準ライブラリの例題で試す。
  - (i) `windows-gnu`: triple `x86_64-pc-windows-gnu` を足し、UCRT 版の mingw-w64 のライブラリにリンクする。
  - (ii) msvc の IR・オブジェクト・ABI のまま、リンクするライブラリと起動のコードだけを mingw-w64 のものに替える。
  - 見ること: TLS (`_tls_index`、エミュレーションになるか)、`__chkstk` と `___chkstk_ms`、例外の巻き戻しの personality、`memcpy` などの出どころ、BUG-0028 の順序 (`-lmingwex -lucrt` をランタイムの前に)、FFI の C の補助のファイルのヘッダ。
- [ ] **試しの結果をメモに書き、(i) か (ii) かを査読者と決めてから、本体に進む**
- [ ] 選んだ形のリンク (ドライバ) と、ランタイムのビルド。windows-gnu のリンクは `native.rs` の `MINGW_CONFIG_ARGS` (mingw の設定が与えていた引数)・sysroot・`-fuse-ld=lld` を明示して渡し、`check_target_parts` を呼ぶ。部品の確認 (`pipeline::link` の呼び出し) は、`find_runtime` が見つけるものを「ある」と数えるよう直す (今は休眠)。`CIRKA_WINDOWS_SDK_DIR` があれば、今の msvc の形を使う
- [ ] `cirka.exe` を Rust の `x86_64-pc-windows-gnullvm` で作る (gnullvm の `std` が入るか、ビルドが通るか)
- [ ] import 表: 利用者のプログラムは 23 §4.2 の許す一覧。`cirka.exe` 自身の許す一覧は、gnullvm で作ったものの import 表を測って別に決める。`libunwind` は静的に入れるのを第一の案とし、できないときは `libunwind.dll` とそのライセンスの文を同梱する
- [ ] 入れる mingw-w64 の部品 (23 §4.5) を、ファイルとメンバーごとに、固定したリリースのソースの著作権表示で調べる。Cephes の FIXME の部分と LGPL の部分が入るかを確かめ、入るなら 23 §4.5 のとおり扱う。結果を `share/licenses/mingw-w64/` の表示とメモに書く
- [ ] `scripts/check-cross-artifacts.py` に mingw の形の検査 (import 表、Microsoft の CRT のオブジェクトがないこと) を足す

## 受け入れ条件

- [ ] 最初の試しの結果と、査読者と決めた形 ((i) か (ii)) と、その理由がメモにある
- [ ] Linux の上で、Microsoft のファイルなしに、Windows 向けの hello と例題がリンクでき、Windows の上で動く (CI の Windows の試験、または遠隔の手順)
- [ ] **同梱の `ld.lld` の MinGW モードでリンクした Windows のプログラムが、Windows の上で動く** (D1a は静的な確認だけだったので、ここで動かして確かめる。Windows のアーカイブには `ld64.lld` も `lld-link.exe` もなく、リンカは `ld.lld.exe` だけ。23 §8.1・ADR-422。CI の Windows の試験、または遠隔の手順)
- [ ] 出力の import 表が 23 §4.2 の許す一覧に収まり、`VCRUNTIME*`・`MSVCP*`・`msvcrt.dll` などがない (試験)
- [ ] `cirka.exe` (gnullvm) がビルドでき、その import 表が測って決めた一覧に収まる
- [ ] ランタイムと出力に Microsoft の CRT のオブジェクトがない (試験)
- [ ] 入れる mingw-w64 の部品のファイルごとのライセンスが、メモと `share/licenses/mingw-w64/` にあり、Cephes・LGPL の扱いが決まっている
- [ ] リンクと起動のコードが替わるので、今 Windows で流している試験の **全部** (ランタイムの試験、スレッド・例外・TLS・数学関数を使うものを含む) を、新しい形で遠隔の手順 (`scripts/remote.sh`) で流し、msvc の形の結果と比べる。違いがあれば、その理由をメモに書く
- [ ] `CIRKA_WINDOWS_SDK_DIR` の msvc の形が、今までどおり動く
- [ ] (ii) を選んだときは、既存のプログラムの IR が変わらない (IR の門)
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 起票: 2026-12-28 (FEAT-0346 のレビューのあと)。配布の実装は Phase 5A の後に行う (11-roadmap §5.2)。
- CI の Windows のビルド (cargo-xwin) の切り替えは、この単位の後の FEAT-0355 (D6) で扱う。
