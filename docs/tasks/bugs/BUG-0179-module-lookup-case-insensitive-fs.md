# BUG-0179: 大文字と小文字を区別しないファイルシステムでモジュールのファイルを取り違える

- 状態: done
- 重大度: major
- 発見箇所: 利用者の Mac (arm64、APFS は大文字と小文字を区別しない) での tests/achc/run/h2/ と tests/cirkalang/run/v006/linalg*.cirka (2026-12-25)
- 関連: FEAT-0052, FEAT-0053, FEAT-0054

## 現象

1. **aCHC が止まらない。** tests/achc/run/h2/ のどのプログラムもビルドが終わらない (240〜300 秒で打ち切り)。h1/ は 1 秒で終わる。
   スタックを採ると `achc_rename::rename_program` → `parse_one` → 構文解析を繰り返している。
2. **CirkaLang が偽の循環を報告する。** tests/cirkalang/run/v006/linalg.cirka と linalg_inplace.cirka が
   `error[E1105]: import cycle: Linalg -> Linalg` で失敗する。
3. Linux の CI では起きない。Windows (NTFS) も既定では大文字と小文字を区別しないので、macOS と同じく壊れる。
   利用者のプロジェクトでも、主ファイルの隣に `prelude.hs`・`list.hs`・`linalg.cirka` があれば同じことが起きる。

## 再現手順

```sh
# macOS / Windows (大文字と小文字を区別しないファイルシステム)
achc run tests/achc/run/h2/<任意>.hs        # 終わらない
cirka run tests/cirkalang/run/v006/linalg.cirka   # E1105 import cycle: Linalg -> Linalg
```

Linux では、主ファイル自身を別名で読み込むプログラムで同じ無限ループが起きる
(`SelfImport.hs` が `module Main` で `import SelfImport` する、または `Helper.hs` が `module Other` で `import Helper` する)。

## 期待される動作

- モジュール名からファイルを探すとき、`Prelude` は `Prelude.hs` だけに一致し、`prelude.hs` には一致しない。どのファイルシステムでも同じ。
- 読み込んだファイルが別のモジュールを宣言している、または同じファイルに二度たどり着いたときは、止まらずに診断を出す。

## 原因

1. 両フロントエンドとも、探索ルートに `A/B.hs` (`A/B.cirka`) を連結して `read_to_string` で読んでいた。
   大文字と小文字を区別しないファイルシステムでは、`Prelude.hs` を開くと `prelude.hs` が開く。
   h2/ には `prelude.hs` (`module Main` のテストプログラム) があり、暗黙の `import Prelude` がそれを読む。
   v006 では `import Linalg` が主ファイル `linalg.cirka` 自身を読む。
2. aCHC の改名器は、`Prelude` を探して読んだファイルが `module Main` を宣言していても、それを `Main` として待ち行列に積んでいた。
   読み込み済みかどうかはモジュール名で調べるので、そのファイルの `import Prelude` が同じファイルをまた読み、終わらない。
3. CirkaLang の解決器は、名前で循環を検出するので、主ファイルを `Linalg` として読み直し、`Linalg -> Linalg` と報告していた。

## 修正

- [x] 完全一致の探索: モジュールのファイルは、探索ルートから下の各要素が、親ディレクトリの `read_dir` の一覧に、要求した名前とバイト単位で一致するときだけ一致する。
  - 共通の小さな補助を `cirka-diagnostics` の `exact_case` に置く (両フロントエンドが既に依存している、フロントエンドに依存しない crate)。外部依存もプラットフォームの API も使わない。
  - ディレクトリの一覧はコンパイル 1 回分 (ローダー 1 つ) の間キャッシュする。
  - 適用箇所: aCHC の `achc_rename::FsLoader`、CirkaLang の `cirkalang_resolve::FsLoader`、パッケージの `PackageLoader` (と、その名前空間外の案内)、
    両 CLI のライブラリの場所の確認 (`achc::lib_dir`、`cirka::lib_dir`)。言語サーバ・REPL・`cirka fmt`・`cirka lint` は `FsLoader` を使うので、これで直る。
- [x] ファイルシステムの呼び出し (ファイルか・ディレクトリの一覧) を `FileSystem` trait の裏に置き、大文字と小文字を区別しないファイルシステムを模した `FoldCaseFs` で Linux 上で試験する。
- [x] 改名器が止まる: aCHC は、見つけたファイルが別のモジュールを宣言していればファイル名と両方の名前を挙げて E0201 を出し、そのファイルをそれ以上読まない。
  同じファイル (正規化したパスで比べる) に二度たどり着けば、循環として E0201 を出す。
  CirkaLang の解決器も同じファイルに二度たどり着けば、ファイルとモジュール名を挙げて E1105 を出す。
