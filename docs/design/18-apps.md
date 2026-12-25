# 18. CUI のアプリ (Phase 3B)

Phase 3B (FEAT-0319〜0325) で、CirkaLang の v2 構文だけで書く CUI のアプリ。
GUI (Phase 5A) を待たずに、標準ライブラリ (`Std.Os`・`Std.Fs`・`Std.Process` など) と `extern "C"` で実用のプログラムを書き、言語とライブラリを試す (ドッグフーディング)。
セルフホストコンパイラ (`selfhost/`、17-selfhost.md) も、テストの仕組みはここと同じものを使う。

## 1. 共通

### 1.1 置き場所

| パス | 内容 | チケット |
|---|---|---|
| `apps/shell/` | `sh` ベースのシェル `cirka-sh` | FEAT-0319 |
| `apps/calc/` | 電卓 `cirka-calc` | FEAT-0320 |
| `apps/editor/` | Vim 風のテキストエディタ `cirka-vim` | FEAT-0321 |
| `apps/games-core/chess/` | チェスのコア | FEAT-0322 |
| `apps/games-core/mahjong/` | 麻雀のコア | FEAT-0323 |
| `apps/games-core/solitaire/` | ソリティア (クロンダイク) のコア | FEAT-0324 |
| `apps/games-core/dungeon/` | 2D のダンジョン探索 (ローグライク) のコア | FEAT-0325 |

- どのアプリも、利用者の誤り (不正な入力・ないファイル・不正なコマンド) で異常終了しない。案内を出し、0 でない終了コードで終える。
- テストが比べる出力は決定的にする (アドレス・時刻・シードのない乱数を出さない)。
- ボードゲームは、規則と状態のモジュールを入出力のモジュールから分ける。Phase 5A の GUI 版は、規則と状態のモジュールをそのまま呼ぶ。
- ゲームの名前・登場するもの・見た目は独自のものにし、既存の作品のものを使わない。

### 1.2 テスト

(FEAT-0326 で書く)

## 2. シェル (`apps/shell/`)

(FEAT-0319 で書く)

## 3. 電卓 (`apps/calc/`)

(FEAT-0320 で書く)

## 4. エディタ (`apps/editor/`)

(FEAT-0321 で書く)

## 5. チェス (`apps/games-core/chess/`)

(FEAT-0322 で書く)

## 6. 麻雀 (`apps/games-core/mahjong/`)

(FEAT-0323 で書く)

## 7. ソリティア (`apps/games-core/solitaire/`)

(FEAT-0324 で書く)

## 8. ダンジョン探索 (`apps/games-core/dungeon/`)

(FEAT-0325 で書く)