- [x] 回帰テストを追加
  - `cirka-diagnostics` の `exact_case` の単体テスト (模したファイルシステム、完全一致、一覧のキャッシュ)。
  - `achc-rename` と `cirkalang-resolve` の単体テスト: 主ファイルの隣の `prelude.hs` / `linalg.cirka` が `Prelude` / `Linalg` を隠さない、`data/list.hs` は `Data.List` ではない、完全一致する手元のモジュールはライブラリより先。改名器と解決器の診断。
  - tests/achc/fail/compile/SelfImport.hs、tests/achc/modules/wrong_module_name/、tests/cirkalang/fail/resolve-v2/SelfImport.cirka。
- [x] 設計書: 02-language-extensions.md §1 (aCHC の探索)、cirkalang/spec-v0.1.0.md §1.1、15-gpu-and-remote.md §3.2 に「どのファイルシステムでも大文字と小文字まで完全に一致」を書いた。
- [x] 共通の補助 (`cirka_diagnostics::exact_case`) の ADR: ADR-271。
- [x] Mac で tests/achc/run/h2/ と tests/cirkalang/run/v006/linalg*.cirka を確かめる (主セッション、2026-12-25):
  45656060 を含む Mac (arm64、APFS) の確認で、tests/achc/run/h2/ は記述された理由で外した 2 つ (C のコールバック・`/tmp`) を除いてすべて通った。
  `linalg.cirka`・`linalg_inplace.cirka` は OpenBLAS がないので実行できないが、`cirka check` はどちらも 0 で終わり、偽の循環は出なかった。

## メモ

- 別のモジュールを宣言するファイルのテストは tests/achc/fail/compile/ ではなく tests/achc/modules/ に置いた。
  fail/compile は下のディレクトリまで .hs を全部テストとして拾うので、読み込まれる側のファイルを置けないため。
- 探索ルートそのもの (主ファイルのディレクトリ、ライブラリのディレクトリ) は利用者やコンパイラが与えるものなので、大文字と小文字を確かめない。

## 第 2 ラウンド (独立したレビューの指摘)

レビューは修正を妥当で統合可能とし、次の 4 点を挙げた。対応した。

- [x] 「import cycle」の言い方 (minor): 同じファイルに二度たどり着く理由は循環だけではない。シンボリックリンク (`Compat.cirka -> Util.cirka`) や、重なった探索ルート
  (`src/App` と `-L src`) では、循環なしに `Util` と `App.Util` の両方に届き、以前は二つのコピーとして読まれていた (型 `Util.T` と `App.Util.T` が食い違う)。拒否は続ける。
  - import の連鎖が読み込み中のモジュールのファイルに戻る (自分自身の import を含む) ときだけ、循環の言い方 (`import cycle: Main -> Helper -> Start`)。
  - そうでなければ「ファイルは既にモジュール `A` として読み込み済みで、`B` にもなれない」と言い、注記で最初の読み込み (どのモジュールが import したか) を指す。
  - 診断の番号 (aCHC E0201、CirkaLang E1105) は変えない。「1 ファイルは 1 モジュール」を 02-language-extensions.md §1 と spec-v0.1.0.md §1.1 に書いた。
  - aCHC の改名器は、モジュールごとに最初の import 元を覚え、その連鎖をたどって循環かどうかを決める。CirkaLang の解決器は読み込み中のモジュールの並び (`visiting`) で決める。
- [x] Unicode の正規化 (minor): 名前はバイト単位で比べるので、NFC で書いた `import Über` は NFD で保存された `Über.hs` (HFS+ は NFD、APFS は作ったときの形のまま) を見つけない。
  正規化の表か crate が要るので、今は限界として書いた (非 ASCII のモジュール名は、ファイル名と同じ正規化形で書く)。正規化を考慮した比較は BUG-0189。
- [x] 読み出し権限のないディレクトリ (nit): 実行権限だけのディレクトリは、以前は開けたが、一覧にできず「見つからない」になっていた。
  一覧が `PermissionDenied` (EACCES・EPERM) のときは、その要素だけ従来の確認 (パスを名前で開く) に戻す。その中では大文字と小文字を確かめない (限界として書いた)。
  `FileSystem::list_dir` は `io::Result` を返す。模したファイルシステムの単体テストがある。
- [x] REPL (nit): どちらの `ReplLoader` も `key` を転送しておらず、REPL には「二度たどり着いた」確認がなかった。両方で転送し、重なった探索ルートで試す単体テストを足した。

テスト (期待出力は主セッションの bless で作る):

- 単体: `achc-rename`・`cirkalang-resolve` に、自分自身の import (循環)・別のファイル経由の循環 (`Start -> Helper -> Start`)・重なった探索ルート (別名で二度) の 3 つ。`exact_case` に、一覧できないディレクトリ。
  `achc` と `cirka` の REPL に、`key` の転送。
- ハーネス: tests/achc/fail/compile/SelfImport.stderr と tests/cirkalang/fail/resolve-v2/SelfImport.stderr の言い方が変わるので、bless が要る。
  シンボリックリンクはハーネスにないので使わず、別名の例は単体テストの重なった探索ルートで試す (ハーネスは探索ルートを 1 つしか渡せない)。

