# 20. URL と HTTP/1.1 のクライアント (Phase 4 P4-3a)

FEAT-0333 の設計。`Std.Net` の TCP の上に、URL の解析 (`Std.Net.Url`) と HTTP/1.1 のクライアント (`Std.Net.Http`) を CirkaLang の v2 で書く。
Phase 5 の Web ブラウザが使う土台である。TLS (`https`) は FEAT-0334 (P4-3b) で足す。この文書の §9 は、その単位が実装する流れの境界を決める。
決めたこと: ADR-374 (URL)、ADR-375 (メッセージの解析・上限・誤り)、ADR-376 (リダイレクトと接続)、ADR-377 (流れの境界と TLS)。
TLS と HTTPS (FEAT-0334) の設計は §12 で、ADR-381 (TLS の状態機械と所有)、ADR-382 (検証と誤り)、ADR-383 (試験と libssl の範囲) を決める。

## 1. 構成と前提

| モジュール | ファイル | 内容 |
|---|---|---|
| `Std.Net.Url` | `lib/cirkalang/std/Std/Net/Url.cirka` | 純粋。URL の解析・印字・符号化・正規化・相対参照の解決 |
| `Std.Net.Conn` | `lib/cirkalang/std/Std/Net/Conn.cirka` | 流れの境界 `Conn` と `Dialer` (§9)。平文の TCP の実装を持つ |
| `Std.Net.Http` | `lib/cirkalang/std/Std/Net/Http.cirka` | 要求の組み立て・応答の解析・リダイレクト |

- `Std.Net` (`Std/Net.cirka`) の既存の API は変えない (足すのは `sendSomeTimeout` だけ、§6.2)。`Std/Net/` の下のモジュールは `Std.Net.Url` のように、標準ライブラリの根 (`lib/cirkalang/std`) からのパスで見つかる (登録の表はない)。
- バイト列は `String` である。`String` は UTF-8 とは限らないバイト列 (`Bytes`) で、`recv` も `sendAll` も `String` を扱う。本体 (body) も `String` で持ち、別のバイト列の型は作らない。
- 非同期は `Std.Net` と同じ継続渡しである。`TcpStream` は線形な値で、操作は継続 `k` を 1 回だけ呼ぶ。サーバとクライアントは 1 つのプログラムの 1 つのイベントループ (`runLoop`) の上で動かせる。
- 能力: ネットワークに触れる関数は `erased net : Cap Network` を、時間切れの全体の期限 (§6) を測る関数は `erased clk : Cap Clock` を受け取る。`Std.Net.Url` は能力を要らない。
- すべての失敗は誤りの値 (`Result`) で返す。`panic`・範囲外の添字・整数のあふれで止まらない (長さは §6 の上限で先に切り、数は 18 桁を超えたら桁で止める)。

## 2. URL (`Std.Net.Url`、ADR-374)

### 2.1 型

```
data Host { HostName String; HostV4 String; HostV6 String; }
data Url { MkUrl (Maybe String) (Maybe String) (Maybe Host) (Maybe Int) String (Maybe String) (Maybe String); }
--         scheme   userinfo      host          port        path   query         fragment
```

- `Url` は URI 参照 (RFC 3986 の `URI-reference`) である。絶対 URI では scheme と host が `Just`、相対参照ではそれぞれ `Nothing` のことがある。
- 各成分は **符号化されたままの文字列** で持つ (パーセント符号を復号しない)。復号は利用者が `decode` で行う。復号すると `/` と `%2F` が区別できなくなるため。
- `HostV6` は角括弧を含まない文字列 (`::1`)。印字で `[` `]` を付ける。`HostV4` は `a.b.c.d`。
- path は空文字列のことがある (`http://a` の path は空)。`query`・`fragment` は `?` `#` を含まず、`?` だけの URL は `Just ""` と区別される。

### 2.2 関数

```
parse      : String -> Result UrlError Url            -- URI (scheme が要る)。なければ MissingScheme
parseRef   : String -> Result UrlError Url            -- URI 参照 (scheme は省ける)
toString   : Url -> String                            -- 成分から RFC 3986 §5.3 で組み立てる
resolve    : Url -> Url -> Result UrlError Url        -- resolve base ref (§5.2.2。strict)
normalize  : Url -> Url
decode     : String -> Result UrlError String
encode     : (Int -> Bool) -> String -> String        -- 符号化しない文字の述語
encodeComponent / encodeSegment / encodeQuery : String -> String   -- encode に決まった述語を渡したもの
defaultPort : String -> Maybe Int                     -- "http" は 80、"https" は 443
effectivePort : Url -> Maybe Int                      -- port があればそれ、なければ scheme の既定
```

誤り `UrlError` は位置 (バイトの添字) を持つ値で、`Show` と `Eq` がある: `MissingScheme`・`BadScheme Int`・`BadChar Int`・`BadPercent Int`・`BadPort Int`・`BadIPv6 Int`・`BadHost Int`・`NonAsciiHost`・`BaseNotAbsolute`。

### 2.3 解析 (RFC 3986 の文法どおり)

- 入力は **ASCII の可視文字だけ** を受け付ける。0x00–0x20、0x7F、0x80 以上は `BadChar i` (CR・LF・空白・制御文字は URL に入れない。§4 の要求の検査の 1 層目)。空白を勝手に符号化する、ブラウザの URL (WHATWG) のような寛容さは持たない。必要な利用者は先に `encode` を呼ぶ。
- scheme は `ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )`。解析は大文字小文字を保つ。`normalize` が小文字にする。
- authority は `[ userinfo "@" ] host [ ":" port ]`。userinfo は最後の `@` までで、`unreserved / pct-encoded / sub-delims / ":"` だけを許す。
- host:
  - `[` で始まれば IPv6 のリテラルで、`]` までを検査する (16 進 1〜4 桁の群・`::` は 1 回だけ・末尾の IPv4 形式・全体で 128 ビット)。ゾーン ID (`%25eth0`) と IPvFuture は `BadIPv6` で拒む。
  - 文法の `dec-octet` (先頭の 0 なし、0〜255) 4 個を `.` でつないだものは `HostV4`。それ以外 (`01.2.3.4` を含む) の `unreserved / pct-encoded / sub-delims` の並びは `HostName` (RFC の文法どおり。ブラウザのように 8 進・16 進の数として読み替えない)。
  - 空の host は `file:///` のように許す (`HostName ""`)。`Http` が使うときに誤りにする。
- **非 ASCII の host (IDNA) は扱わない。** `BadChar` ではなく `NonAsciiHost` で拒む。呼ぶ側が自分で A ラベル (punycode) にしてから渡す。変換は Phase 5 の課題 (§11)。path・query への非 ASCII も自動で符号化せず `BadChar` にする。
- port は 10 進数字だけ。値は 0〜65535 で、超えるか数字以外があれば `BadPort`。`:` の後が空なら port なし (`Nothing`) とする。数字は 18 桁を超えたら桁の数だけで `BadPort` にする (あふれを避ける)。
- `%` の後に 16 進 2 桁がなければ、どの成分でも `BadPercent i`。`decode` も同じ。復号した結果は UTF-8 とは限らない。
- path は、authority があれば空か `/` で始まる (`http://a:80b` の `b` は port の誤りで `BadPort`)。authority がなければ `//` で始まれない (`//` は authority の始まりになる)。scheme も authority もない相対参照の最初の segment は、`:` を含められない (`a:b` は scheme と読む)。
- 各成分の文字集合は §3.3 の `pchar`・query・fragment の規則に従う (`[` `]` は query に入れられない)。

### 2.4 印字と正規化

- `toString` は RFC 3986 §5.3 で組み立てる。ただし **authority がなく path が `//` で始まる値は、path の前に `/.` を付けて印字する** (`/.//x`)。付けないと `a://x` となり、`//x` が authority として読み戻される。`resolve` (`a:/b` に `/.//x` を解決すると path `//x`) と `normalize` はこの値を作れるので、印字が必要になる。
- 性質を 2 つに分ける:
  1. **`parse` が作った値 `u` について**、`toString` は **空の port (`a:`) と先頭に 0 のある port (`a:080`)** を除いて入力の文字列に戻り (port は 10 進の正規形で印字する)、`parse (toString u) == u`。
  2. **`parse`・`resolve`・`normalize` のどれかが作った値 `u` について**、`parse (toString u) ≈ u`。`≈` は「`canon` した値が等しい」で、`canon` は「host がなく path が `/.//` で始まるとき、先頭の `/.` を取る」だけである。`/.` を付けた印字は読み戻すと path が `/.//x` の別の値になるが、`canon` すると `//x` で同じになる。
  この 2 つを性質のテストにする (`/.//x` を含む)。
- `normalize` は RFC 3986 §6.2.2 と §6.2.3 を、**この順序で** 行う:
  1. `unreserved` のパーセント符号化を戻す (`%41` は `A`、`%2E%2E` は `..`、`%7e` は `~`)。残るパーセント符号の 16 進は大文字にする。
  2. scheme と reg-name・IPv6 の 16 進を小文字にする (host は 1 の後なので、`%41` が戻した `A` も小文字になる)。復号した名前が IPv4 (4 つの `dec-octet`) なら `HostV4` にする (`%31.2.3.4` は `HostV4 "1.2.3.4"`。`HostName` のままだと、印字して読み戻したときに `HostV4` になって性質 2 が破れる)。
  3. dot segment を消す (§5.2.4)。1 の後なので、`/a/b/%2E%2E/c` は `/a/c` になる (符号化された `..` も dot segment として扱う。`resolve` は復号しないので、`resolve` が作った `%2E%2E` は、後で `normalize` するまで dot segment ではない)。**ただし、scheme も authority もなく、path が `/` で始まらない相対参照 (`../g`・`./a:b`・`a/../../g`) には、この手順をしない。** §5.2.4 の手順は先頭の `../` を捨てるので、`../g` が `g` になって別の場所を指す。基になる URL がなければ dot segment の意味が決まらないので、相対参照はそのまま残す (`./a:b` もそのままなので、`a:b` と読み戻されて scheme になることもない)。
  4. `http`・`https` の既定の port を省き、authority があって path が空なら `/` にする。
  この規則で、**どの参照 `r` についても `normalize (resolve base (normalize r)) == normalize (resolve base r)`** が成り立つ (`resolve` が dot segment を消し、`normalize` の 1 の復号は `resolve` の前でも後でも同じ結果になる)。外側の `normalize` が要る例: `//g:80` は、scheme のない参照なので `normalize` の 4 (scheme に依存する既定の port と空の path) が働かず、`resolve` の後 (`http://g:80`) に初めて働く (`http://g/`)。外側の `normalize` を付けなければ、`resolve base (normalize r)` は `http://g:80` で、`normalize (resolve base r)` は `http://g/` になって等しくない。
  同じ理由で、authority がなく path が `//` で始まる値は、path に `/.` を付けて印字される (上)。
  query・fragment は触らない。テスト: `%41`・`%2E%2E`・`%2e`・`a:/.//x`、`normalize` が `../g`・`./a:b`・`a/../../g` を変えないこと、`normalize (resolve base (normalize r)) == normalize (resolve base r)` (§5.4 の例の `r` すべてと `x/%2E%2E/y`・`//g:80`・`//%31.2.3.4`)。

### 2.5 相対参照の解決

`resolve base ref` は §5.2.2 の厳密な形で、§5.2.3 の merge と §5.2.4 の remove_dot_segments を使う。`base` に scheme がなければ `BaseNotAbsolute`。
`ref` に scheme があれば `ref` の dot segment を消すだけ。RFC 3986 §5.4 の標準的な例 (normal 24 個・abnormal 8 個、base `http://a/b/c/d;p?q`) をそのままテストにする。
`..` が根を越えるときは根で止める (`../../../g` は `/g`)。これは abnormal の例の 1 つである。

## 3. HTTP/1.1 のクライアントの API (`Std.Net.Http`)

### 3.1 型

```
data Header   { MkHeader String String; }                 -- 名前, 値
data Request  { MkRequest String Url (List Header) String; } -- メソッド, URL, ヘッダ, 本体
data Response { MkResponse Int String (List Header) String (List Header) Url Int; }
--                         状態  理由   ヘッダ         本体   トレーラ       最後の URL  辿った回数
```

- **ヘッダは順序のある `List Header`** で、同じ名前が複数あってよい。名前の比較は ASCII の大文字小文字を区別しない。送るときは書いたとおりの名前と順序で出す。
  - `headerGet name hs : Maybe String` (最初のもの)、`headerGetAll name hs : List String`、`headerSet`・`headerAdd`・`headerRemove` (名前は大文字小文字を区別しない)。
  - 複数の行を `, ` でつなぐ処理は `Set-Cookie` を壊すので、`headerGet` は最初の 1 つだけ返し、つなぐのは利用者に任せる。
- `Response` の読み出しは関数で行う (`respStatus`・`respReason`・`respHeaders`・`respBody`・`respTrailers`・`respUrl` (最後の URL)・`respHops`)。トレーラ (§5.4) は `headers` に混ぜない (RFC 9110 §6.5.1: 受け手が安全と知らないトレーラをヘッダへ併合してはならない)。
- メソッドは `String` (トークン) で、`getRequest url`・`headRequest url`・`postRequest url body`・`request method url` の補助を持つ。`withHeader name value req`・`withBody body req` で足す。
- 設定 `Options` は `defaultOptions` に `withMaxBody`・`withIdleMs` のように 1 項目ずつ変える関数で変える (位置引数の構築子を直接使わせない)。項目は §6・§7・§9 にある。

### 3.2 関数

```
send  : (erased net : Cap Network, erased clk : Cap Clock, Options, Request, lin k : Result HttpError Response -> IO ()) -> IO ()
fetch : (同じ引数)                          -- send を、リダイレクトを回数を限って辿りながら繰り返す
get   : (erased net, erased clk, String, lin k : Result HttpError Response -> IO ()) -> IO ()   -- URL を解析して fetch (既定の設定・平文だけ)
```

- `send` は 1 回の往復で、3xx もそのまま返す。`fetch` は §7 に従って辿る。
- 継続 `k` は、成功でも失敗でも **ちょうど 1 回** 呼ばれる。ソケットは `k` の前に閉じる。
- **本体は全部読んでから返す** (`String` 1 つ)。上限は §6。

### 3.3 あとからストリーミングを足す形

内部の読み手を最初から「頭 (head) を読む」と「本体を 1 かたまりずつ読む」に分けておく。

```
private data Reader { Conn と、受け取って解析していないバイト (buf) }   -- 接続の状態
private data Body   { UntilClose; Remaining Int; Chunks ChunkState; Done }  -- 本体の読み出しの状態
readHead : Reader -> ... -> (Head, Body, Reader)
readBody : Reader -> Body -> ... -> (Maybe String, Body, Reader)          -- 次のかたまり
```

`fetch` はこの 2 つの上の、上限つきの繰り返しにすぎない。ストリーミングの API (`open` が頭と読み手を返し、`next` がかたまりを返す) は、この 2 つを公開して足す。HTTP の部分の書き直しは要らない。
本体を `String` の連結で作ると `O(n²)` になるので、かたまりを逆順のリストに集め、最後に `Data.String.concat` で 1 回だけ連結する。頭の解析は `maxHeaderBytes` までの小さなバッファだけを走査する。

## 4. 要求の組み立てと検査 (ADR-375)

送る前に、次を検査する。1 つでも破れば何も送らず `Err (BadRequest 理由)` を返す。

| 対象 | 規則 |
|---|---|
| メソッド | RFC 9110 の `token` (`tchar` が 1 文字以上)。空・空白・CR・LF は誤り |
| ヘッダの名前 | `token`。**CR・LF・`:`・空白・NUL を含めば誤り** (`tchar` でない文字はすべて誤り) |
| ヘッダの値 | **CR・LF・NUL とそのほかの制御文字 (HTAB を除く 0x00–0x1F、0x7F) を含めば誤り**。前後の SP・HTAB は取り除いて送る |
| URL | host があること (`NoHost`)。scheme が `http` か `https` (`UnsupportedScheme`)。送る **request-target** (`path?query`) と **Host の値** の文字を、`Url` の値を直接 `MkUrl` で作った場合に備えて、組み立て時にもう一度検査する (CR・LF・空白・制御文字・非 ASCII があれば誤り)。`parse` が通した URL では必ず通る。userinfo は送らない。fragment は送らない |
| 枠組みと接続のヘッダ | 利用者が次のヘッダを書けば誤り (枠組みと接続はクライアントが決める): `Content-Length`・`Transfer-Encoding`・**`Connection`・`Upgrade`・`Expect`・`TE`・`Trailer`・`Keep-Alive`・`Proxy-Connection`**。`Connection: keep-alive` は、送る `Connection: close` と食い違う |
| `Host` | 利用者が書いた `Host` は 1 つまで。**2 つ以上は誤り** |
| メソッド | **`CONNECT` は誤り** (2xx の応答の枠組みが別の規則になる)。そのほかの `token` は通す |
| host の名前 | `HostName` の host は、**末尾の `.` を 1 つ取った後の** 最後のラベルが **数字だけ** (`01.2.3.4`・`2130706433`・`127.1`・`127.1.`)、同じく最後のラベルが **`0x` か `0X` で始まる** (`0x7f.1`)、**`%` を含む**、**空** のものを誤りにする (`BadRequest "host"`)。`getaddrinfo` は数字だけの最後のラベルを 8 進・10 進・16 進の IPv4 と読み替えるので、URL の解析 (§2.3) の「読み替えない」が接続のところで破れる。`%` を含む名前は、符号化されたまま DNS と `Host` に届く。`HostV4` は、4 つの `dec-octet` でなければ (`MkUrl` で作った `0x7f.1`・`01.2.3.4`) 同じく誤りにする。`HostV6` は 16 進・`:`・`.` だけを通す。リダイレクトの `Location` の host にも同じ検査をかける |

- 検査を `Url.parse` だけに任せない理由: `Url` の構築子が公開されており、`Location` の値はサーバが決める (敵対的な入力) ので、送る直前の 1 か所で検査すれば、要求の分割 (request splitting) の道が構造的にふさがる。
- クライアントが足すヘッダ: `Host` (host と、既定でない port のとき `:port`。IPv6 は `[::1]:8080`)、`Connection: close`、`User-Agent` (利用者が書かなければ `cirkalang-http/0.1`)。`Host` を利用者が書いていればそれを使う (リダイレクトでは使わない、§7)。
- 本体: 空でなければ、あるいはメソッドが `POST`・`PUT`・`PATCH` なら `Content-Length: n` を付けて本体をそのまま送る。要求ではチャンクを使わない。
- `Accept-Encoding` は送らない。`Content-Encoding` のついた応答は **復号せずそのまま** 返す (圧縮の復号は範囲の外)。
- 要求の頭は 1 つの `String` に組み立てて本体と合わせ、`sendAllTimeout` で送る。

## 5. 応答の解析とメッセージの区切り (RFC 9112、ADR-375)

### 5.1 状態行と頭

- 行の終わりは **CRLF だけ** (裸の LF は `BadStatusLine`・`BadHeader`)。RFC 9112 §2.2 は受け手が裸の LF を受け付けてよいとするが、要求の密輸 (smuggling) の入口なので受け付けない。
- 状態行は `HTTP/1.0` か `HTTP/1.1`、SP、3 桁の数字 (100〜599)、(SP と理由)。それ以外は `BadStatusLine`。理由は空でもよい (`HTTP/1.1 200` + CRLF は理由が空)。
- 1xx の中間の応答 (`100 Continue` など) は読み飛ばして次の状態行を読む (8 個まで。超えれば `BadStatusLine`)。**`101` は `BadStatusLine`** (Upgrade は扱わない)。
- ヘッダの行は `名前 ":" OWS 値 OWS`。名前は `token` で、**`:` の前に空白があれば `BadHeader`**。行頭が SP・HTAB の行 (obs-fold) は `BadHeader`。値は NUL・CR を含めば `BadHeader`。頭は空行で終わる。

### 5.2 本体の長さの決め方 (RFC 9112 §6.3 の順序)

1. 要求が `HEAD` の応答、`1xx`・`204`・`304` の応答は、ヘッダが何を言っても **本体なし**。
2. **`Transfer-Encoding` があるとき:**
   - `Content-Length` もあれば **誤り (`BadFraming`)**。値が `chunked` でも `identity` でも同じ。RFC 9112 §6.1 は「誤りか、接続を閉じる」とするが、密輸の防止のため一律に誤りにする。
   - 値 (複数の行・`,` 区切りを合わせたもの) の最後で唯一の符号化が `chunked` でなければ (`gzip, chunked`・`gzip`・`chunked, identity`) 誤り (`BadFraming "transfer coding"`)。`HTTP/1.0` の応答に `Transfer-Encoding` があれば誤り。
   - 本体は §5.3 のチャンク。
3. **`Content-Length` があるとき:**
   - 同じ名前の行すべてと、1 行の中の `,` 区切りのすべての値が `1*DIGIT` (符号・空白・16 進・小数なし) で、**すべて同じ数値でなければ誤り** (`5, 5` は 5 とみなし、`5, 6` と、2 行の `5` と `6` は誤り)。
   - 数が `maxBody` を超えるか 18 桁を超えれば、**本体を読まずに** `BodyTooLarge`。
   - その数のバイトを読む。数に足りないうちに流れが終われば `Truncated`。数より多く届いたバイトは捨てる (接続は 1 回で閉じる、§8)。
4. どれもなければ **接続の終わりまで** 読む (close-delimited)。終わりは §9 の規則で「正しい終わり」でなければならない (TLS では `close_notify` が要る)。`maxBody` を超えれば `BodyTooLarge`。

### 5.3 チャンク

`chunk = size [ ";" 拡張 ] CRLF データ CRLF` の繰り返しの後に、`0 [拡張] CRLF`・トレーラ・空行が来る。

- `size` は 16 進で、**先頭の 0 を除いて 15 桁まで** (大文字小文字どちらも)。0 桁、先頭の 0 を除いて 15 桁を超えるもの、16 進でない文字は `BadChunk`。16 桁の `7FFFFFFFFFFFFFFF` は符号つき 64 ビットの `Int` に収まるが、`8000000000000000` 以上は負になって上限の検査をすり抜けるので、桁数で先に拒む (15 桁なら `Int` の最大より小さい)。
- 上限の比較は **足し算でなく引き算** で行う: 読んだ本体が `received` バイトのとき `size > maxBody - received` なら、データを読む前に `BodyTooLarge` (`received + size` を作らない。`maxBody` が 0 以上で `received <= maxBody` は不変)。
- 拡張 (`;` から行末まで) は **読み飛ばす** (中身は意味を読まないが、改行 (CR・LF) と制御文字 (HTAB を除く) があれば `BadChunk`。「行の終わりは CRLF だけ」を保つため)。行の長さは `maxLine` (§6) までで、超えれば `BadChunk`。サイズと `;` の間の SP・HTAB は許す。
- データの後は CRLF でなければ `BadChunk`。データの途中で流れが終われば `Truncated`。
- **枠組みのバイトの総量に上限を置く。** 各チャンクについて、チャンクの大きさの行 (拡張を含む)・データの後の CRLF・最後のチャンクの行の枠組みのバイト (トレーラは別の予算、§5.4) のうち **最初の 16 バイトは数えず、超えた分だけ** を予算に足す。予算の合計が `64 KiB + received` (`received` は受け取った本体のバイト数) を超えたら `BadChunk`。1〜4 バイトのチャンクを流すサーバ (枠組みは 5〜8 バイト) は、超過が 0 なので通る。上限がないと、1 バイトのチャンクごとに 8 KiB の拡張をつける相手に、`maxBody` が 16 MiB でも約 128 GiB を読まされ、約 1600 万個の断片を持たされる。この上限なら、拡張を長くつけたチャンクは、8 KiB の拡張なら 約 8 個で止まる。16 バイトまでの枠組みは数えないが、どのチャンクも本体を 1 バイト以上運ぶ (大きさ 0 は最後) ので、読む量は `maxBody` の 17 倍 + 64 KiB (約 270 MiB) までで、無限には読まされない。
- **小さな断片は、集めてからリストに入れる。** データの断片を「保留のリスト」に足し (1 回 `O(1)`)、合計が 4 KiB に達したら 1 回だけつないで 1 つの断片にしてリストに移す (リストの長さは `maxBody / 4 KiB` + 1 以下)。
- **受け取ったバイトは (buf, pos) の組で読み進め、コピーは受信のたびの 1 回に限る。** チャンクごとに残りを `sub` で切り出すと、1 バイトのチャンクの列 (64 KiB の受信に約 1 万個) で 2 乗になる。`pos` を進めるだけにし、残りを新しい `buf` にコピーするのは、次の受信を足すときだけにする (そのとき残りは 1 つ分の端数である)。トレーラの `\r\n\r\n` の探索も、前回の続きから始める。テスト: 1 バイトのチャンクを 262144 個 (256 KiB) まとめて送る。

### 5.4 トレーラ

最後のチャンク (`0`) の後のヘッダの行は、§5.1 と同じ文法で読み、`Response` の `trailers` に入れる。個数と大きさは頭と同じ上限だが、予算は頭とは別に数える。トレーラを持つ応答はテストにする。

## 6. 上限・時間切れ・誤り (ADR-375)

### 6.1 上限 (`Options` の項目と既定値)

| 項目 | 既定 | 超えたとき |
|---|---|---|
| `maxLine` (状態行・チャンクの行・各ヘッダの行) | 8192 バイト | `StatusLineTooLong`・`HeaderTooLarge`・`BadChunk` |
| `maxHeaderBytes` (頭全体。トレーラも別に) | 65536 | `HeaderTooLarge` |
| `maxHeaderCount` | 100 | `TooManyHeaders` |
| `maxBody` (復号した後の本体) | 16 MiB | `BodyTooLarge` |
| `maxRedirects` | 10 | `TooManyRedirects` (§7) |

頭を探す (`\r\n\r\n` を探す) とき、バッファが `maxHeaderBytes` を超えて空行が見つからなければ、それ以上読まずに `HeaderTooLarge` を返す。**受信のたびに先頭から探し直さない**: 前回までの長さ − 3 の位置から探す (1 バイトずつ届くと、先頭からでは `O(n²)` になる)。上限は **読み込みのたびに** 検査する (全部読んでから比べない)。

### 6.2 時間切れ

| 項目 | 既定 | 内容 |
|---|---|---|
| `connectMs` | 10000 | **接続の待ち 1 回** (`Std.Net.connectTimeout` の `ms`)。名前解決は含まない (下) |
| `idleMs` | 30000 | 受信 1 回・送信の待ち 1 回の上限 |
| `totalMs` | **300000** (5 分) | `fetch` 全体 (リダイレクトを含む) の期限。0 は **明示したときだけ** 「なし」 |

- **全体の期限は、接続・送信・受信のすべてにかかる。** `fetch` は始めに `Std.Time.monotonic` で期限 (開始 + `totalMs`) を決め、待ちの前ごとに残りを計り、その待ちの `ms` を `min(その段階の上限, 残り)` にする。残りが 0 以下なら `Timeout Total`。受信・接続はこれで足りる (受信は 1 回で返る)。
- **送信は、小さく区切って、1 回ごとに残りを計り直す。** `Std.Net.sendAllTimeout` の `ms` は「待ち 1 回ごと」の上限で、全体ではないので、そのままでは 1 バイトずつ受け取る相手が長く引き止められる。そこで `Std.Net` に 1 つ足す (許されている追加):
  ```
  sendSomeTimeout : (lin s : TcpStream, d : String, off : Int, ms : Int,
                     lin k : (lin s : TcpStream) -> Result IOError Int -> IO ()) -> IO ()   -- d の off から、1 回で送れた分 (1 以上) を返す
  ```
  内部の `sendFrom` と同じで、最初に 1 バイト以上送れたところで継続する。`Conn` の `sendOp` も同じ形にし (§9.1)、HTTP は「残りを計る → 送る → 進んだ分だけ進める」を繰り返す。これで全体の期限の超過は、1 回の送信の呼び出し 1 つ分に収まる。
- **名前解決は、どの時間切れにも含まれない。** `Std.Net.resolve` はスレッドプールの `getaddrinfo` で、期限がない (`connectTimeout` の `ms` は接続の待ちだけにかかり、数値でないホストの解決は `ms` の前に走る)。`connectMs` と `totalMs` はこれを束縛できない。解決の期限は `Std.Net` の課題として残し (§11)、この単位のテストは数値のアドレスだけを使う。
- 既定の `totalMs` が 0 だと、29 秒ごとに 1 バイトを送る相手が、頭の上限 (64 KiB) まで約 22 日、`idleMs` を破らずに引き止められる。既定で 5 分を置く理由はこれである (大きな本体を遅い回線で取る用途は `withTotalMs` で伸ばす)。

時間切れは `Timeout 段階` (`Connect`・`Send`・`Recv`・`Total`) になる (`Std.Net.timedOut` の `ETIMEDOUT` を段階つきに写す)。

### 6.3 誤り

```
data HttpError {
  BadRequest String;  UnsupportedScheme String;  NoHost;
  BadUrl UrlError;                      -- Location の解析 (§7)
  Timeout Stage;  Io IOError;           -- 接続・送受信の OS の誤り (Std.IO.IOError)
  BadStatusLine;  BadHeader;  BadChunk;  BadFraming String;
  StatusLineTooLong;  HeaderTooLarge;  TooManyHeaders;  BodyTooLarge;
  Truncated;                            -- 本体が約束の長さより前で、または正しい終わりなしで切れた
  TooManyRedirects Int;  InsecureRedirect Url;
}
```

`Show` と `Eq` を持ち、`show` は決定的で、アドレスや時刻を含まない (テストが比べる)。**URL を持つ誤り (`InsecureRedirect`) の `show` は userinfo (`user:pass@`) を出さない** (ログに資格情報が残らない。URL は userinfo を除いて印字する)。ほかの誤りは URL を持たない。**どの失敗も誤りの値で、パニックしない。** 不正な入力はすべて、上の構築子のどれかに写る。

## 7. リダイレクト (ADR-376)

`fetch` は、状態が 301・302・303・307・308 で `Location` があるときに辿る。`Options.maxRedirects` (既定 10、0 なら辿らない) 回まで。11 回目に出会えば `TooManyRedirects 10`。ループは回数の上限で止める (訪れた URL の集合は持たない)。

- **`Location` がなければ、その応答をそのまま返す** (300・304・305 も辿らない)。`Location` が解析できなければ `BadUrl e`。
- `Location` は `Url.parseRef` で読み、現在の URL に `Url.resolve` で解決する (相対参照を許す)。`Location` が fragment を持たなければ、元の URL の fragment を引き継ぐ (RFC 9110 §10.2.2。送らないので `finalUrl` にだけ現れる)。解決後の URL は §4 の検査をもう一度通る。scheme が `http`・`https` 以外なら `UnsupportedScheme`。
- **メソッド (RFC 9110 §15.4):**

  | 状態 | `POST` | `HEAD` | そのほか |
  |---|---|---|---|
  | 301・302 | `GET` にして本体を捨てる | そのまま | そのまま |
  | 303 | `GET` にして本体を捨てる | そのまま | `GET` にして本体を捨てる |
  | 307・308 | そのまま (本体も同じものを送り直す) | そのまま | そのまま |

  `GET` にしたときは、`Content-` で始まるヘッダと `Transfer-Encoding` を落とす。
- **別の origin へのリダイレクトでは `Authorization`・`Proxy-Authorization`・`Cookie` を落とす**。origin は (scheme の小文字, host の `normalize` した形, 実効の port) の組で、host だけでなく scheme と port も比べる。レビューの要求は「別の host」だが、別の port (別のサービス) と http→https への変更でも、認証の情報を引き継ぐべきでないので、より厳しい origin にした (代替: host だけを比べる)。`Host` ヘッダを利用者が書いていれば、リダイレクトのたびに捨てて組み直す。
- **https から http への リダイレクトは、既定で拒む (`InsecureRedirect url`)**。`withAllowDowngrade True` を明示したときだけ辿る (そのとき、上の資格情報はもちろん落ちる)。http から https は辿る。
- **一度落とした資格情報は、同じ `fetch` の中で戻さない。** 落とすときに、作業用のヘッダの並びから消した後の並びで置き換え、以降のホップはその並びから作る (元の要求のヘッダから組み直さない)。したがって A → B → A のように元の origin に戻る鎖でも、A への 2 回目の要求は `Authorization`・`Proxy-Authorization`・`Cookie` を持たない (B が戻させたリダイレクトに資格情報を預けない)。テストにする。
- 辿った回数は `Response` の `hops` に、最後の URL は `finalUrl` に入る。

## 8. 接続 (ADR-376)

- **1 回の要求につき 1 つの接続** で、`Connection: close` を送り、応答を読み終えたら閉じる。送信側の `shutdownWrite` は使わない (半閉じを中断とみなすサーバがあるため)。
- 接続: `https` は `Dialers` (§9) の https の `Dialer` で、`http` は平文の `Dialer` でつなぐ。名前は `Std.Net.connectTimeout` の解決に任せる (`resolve` は最初のアドレス 1 つ)。`setNodelay` を on にする。
- **keep-alive の足し方 (この単位では作らない):**
  1. §3.3 の `Reader` は最初から「Conn と、受け取ったが解析していないバイト」の組なので、本体を読み終えた後に残ったバイトが次の応答の頭になる。
  2. `Pool` (origin ごとの空き `Conn` の並び) を `Options` か `Client` の値に持たせる。
  3. 再利用できる条件は、HTTP/1.1 で `Connection: close` なし・本体の長さが Content-Length かチャンクで決まっていて読み切った・誤りなし。
  4. 再利用した接続が相手に閉じられていた場合の 1 回の再試行は、冪等なメソッド (`GET`・`HEAD`・`PUT`・`DELETE`) だけにする。
  5. `Connection: close` の送出を、プールを使うときだけやめる。
  
  `Conn` と `Reader` の形は、この足し方で変わらない。

### 8.1 送信が途中で失敗したとき (早く応答して閉じる相手)

413 を返して要求の本体を読まずに閉じる相手には、送信が `EPIPE` か `ECONNRESET` で失敗しうる。`Std.Net` は errno をそのまま `IOError` に入れて返す (`cirka_sock_send` は `-errno` を返し、`sendFrom` は `Err (MkIOError errno)`) ので、`Std.IO.errorCode` で `EPIPE` (32) と `ECONNRESET` (104) を見分けられ、`Std.Net` に足すものはない。次の条件をすべて満たすときだけ、応答を 1 回だけ読んでみる:

1. 送信の誤りが `EPIPE` か `ECONNRESET` である。**時間切れ (`ETIMEDOUT`) や、ほかの誤りでは試さない。**
2. 読みは通常の読み手・上限・残りの時間で行う (別の経路を作らない)。
3. 頭と本体を **完全に** 読めて、状態が **300 以上** のときだけ、その応答を `send` の結果として返す。それ以外 (読めない・途中で切れた・2xx) は **元の送信の誤り** を返す。要求が最後まで送られていないのに 2xx が成功に見えることを避けるため。
4. この応答の 3xx は `fetch` で辿らない (そのまま返す。送られていない要求の再送や、リダイレクト先への転送をしない)。

テストは、決定的にするため、偽の `Conn` (`sendOp` が先に `EPIPE` を返し、`recvOp` が決まった応答を返す) で行う: 413 は返り、200 は元の誤りになり、`ETIMEDOUT` では読まない。実際の socket の競合 (RST が応答を捨てるか) には依存させない。


## 9. 流れの境界と TLS (ADR-377)

HTTP のコードが TCP と TLS の違いを知らないように、通信路を `Conn` (線形な値) にする。TLS (FEAT-0334) は `Dialer` を 1 つ足すだけで、`Std.Net.Http` は変わらない。

### 9.1 インターフェース (`Std.Net.Conn`)

```
data Conn -> LType { MkConn : Handle -> Handle -> (many ops : Ops) -> Conn; }   -- 下の socket, 状態 (平文では同じ Handle), 操作の表
data Ops { MkOps recvOp sendOp closeOp; }                         -- 関数の値 (非線形)
--  recvOp  : Handle -> Handle -> Int -> Int -> (lin k : Result IOError String -> IO ()) -> IO ()   -- socket 状態 n ms
--  sendOp  : Handle -> Handle -> String -> Int -> Int -> (lin k : Result IOError Int -> IO ()) -> IO ()   -- socket 状態 d off ms。1 回で送れた分 (1 以上)
--  closeOp : Handle -> Handle -> IO ()                        -- 閉じる (TLS は close_notify を 1 回だけ試す)

recvConn  : (lin c : Conn) -> Int -> Int -> (lin k : (lin c : Conn) -> Result IOError String -> IO ()) -> IO ()
sendConn  : (lin c : Conn) -> String -> Int -> Int -> (lin k : (lin c : Conn) -> Result IOError Int -> IO ()) -> IO ()   -- d off ms
closeConn : (lin c : Conn) -> IO ()
fromTcp   : (lin s : TcpStream) -> Conn

data Dialer  { MkDialer ((erased net : Cap Network) -> (erased clk : Cap Clock) -> String -> Int -> Int -> (lin k : (lin r : Result IOError Conn) -> IO ()) -> IO ()); }  -- host port ms (clk は FEAT-0334 で足す、§12.3)
data Dialers { MkDialers Dialer (Maybe Dialer); }              -- 平文, https (なければ UnsupportedScheme)
plainDialer : Dialer;   httpOnly : Dialers
truncated : IOError                                             -- `MkIOError 71` (EPROTO)。下記
```

- 操作の表の欄は `many` (多重度 ω) にする。線形な `Conn` を分解した欄は、宣言がなければ多重度 1 で束縛される (§4.3 の QTT の規則)。
  表を取り出して呼び、同じ表で `Conn` を組み直すには、表を ω で束縛する必要がある。表は関数の値 (`Type`) なので ω に置ける (U-Bind)。
  Prelude の `MkUr : (many x : a) -> Ur a` と同じ書き方。型の確かめの試験 (CI run 52079073180) で、宣言なしでは E0303 になることを確かめた。

- `recvConn` は `Std.Net.recvTimeout` と同じ約束を守る: 空の `Ok ""` が **正しい終わり**、時間切れは `Err timedOut` で `Conn` は使えるまま返る。`sendConn` は 1 回で送れた分 (1 以上) で継続する (全部送る繰り返しと全体の期限の計算は HTTP が行う、§6.2)。
- **正しくない終わり** は `Err truncated` (`EPROTO`) で返す。平文の TCP には「正しくない終わり」を区別する信号がない (FIN だけ) ので、`Std.Net` の `recv` の結果をそのまま使う。
- 平文の実装は、`Handle` から `MkTcpStream h` を組み直して `Std.Net` の `recvTimeout`・`sendSomeTimeout` (§6.2 で足す)・`close` を呼ぶ (`TcpStream` の構築子は公開されている)。`Std.Net` に足すのは `sendSomeTimeout` だけである。`fromTcp` は `MkTcpStream h` を `MkConn h h plainOps` にする。
- `Conn` を捨てると、中の `Handle` が解放されて閉じる (Std.Net のソケットと同じ。リーク 0 を保つ)。
  - **FEAT-0334 での変更:** ライブラリが C の解放関数を持つ `Handle` を作る道がランタイムにない (`FOREIGN` の終了処理はランタイムの関数だけ)。そこで TLS の状態は `Handle` ではなく、操作の表の関数が閉じ込める `MVar` に置き、`SSL` を解放するのは `closeOp` だけにする (§12.6)。`Conn` は `Drop`・`Release` を持たない線形な型なので、型検査が「どの経路でも `closeConn` か明示の分解に達する」ことを保証する。TLS の `Conn` の状態の `Handle` の欄は、平文と同じく socket の `Handle` である。
- HTTP のコードは `Dialers` を `Options` で受け取り (`withDialers`、既定は `httpOnly`)、scheme で選ぶ。`https` で https の `Dialer` がなければ `Err (UnsupportedScheme "https")`。**`Std.Net.Http` は `https` の存在を、この選択のほかには知らない。**

### 9.2 TLS (FEAT-0334) が満たすこと

`Std.Net.Tls` は `Dialers` の値 (`Std.Net.Tls.dialers : Dialers`、平文は `plainDialer`、https は TLS の `Dialer`) を提供し、次を満たす。FEAT-0334 の受け入れ条件に加える。

1. **TLS 1.2 以上。** `SSL_CTX_set_min_proto_version(TLS1_2_VERSION)`。1.1 以下と SSL 3.0 は有効にしない。
2. **証明書とホスト名を既定で検証する** (SNI、`SSL_set1_host`。host が IP のリテラルなら IP アドレスの照合で、SNI は付けない)。検証を黙って無効にする関数・オプションは作らない (試験用の CA は「信頼する CA を足す」だけ)。
3. **本体の長さが分からないとき、`close_notify` なしで切れたら誤り。** TLS の `recvOp` は、`close_notify` を受けてから終わったときだけ `Ok ""` を返し、TCP の FIN が `close_notify` の前に来たら `Err truncated` を返す (OpenSSL 3 の `SSL_OP_IGNORE_UNEXPECTED_EOF` は **付けない**)。HTTP は close-delimited の本体で `Err truncated` を受けて `Truncated` にする。`Content-Length` を読み切った後・最後のチャンクの後の `close_notify` なしは、読み終えているので誤りにしない (切られていない)。
4. **libssl は `Std.Net.Tls` を使うプログラムにだけリンクする。** `extern "C" link "ssl"`・`link "crypto"` は `Std/Net/Tls.cirka` の中だけに書く。`Std.Net.Conn` と `Std.Net.Http` は libssl のシンボルに一切触れない。FEAT-0334 は「`Std.Net.Http` だけを使うプログラムの実行ファイルが libssl に依存しない」ことを (`ldd` か、結合の引数で) 試験する。
5. **相手が切っても SIGPIPE で止まらない。** 実装は、`SSL` を **メモリ BIO の対** (`BIO_s_mem` 2 つ) で動かし、暗号文の入出力を `Std.Net` の `recvTimeout`・`sendSomeTimeout` に任せる。これで (a) 待ち (イベントループ・時間切れ) が TCP の層の 1 つにまとまる、(b) 書き込みはランタイムの `send(MSG_NOSIGNAL)` を通る (`cirka_sock_send`。libssl が `write(2)` を呼ばない) ので SIGPIPE が起きない、(c) libssl が記述子に触れない。`SSL_set_fd` で socket を直接渡す案は、`write(2)` が SIGPIPE を起こすので採らない。

FEAT-0334 の実装の詳細 (状態機械・期限・誤りの読み方・所有・試験) は §12 にある。§9.1 からの変更は 2 つ: `Dialer` が `erased clk : Cap Clock` を受け取ること (§12.3) と、TLS の状態を `Handle` でなく操作の表の中の `MVar` に置くこと (§12.6)。

### 9.3 この単位で試すこと

TLS がなくても、`Dialers` の分岐は試せる。試験の `Dialer` は、平文の TCP でループバックの試験のサーバにつなぎ、`Conn` を作るだけの「https のふりをする」もの (つなぎ先を数える)。これで、scheme による選択・`UnsupportedScheme`・https から http のリダイレクトの拒否 (§7) と、`Err truncated` を返す `Conn` による close-delimited の `Truncated` (§5.2) を、TLS なしで検査できる。

## 10. テスト (ADR-374〜377)

`tests/cirkalang/run/v010/` の v2 の実行テスト (`-- syntax: v2`)。サーバとクライアントは 1 つのプログラムの `runLoop` の中で動かす (`listen` を port 0 で、`listenerPort` で番号を得る。スレッドは使わない)。ソケットとイベントループは MIR のインタプリタが動かさないので、`-- skip-backend: interp` を付ける (`http_echo.cirka` と同じ)。出力は決定的 (アドレス・時刻・errno の数値を出さない)。リーク検査あり。実行テストは警告があると失敗する。

| ファイル | 内容 |
|---|---|
| `net_url.cirka` | 解析と印字の往復 (§2.4 の性質)、各成分、IPv6 のリテラル (`::`・IPv4 の末尾・不正)、不正な port、パーセント符号の誤り、`NonAsciiHost`、`BadChar`、`encode`・`decode`、`normalize` |
| `net_url_resolve.cirka` | RFC 3986 §5.4 の normal と abnormal の例すべて (base `http://a/b/c/d;p?q`) |
| `net_http_request.cirka` | §4: CR・LF のあるヘッダの名前・値・メソッド・`MkUrl` で作った URL、`NoHost`、`UnsupportedScheme`、`Content-Length`・`Connection`・`Upgrade`・`Expect`・`TE`・`Trailer`・`Keep-Alive`・`Proxy-Connection` を書いた要求、`Host` が 2 つ、メソッド `CONNECT`、数字だけの最後のラベルの host (`01.2.3.4`・`2130706433`)・`0x7f.1`・`%` のある host・`HostV4` の通過が、**何も送らずに** `Err` になること (サーバの受け付けた数が 0) |
| `net_http_basic.cirka` | `Content-Length` の本体、チャンク (複数・拡張・トレーラ)、close-delimited、404 と本体、`HEAD`・204・304 の本体なし、ヘッダの大文字小文字、重複ヘッダ |
| `net_http_framing.cirka` | `Content-Length` と `Transfer-Encoding: chunked` の両方、食い違う `Content-Length` (`5, 6`・2 行)、同じ値の重複 (`5, 5`、成功)、`gzip, chunked`、不正なチャンクの長さ (**16 桁の `7FFFFFFFFFFFFFFF`・`8000000000000000`・`FFFFFFFFFFFFFFFF` が、いずれも `BadChunk`**。先頭の 0 を除いた 15 桁までは通り、`maxBody` を超えれば `BodyTooLarge`)、**1 バイトのチャンクごとに 8 KiB の拡張を付ける相手が、枠組みの上限で `BadChunk` になり、読んだ量が上限の近くで止まること**、1 バイトのチャンク 200 個 (成功)、約束の長さの前の切断 (`Truncated`)、壊れた状態行・ヘッダ (obs-fold・`:` の前の空白・裸の LF)、`101` |
| `net_http_limits.cirka` | 状態行・ヘッダの大きさ・個数・本体 (`Content-Length` の宣言とチャンクの合計・close-delimited) の上限。いずれも `Err` の値で、サーバが送り続けても読まない |
| `net_http_redirect.cirka` | 鎖 (301→302→200)、相対の `Location`、303 で `POST` が `GET` になる、307 で本体が残る、ループが上限で止まる、`Location` なしの 3xx がそのまま返る、別の origin で `Authorization`・`Cookie` が落ち同じ origin で残る (サーバが受けたヘッダを返す)、**A → B → A で、A への 2 回目の要求も資格情報を持たない** (2 つのループバックのサーバ、port が違えば origin が違う)、https から http の拒否 (§9.3 の偽の https) と許可 |
| `net_http_timeout.cirka` | 答えない相手 (受け付けて黙る) に `idleMs` を短くして `Timeout Recv`。接続できない port に `Io` (つながらない)。`totalMs` を短くして、遅く 1 バイトずつ送る相手で `Timeout Total`、読まない相手へ大きな要求を送る途中の `Timeout Total` (送信の残りの計り直し)。既定の `totalMs` が 300000 であることと、`0` を明示したときだけ期限がないこと |
| `net_http_transport.cirka` | 偽の https の `Dialer` の選択、https の `Dialer` がなければ `UnsupportedScheme`、`Err truncated` の close-delimited が `Truncated`、**相手が先に閉じたときに大きな要求 (32 MiB。ソケットの緩衝を確実に超える) を送って、SIGPIPE で止まらず `Err` になる**、§8.1 の 4 つの場合 (偽の `Conn`) |
| `net_conn_types.cirka` | 型の確認 (§11)。ライブラリより先に書く。メモリ上の `Conn`・`Ops`・`Dialer` |

期待する `.stdout` は、確実に分かるものだけを手で書き、分からないものは bless の実行に回す (報告に挙げる)。

## 11. 限界と未決

- IDNA・URL の WHATWG の寛容な解析・非 ASCII のパスの自動符号化は、Phase 5 の課題。この単位は RFC 3986 の厳密な形だけ。
- 圧縮 (`gzip`・`deflate`・`br`)、Cookie の保持、認証の自動処理、プロキシ、HTTP/2、`Expect: 100-continue`、`Upgrade`、`CONNECT` は扱わない。
- 名前の解決は最初のアドレスだけ (`Std.Net.resolve`)。複数のアドレスの試行 (Happy Eyeballs) はしない。
- 名前の解決に期限をかけられない (§6.2)。`Std.Net.resolve` に期限を足すのは `Std.Net` の課題として残す。
- **型の確認 (probe)。** `Conn` の `Ops` (関数の値のフィールド) と `Dialer` (`erased` の束縛子と `lin` の継続を持つ関数の型) が v2 の型検査器で書けるかは、ライブラリを書く前に `tests/cirkalang/run/v010/net_conn_types.cirka` で確かめる (メモリ上の通信路で、この文書の `Conn`・`Ops`・`Dialer` と同じ形を定義して動かす)。書けなければ **代わりの形に変えず**、診断を添えて報告し、設計の見直しを決めてから進める (閉じた `Conn` に TLS の変種を足す案は、`Conn` が TLS の操作を呼ぶので `Http` だけのプログラムが `Std.Net.Tls` に依存し、libssl を避けられないので、退路にしない)。

## 12. TLS と HTTPS (`Std.Net.Tls`、FEAT-0334、ADR-381〜383)

§9.2 の 5 つを満たす TLS のクライアントを、Linux の OpenSSL 3 (`libssl`・`libcrypto`) の上に v2 で書く。C のコードはライブラリに置かず、OpenSSL の関数を `extern "C" link "ssl" link "crypto"` で直接呼ぶ。Windows (Schannel) と macOS (Security) は、同じ API の後ろに後で足す (§12.10)。

### 12.1 構成

| 変更 | 内容 |
|---|---|
| `lib/cirkalang/std/Std/Net/Tls.cirka` (新規) | TLS の `Dialer`・`Dialers`・設定・OpenSSL の `extern`。libssl に触れるのはこのファイルだけ |
| `Std.Net.Conn` | `Dialer` に `erased clk : Cap Clock` を足す (§12.3)。経路に依らない誤りの語彙 `TransportError` を足す (§12.8) |
| `Std.Net.Http` | `dial` に `clk` を渡す。`Show HttpError` の `Io e` が `TransportError` の語を出す (§12.8)。https の扱いはこれまでどおり `Dialers` の選択だけ |
| 試験 | `net_conn_types`・`net_http_transport` の偽の `Dialer` に `clk` を足す。TLS の試験は §12.11 |
| Dockerfile | `libssl-dev` を別の層で足す (§12.12) |

### 12.2 API (`Std.Net.Tls`)

```
data TlsOptions                                   -- 構築子は private。関数で変える
defaultTlsOptions : TlsOptions                    -- 信頼する CA は OS の既定の場所だけ
withCaPem   : String -> TlsOptions -> TlsOptions  -- PEM の文字列の CA (1 つ以上) を、信頼する CA に足す
withCaFile  : String -> TlsOptions -> TlsOptions  -- PEM のファイルの CA を足す
withResolve : String -> String -> TlsOptions -> TlsOptions   -- 名前 → 数値のアドレス (TCP のつなぎ先だけ)

dialer      : TlsOptions -> Dialer                -- TLS の Dialer
dialersWith : TlsOptions -> Dialers               -- MkDialers plainDialer (Just (dialer o))
dialers     : Dialers                             -- dialersWith defaultTlsOptions
get         : (erased net, erased clk, String, lin k : Result HttpError Response -> IO ()) -> IO ()   -- Http.get の https 版
```

- **検証を弱める設定は作らない。** 足せるのは「信頼する CA を足す」(`withCaPem`・`withCaFile`) だけで、検証を止める・ホスト名の照合を止める・TLS 1.1 以下を許す設定はない。試験の CA は信頼の追加で通す。
- `withResolve name addr` は、TCP のつなぎ先だけを `addr` (数値のアドレス) にする (curl の `--resolve` と同じ)。証明書は URL の host (`name`) で照合するので、検証は弱まらない。試験はこれで「名前の証明書」をループバックで試す (§6.2 のとおり名前解決を使わない。`localhost` は IPv4 と IPv6 のどちらに解決されるかが環境で違う)。
- 使い方: `H.fetch net clk (H.withDialers (T.dialersWith (T.withCaPem pem T.defaultTlsOptions)) H.defaultOptions) req k`。`H.get` は平文だけのまま (§3.2) で、https を使うプログラムは `T.get` か `withDialers` を使う。こうして `Std.Net.Http` だけを使うプログラムは `Std.Net.Tls` を読み込まず、libssl にリンクしない (§12.9)。
- 設定の誤り (読めない CA のファイル、CA が 1 つもない PEM) は、`dial` の時に `Err (transportError BadTrustAnchor)` になる (設定の関数は純粋なので、その場では検査しない)。

### 12.3 接続と握手 (handshake) の期限 (ADR-381)

`dialer o` の `Dialer` は、`(net, clk, host, port, ms, k)` で次を行う。

1. `start <- monotonic clk`。**期限 `deadline = start + ms` は、TCP の接続と握手の全体にかかる** (待ち 1 回ごとではない)。HTTP は `ms` に `min(connectMs, 全体の残り)` を渡す (§6.2) ので、https では `connectMs` が「接続 + 握手」の上限になる。
2. `withResolve` に `host` があればそのアドレス、なければ `host` へ `Std.Net.connectTimeout net addr port ms` でつなぎ、`setNodelay`。
3. `SSL_CTX` と `SSL` を作って設定する (§12.4)。失敗すれば、作ったものを解放し socket を閉じて `Err` (§12.6)。
4. 握手の繰り返し (下)。成功すれば状態の `MVar` を作り、`k (Ok (MkConn h h (tlsOps clk cell)))`。

握手の繰り返し 1 回は、この順序で行う:

```
ERR_clear_error()
r <- SSL_do_handshake(ssl)
e <- SSL_get_error(ssl, r)                 -- r == 1 なら成功
失敗 (SSL・SYSCALL) なら、ここで検証の結果と理由を読んで値 (TransportError) にする (§12.5)
ERR_clear_error()                          -- ここまで待ちを挟まない
送り出し: wbio にたまった暗号文 (BIO_ctrl_pending) を全部 BIO_read で取り出し、
          sendSomeTimeout で全部送る (待ち 1 回ごとに ms = deadline - now。0 以下なら Err timedOut)
値に従って動く:
  成功                      → §12.5 の検証の結果をもう一度確かめる
  SSL_ERROR_WANT_READ       → 相手の暗号文が要る: recvTimeout sock 16384 (deadline - now)
                              Ok d   → BIO_write(rbio, d) して繰り返す
                              Ok ""  → 相手が握手の途中で閉じた: HandshakeFailed
                              Err e  → Err e (時間切れは timedOut)
  SSL_ERROR_WANT_WRITE      → メモリ BIO の wbio は満杯にならないので起きない。起きたら TlsFailure
  失敗                      → 読んでおいた値で解放して Err (送り出し (警告の送信) が失敗しても、この値を返す)
```

- **`ERR_clear_error` から値を作り終えるまで、待ちを挟まない (レビューの必須 1)。** 送り出しは socket を待つことがあり、その間にイベントループが別の接続の `ERR_clear_error` を走らせうる。待ち行列を途中で消されると、`SSL_get_error` が 1 (理由 267) から 5 (理由 0) に変わり、誤りの種類が失われる (OpenSSL 3.0.13 で確かめられた)。そこで `SSL_get_error`・検証の結果・理由を先に値にしてから送り出す。`SSL_read`・`SSL_write`・`SSL_shutdown` も同じ順序にする。
- **送り出しは、値に従って待つ (受信する) 前に必ず行う。** `SSL_do_handshake` が `WANT_READ` を返すとき、wbio には相手に送るべき ClientHello などがある。送らずに待つと、双方が待って期限まで止まる。
- **待ちの後は、`MVar` から `Phase` を取り直す。** 待ちをまたいで `Session` のポインタを持ち続けない。取り直した `Phase` が `Closed` なら `Err (MkIOError 9)` (`EBADF`)。握手の間は `MVar` がまだないので、`Session` は `dial` の継続だけが持つ (ほかから閉じられない)。
- 握手の時間切れは `Err timedOut` (`Std.Net.timedOut`) で、HTTP は `Timeout Connect` (全体の期限が短くしていれば `Timeout Total`) にする。
- 期限を測るので、`Dialer` は `erased clk : Cap Clock` を受け取る (§9.1 の変更)。`erased` なので実行時の費用はない。平文の `Dialer` は使わない。`Std.Net.Http` は `dial` に `clk` を渡すだけ。代わりに「待ち 1 回ごとの `ms`」で済ませると、1 バイトずつ 1 秒ごとに握手を送る相手に、期限なく引き止められる (§6.2 の送信と同じ問題)。

### 12.4 `SSL_CTX` と `SSL` の設定 (ADR-381・ADR-382)

- **`SSL_CTX` は `dial` ごとに 1 つ作る。** `SSL_new` は `SSL_CTX` の参照数を増やすので、`SSL_new` の直後に `SSL_CTX_free` を呼び、以後は `SSL` だけを持つ (`SSL_free` が最後の参照を外して `SSL_CTX` も解放する)。解放の対象が 1 つになり、§12.6 の経路が単純になる。設定ごとに共有する案は、共有した `SSL_CTX` を解放する場所 (ライブラリの終了処理つきの値) がランタイムにないので採らない (§12.13)。
- `SSL_CTX_new(TLS_client_method())`。
- `SSL_CTX_ctrl(ctx, SSL_CTRL_SET_MIN_PROTO_VERSION = 123, TLS1_2_VERSION = 0x0303, NULL)` (`SSL_CTX_set_min_proto_version` はマクロなので、関数 `SSL_CTX_ctrl` を呼ぶ)。上限は付けない (TLS 1.3 を使う)。戻り値が 0 なら `TlsFailure` (設定が効いたことを確かめる)。
- `SSL_CTX_set_options(ctx, SSL_OP_NO_RENEGOTIATION)` (`1 << 30`。OpenSSL 3 では関数)。TLS 1.2 の再交渉を断る。再交渉があると `SSL_write` が `WANT_READ` を返しうるが、これで起きない。`SSL_OP_IGNORE_UNEXPECTED_EOF` は付けない (§9.2 の 3)。
- `SSL_CTX_set_verify(ctx, SSL_VERIFY_PEER, NULL)`。
- `SSL_CTX_set_default_verify_paths(ctx)` (OS の CA。`SSL_CERT_FILE`・`SSL_CERT_DIR` に従う。パスをコードに書かない)。
- `withCaPem` の PEM は `BIO_new_mem_buf` と `PEM_read_bio_X509` の繰り返しで読み、`X509_STORE_add_cert(SSL_CTX_get_cert_store(ctx), x)` で足して `X509_free` する。1 つも読めなければ `BadTrustAnchor`。`PEM_read_bio_X509(bio, NULL, NULL, "")` と、パスワードの引数 `u` に空の文字列を渡す (暗号化された PEM が端末にパスワードを聞かない)。**NULL が返ったときは、最後の誤り (`ERR_peek_last_error`) が `ERR_LIB_PEM` (9) の `PEM_R_NO_START_LINE` (108) のときだけ正常な終わりとし、それ以外は `BadTrustAnchor`** (レビューの必須 3。1 つ目が正しく 2 つ目が壊れた PEM は理由 100 になり、黙って 1 つ目だけを使ってはならない)。読み終えたら `ERR_clear_error` で消す。`withCaFile` は `SSL_CTX_load_verify_locations(ctx, path, NULL)` (0 なら `BadTrustAnchor`)。
- `ssl <- SSL_new(ctx)`、`rbio <- BIO_new(BIO_s_mem())`、`wbio <- BIO_new(BIO_s_mem())`、`SSL_set_bio(ssl, rbio, wbio)` (BIO の所有が `SSL` に移る。以後は `SSL_free` が BIO も解放する)、`SSL_set_connect_state(ssl)`。
- host の名前と IP:
  - host が IP のリテラル (4 つの `dec-octet`、または `:` を含む。HTTP は IPv6 を角括弧なしで渡す) なら、`X509_VERIFY_PARAM_set1_ip_asc(SSL_get0_param(ssl), host)` で IP アドレスを照合し、**SNI は付けない** (RFC 6066 §3: SNI に IP は入れない)。
  - それ以外は、`SSL_ctrl(ssl, SSL_CTRL_SET_TLSEXT_HOSTNAME = 55, TLSEXT_NAMETYPE_host_name = 0, name)` で SNI を付け、`SSL_set1_host(ssl, name)` で名前を照合する。名前の末尾の `.` は 1 つ取って渡す。
  - **名前の照合を無効にする入力を、接続の前に拒む (レビューの必須 2)。** `dialer` は公開で、`Conn.dial` から HTTP の `nameOk` を通らずに呼べる。末尾の `.` を 1 つ取った後に、空の名前 (`""`・`"."`。`SSL_set1_host` は空の名前で 1 を返し、照合なしで検証が通る)、先頭の `.` (`".a.invalid"` は「すべての下位の名前」と読まれ、`www.a.invalid` の証明書が通る)、NUL・制御文字・空白・0x80 以上を含む名前は `Err (transportError HostMismatch)` にする (TCP の接続もしない)。
  - `SSL_set_hostflags(ssl, X509_CHECK_FLAG_NEVER_CHECK_SUBJECT (0x20) | X509_CHECK_FLAG_NO_PARTIAL_WILDCARDS (0x4))`。0x20 がないと、DNS の SAN のない証明書 (CN だけ、IP の SAN だけ) が CN で通る。
  - 照合の関数が 0 を返せば `TlsFailure`。
- 暗号文の受け渡しに使う 16 KiB の作業領域 (`mallocBytes 16384`) を `dial` ごとに 1 つ持ち、`SSL` と一緒に解放する。

### 12.5 OpenSSL の誤りの読み方 (ADR-382)

- **SSL の操作 (`SSL_do_handshake`・`SSL_read`・`SSL_write`・`SSL_shutdown`) の直前に、必ず `ERR_clear_error()` を呼ぶ。** `SSL_get_error` はスレッドの誤りの待ち行列も見るので、前の操作 (別の接続を含む) の残りがあると、成功した操作を失敗と読む。
- `SSL_get_error` の意味 (メモリ BIO のとき):
  - `SSL_ERROR_WANT_READ` (2): `SSL` が rbio の暗号文を使い切り、相手の次のバイトが要る。**socket から読んで rbio に書いてから、同じ操作をやり直す。** 読む前に wbio の送り出しをする (握手の応答、TLS 1.3 の KeyUpdate の応答)。
  - `SSL_ERROR_WANT_WRITE` (3): wbio のメモリ BIO は大きさの上限がないので起きない。起きれば内部の誤り (`TlsFailure`)。
  - `SSL_ERROR_ZERO_RETURN` (6): 相手の `close_notify` を受けた。正しい終わり (§12.7)。
  - `SSL_ERROR_SSL` (1)・`SSL_ERROR_SYSCALL` (5): 失敗。**`SSL` は使えなくなり、`SSL_shutdown` を呼んではならない** (OpenSSL の文書の規則)。状態を `Failed` にする。
- 失敗の後の読み方 (§12.8 の語彙に写す):
  1. `SSL_get_verify_result(ssl)` が `X509_V_OK` (0) でなければ、その値で決める (証明書の誤りは、待ち行列では `SSL_R_CERTIFICATE_VERIFY_FAILED` 1 つにまとまって区別できない)。
  2. そうでなければ `ERR_peek_error()` の最初の誤り `e` を見る。`e` の第 31 ビット (`ERR_SYSTEM_FLAG`) が立っていれば OS の誤りで `TlsFailure`。**次に、ライブラリ `(e >> 23) & 0xFF` (`ERR_GET_LIB`) が `ERR_LIB_SSL` (20) であることを確かめる (レビューの必須 6)。** 違えば、同じ理由の数をほかのライブラリのものと取り違えないよう、握手では `HandshakeFailed`、握手の後は `TlsFailure`。SSL なら理由 `e & 0x7FFFFF` (`ERR_REASON_MASK`。`ERR_GET_LIB`・`ERR_GET_REASON` はインラインの関数なので、同じ計算を CirkaLang で書く) を表で読む。
  3. 待ち行列を読み終えたら `ERR_clear_error()`。誤りの文字列 (`ERR_error_string`) は版で文言が変わるので、出力にも誤りの値にも入れない。
- 握手が成功しても、`SSL_get_verify_result(ssl) == 0` と `SSL_get0_peer_certificate(ssl) != NULL` をもう一度確かめる (どちらかが破れれば `CertUntrusted`)。`SSL_VERIFY_PEER` があれば起きないが、設定の誤りで検証が外れても黙って通らないようにする。
- **復号済みで `SSL` の中に残った平文を、socket を待つ前に必ず読む。** `recvOp` は毎回まず `SSL_read` を呼び、`WANT_READ` が返ったときだけ socket を待つ。`SSL_read` に渡す大きさは `min(n, 16384)` なので、1 つのレコード (16 KiB まで) の平文が `n` より大きければ、残りは `SSL` の中 (`SSL_pending` > 0) に残る。次の `recvOp` の `SSL_read` が、socket に触れずにそれを返す。rbio に残った暗号文 (次のレコードの一部) も同じで、`SSL_read` が先に使う。「`SSL_pending` を見てから待つ」の検査を別に書く必要はなく、順序で保証する。

### 12.6 状態・所有・解放 (ADR-381)

接続の状態は、操作の表の関数が閉じ込める `MVar Phase` に置く (`many ops` の関数の値は非線形なので、`MVar` (共有できる値) を閉じ込められる)。

```
private data Session { MkSession (Ptr Ssl) (Ptr CChar); }        -- SSL (BIO を含む), 16 KiB の作業領域
private data Phase {
  Open Session String;      -- 使える。String は socket にまだ送れていない暗号文
  ReadOnly Session IOError; -- socket への送信が OS の誤り (これ) で失敗した。読みだけ使える (§8.1)
  Failed Session IOError;   -- SSL の致命的な誤り。以後の操作はこの誤り。close_notify は送らない
  Closed;                   -- 解放済み
}
```

- **`MVar` は、待ちをまたいで空にしない。** 取り出し (`takeMVar`) と戻し (`putMVar`) は、socket を待つ前に同じ同期の段で行う。1 つの `Conn` の操作は線形性で順に並ぶので、普通は取り合いはない。
- **`SSL`・BIO・作業領域に触れる区間は、すべて `takeMVar` と `putMVar` の間で行う** (レビューの指摘)。区間の中では待たず、継続 `k` も呼ばない。`MkConn`・`MkOps` は公開で `Ops` は制限なしなので、利用者は表を分解して同じ操作を 2 つのスレッドから呼べる。そのとき一方の `closeOp` は、もう一方が `Phase` を戻すまで `takeMVar` で待つので、`SSL_read` の最中の `SSL_free` は起きない。区間で決めた「次にすること」(結果を返す・送る・待つ) は値にして、`putMVar` の後で行う。待ちの後に取り出した `Phase` が `Closed`・`Failed` なら、そのまま戻す。送っている最中の暗号文は `Phase` から取り出しておき (二重に送らない)、時間切れで残った分は、その間に足された分の前に戻す。
- **`SSL` を解放するのは 2 か所だけ:**
  1. `dial` の失敗 (§12.3 の 3・4): `SSL` を作った後の失敗はすべて 1 つの関数 `abortDial` を通り、`SSL_free` (BIO と `SSL_CTX` も) → 作業領域の `freeBytes` → `ERR_clear_error` → socket の `N.close` → `k (Err e)` の順に行う。`SSL_new` の前の失敗は `SSL_CTX_free` と `N.close`。`BIO_new` の片方が失敗したら、もう片方を `BIO_free` してから同じ経路。
  2. `closeOp`: `Phase` を `Closed` に替えて (2 回目の `closeOp` は socket を閉じるだけ)、`Open` なら §12.7 の `close_notify` を送り、`Open`・`ReadOnly`・`Failed` のいずれでも `SSL_free` と `freeBytes` をしてから `N.close`。
- **ほかの経路はない:** `Conn` は `Drop`・`Release` を持たない線形な型なので、捨てれば型の誤り (E0302) になり、HTTP は `finish` (§3.2) で必ず `closeConn` を呼ぶ。v0.1.0 の CirkaLang には巻き戻る例外がなく、`panic`・`exit` はプロセスを終える (そのとき生きている値はリークに数えない、05-runtime.md §6.1)。利用者が `MkConn` を自分で分解して表を捨てれば `SSL` は解放されないが、これはリーク (安全性の違反ではない) で、`Std.Net.Conn` の文書に書く。
- `Closed` の後の `recvOp`・`sendOp` は `Err (MkIOError 9)` (`EBADF`) を返し、解放した `SSL` に触れない (二重解放と解放後の使用は、`Phase` の 1 か所で防ぐ)。
- 状態の `MVar` と閉じ込めた関数は、`closeConn` が `Conn` を消費した後に参照数で解放される。ランタイムの数えるリークは 0。C の側 (`SSL`・BIO・`SSL_CTX`・作業領域) は valgrind で 0 (§12.11)。
- **トップレベルの値:** `dialers`・`defaultTlsOptions` は、使うプログラムでは毎回の実行の初めに評価される値にし、時間で変わる経路 (握手の失敗の時だけ) でだけ評価されるトップレベルの値を作らない (P4-2a の教訓。`skip-backend: interp` の試験は、ネイティブの実行ごとに終了時の生きている値の数が同じでなければならない)。

### 12.7 送信・受信・終わり (ADR-381)

**操作ごとの期限。** `recvOp`・`sendOp` の `ms` は、その操作の全体の期限 (`opDeadline = now + ms`) にする。1 回の操作が socket を何度も待っても、合計は `ms` を超えない。HTTP は操作ごとに `ms = min(idleMs, 全体の残り)` を渡す (§6.2) ので、全体の期限の超過は操作 1 回分に収まる。`clk` は `dial` が受け取ったものを、表の関数が `erased` のまま閉じ込める。

**`sendOp` は、最初に送り残しの暗号文 (`Open` の `String`) を送る。** 送れないうちに期限が来れば `Err timedOut` で、`Conn` は使えるまま (送り残しは状態に残る)。`recvOp` の順序は下 (読める平文を先に返す)。

**C に渡すのは使うバイトだけ (レビューの必須 5)。** `withCString d` は文字列の全体を写すので、8 MiB の `POST` を 16 KiB ずつ送ると約 512 × 8 MiB ≈ 4 GB を写すことになる。`sendOp` は `Data.String` のバイトの切り出し (`S.fromStr (S.slice (S.toStr d) off (off + m))`) で `m` バイトだけを取り、その長さ (バイト数) を `SSL_write` に渡す。文字列は NUL や UTF-8 でないバイトを含みうるので、長さは常にバイト数で渡し、NUL で終わりを決めない。`BIO_write` も同じ。

**長さ 0 の操作 (レビューの指摘)。** `sendOp` で送る残り (`len d - off`) が 0 以下なら、`SSL` に触れずに `Ok 0`。`recvOp` の `n` が 0 以下なら、`SSL` に触れずに `Err (MkIOError 22)` (`EINVAL`)。`Ok ""` は正しい終わりを意味するので使わない。`SSL_write`・`SSL_read` に 0 以下を渡すと `Failed` になりうるからである。

**`sendOp sock ses d off ms`:**
1. 送り残しを送る (上)。
2. `m = min(16384, len d - off)` バイトだけを切り出して C に渡し、`SSL_write` (1 レコード)。メモリ BIO なので必ず全部受け取る。`SSL_write` が失敗すれば `Failed`。
3. wbio の暗号文を全部取り出して送る。期限までに全部送れれば `Ok m`。送り切れなければ、残りを状態に入れて **`Ok m`** (平文は `SSL` が受け取ったので、`Err` を返すと呼び手が同じ平文を送り直してしまう)。残りは次の操作の 1 で送る。
4. socket の送信が時間切れ以外の誤り (`EPIPE`・`ECONNRESET` など) で失敗すれば、`ReadOnly` にして送り残しを捨て、その誤りを返す。以後の `sendOp` も同じ誤り、`recvOp` は送り出しをせずに読む。これで §8.1 (送信の失敗の後に応答を 1 回読む) が TLS でも働く。

**`recvOp sock ses n ms`** (レビューの必須 4: 読める平文を、送り残しの送信の待ちより先に返す):
1. 送り残しを、待たない送信 1 回で送る (`ReadOnly` では飛ばす)。
2. `SSL_read(ssl, buf, min(n, 16384))`、その後 wbio にたまった暗号文を送り残しに足す (TLS 1.3 の KeyUpdate の応答など)。
3. `> 0` なら `Ok (peekCStringLen buf r)` (送り残しは状態に残し、次の操作が送る)。`ZERO_RETURN` なら `Ok ""` (`close_notify` を受けた正しい終わり)。
4. `WANT_READ` のときだけ、送り残しを期限まで送り、それから `recvTimeout sock 16384 (opDeadline - now)`: `Ok d` は `BIO_write(rbio, d)` して 2 へ。`Err e` はそのまま (時間切れなら `Conn` は使えるまま。rbio の途中のレコードは残る)。
   - **`recvOp` の中の送信が `EPIPE` などで失敗しても、その誤りを返さない。** `ReadOnly` にして読み続ける (応答が既に届いているかもしれない。§8.1)。送信の時間切れは、期限が来たので `Err timedOut`。
5. **`Ok ""` (TCP の FIN) なら、`BIO_ctrl(rbio, BIO_C_SET_BUF_MEM_EOF_RETURN = 130, 0, NULL)` で rbio を「終わり」にして 2 へ。** 既定のメモリ BIO は空のとき「後でもう一度」(-1) を返すので、これをしないと `SSL` は FIN を知らない。`close_notify` を受けた後なら 3 の `ZERO_RETURN`、受ける前なら OpenSSL 3 は `SSL_ERROR_SSL` と理由 `SSL_R_UNEXPECTED_EOF_WHILE_READING` (294) を返す。
6. `SSL_ERROR_SSL`・`SYSCALL` は `Failed`。FIN の後で理由が 294 (または `SYSCALL` で待ち行列が空) なら **`Err truncated`** (§9.2 の 3)、ほかは §12.8 の語彙の誤り。

**`closeOp sock ses`** (`IO ()` で、継続を持たないので待てない):
- `Open` のときだけ、`close_notify` を **1 回だけ** 試す: `SSL_shutdown(ssl)` を 1 回呼び (相手の `close_notify` は待たない。RFC 8446 §6.1 は片方向の終わりを許す)、送り残しと wbio の暗号文を、待たない送信 1 回 (`cirka_sock_send`。`Std.Net.Tls` が `extern "cirka"` で同じ型を宣言する。`MSG_NOSIGNAL` を通る) で送る。送れなかった分は捨てる (socket の緩衝が満杯の相手に `close_notify` が届かないだけで、クライアントは読み終えている)。
- `Failed`・`ReadOnly` では送らない。その後 §12.6 の解放と `N.close`。
- 相手が `close_notify` を送らずに閉じた場合: 本体の長さが決まっている応答 (`Content-Length` を読み切った・最後のチャンクの後) では HTTP がもう読まないので誤りにならない。close-delimited の本体では 5・6 の `Err truncated` が HTTP の `Truncated` になる (§5.2 の 4)。

### 12.8 誤りの写し方 (ADR-382)

`Dialer` と `Ops` の誤りの型は `IOError` (errno) のまま変えず、TLS の失敗は **errno と重ならない番号の `IOError`** で表す。番号と名前は経路に依らない語彙として `Std.Net.Conn` に置く (libssl に触れない。Schannel・Security も同じ語彙に写す)。

```
data TransportError deriving (Eq, Show) {
  CertUntrusted;        -- 信頼する CA に届かない (自己署名を含む。X509: 2, 18, 19, 20, 21)
  CertExpired;          -- X509: 10
  CertNotYetValid;      -- X509: 9
  CertInvalid Int;      -- そのほかの証明書の誤り (X509 の番号)
  HostMismatch;         -- 名前・IP が証明書と合わない (X509: 62, 64)
  ProtocolRefused;      -- TLS 1.2 以上で合意できない (理由 1070, 258, 191, 267)
  PeerAlert Int;        -- 相手の警告 (alert) による失敗 (理由 1000 + 警告の番号)
  HandshakeFailed;      -- ほかの握手の失敗 (握手の途中で閉じられたを含む)
  BadTrustAnchor;       -- 足した CA が読めない
  TlsFailure;           -- 握手の後の致命的な誤り・内部の誤り・OS の誤り
}
transportError   : TransportError -> IOError            -- MkIOError (1000000 + 番号)
transportErrorOf : IOError -> Maybe TransportError
```

- 番号は 1000000 から始める。Linux・macOS の errno (200 未満) と Windows の WSA (10000 台)・Win32 の誤り (16000 未満) のどれとも重ならない。番号の割り当ては `Std.Net.Conn` の表 1 か所に書く (`CertInvalid n` は 1000100 + n、`PeerAlert n` は 1001000 + n)。
- 理由の数は OpenSSL 3 の `sslerr.h` の値 (`SSL_R_TLSV1_ALERT_PROTOCOL_VERSION` 1070、`SSL_R_UNSUPPORTED_PROTOCOL` 258、`SSL_R_NO_PROTOCOLS_AVAILABLE` 191、`SSL_R_WRONG_SSL_VERSION` 266 / `SSL_R_WRONG_VERSION_NUMBER` 267、`SSL_R_UNEXPECTED_EOF_WHILE_READING` 294、警告は 1000 + 番号)。`Std.Net.Tls` に名前つきの定数で書く。
- HTTP: `Dialer` の `Err e` は §6.2 の `ioError` を通り、`timedOut` は `Timeout`、`truncated` は `Truncated`、ほかは `Io e`。`HttpError` に構築子を足さない (`Std.Net.Http` は TLS を知らないまま)。利用者は `Io e` の `transportErrorOf e` で TLS の失敗を見分ける。
- `Show HttpError` の `Io e` は、`transportErrorOf e` が `Just t` なら `Io (show t)` の形で語を出す (`Show IOError` の `strerror` は未知の番号に `Unknown error 1000002` を出すため)。errno の誤りの印字は変わらない (P4-3a の期待出力は変わらない)。

### 12.9 libssl は使うプログラムにだけ (§9.2 の 4、ADR-383)

- `extern "C" link "ssl" link "crypto"` は `Std/Net/Tls.cirka` だけに書く。CirkaLang はプログラムが読み込んだモジュールの `link` だけを集める (08-ffi.md §7.3) ので、`Std.Net.Tls` を `import` しないプログラムの `libs` に `ssl` は入らない。
- 試験: `tests/cirkalang.rs` に `cirkalang_tls_link_scope` を足す (Linux だけ)。
  1. `net_http_basic.cirka` (`Std.Net.Http` だけ) と `net_tls_basic.cirka` を Core まで翻訳し、`Program` の `libs` に `ssl`・`crypto` が前者にはなく後者にはあることを確かめる。
  2. 両方をネイティブにリンクし、`readelf -d` の `NEEDED` に `libssl.so.3` が前者にはなく後者にはあることを確かめる (リンカに `--as-needed` が付いていても付いていなくても、結果で確かめる)。`readelf` は binutils (イメージにある)。
  - `net_tls_basic` は `-- requires: lib:ssl lib:crypto` で、なければ試験を飛ばす (macOS・Windows)。

### 12.10 Windows・macOS とクロスビルド

- `Std.Net.Tls` は読み込んだプログラムだけが翻訳する。CI のクロスビルド (cirka・achc・ランタイム) と、遠隔の試験が使うプログラムは読み込まないので、影響はない。
- TLS の実行試験は `-- requires: lib:ssl lib:crypto` で、`libssl.so` のない環境 (macOS・Windows) では飛ばす。
- Schannel・Security は、同じ `TlsOptions`・`dialer`・`dialers` の API と §12.8 の語彙で、別のモジュール (P4-4 以降) に足す。HTTP と `Conn` は変わらない。

### 12.11 試験 (ADR-383)

**鍵と証明書は試験の実行時に作り、git に入れない** (push の前の検査は秘密鍵を拒む)。試験の C の補助 (`<name>.c`、`-- requires: lib:ssl lib:crypto`。BUG-0290 の後は `lib:` の要求が補助のリンクの引数になる) が OpenSSL の API でメモリの中に作る:

- 鍵: `EVP_PKEY_Q_keygen(NULL, NULL, "EC", "P-256")` (速い。RSA は作るのが遅い)。
- CA: 自己署名、`basicConstraints=critical,CA:TRUE`、`keyUsage=keyCertSign`。葉の証明書: CA の署名、`subjectAltName` を `X509V3_EXT_conf_nid` で付ける。
  - 良い名前の葉 (`DNS:` に試験の名前。`.invalid` の名前を使い、実在の名前に触れない)、IP の葉 (`IP:` にループバックの IPv4 アドレス)、名前だけの葉 (IP で接続すると `HostMismatch`)。
  - 期限切れの葉: `X509_gmtime_adj(notBefore, -2 日)`・`X509_gmtime_adj(notAfter, -1 日)`。まだ有効でない葉: `notBefore` を +1 日。
  - 自己署名の葉 (CA を通さない。信頼に足さないので `CertUntrusted`)。
- CA の PEM は `PEM_write_bio_X509` でメモリの BIO に書き、`tls_test_ca_pem()` が文字列で返す (試験は `peekCString` で読んで `withCaPem` に渡す)。**ディスクには書かない。** 例外は `withCaFile` の試験 1 つで、`tls_test_ca_file()` が `TMPDIR` (なければ `/tmp`) に `mkstemp` で公開の証明書だけを書き、`tls_test_join()` が消す。秘密鍵はどこにも書かない。

**ループバックの TLS サーバ** は C の補助のスレッドで動かす (`tls_test_serve(mode, conns) -> port`: ループバックの port 0 で listen して番号を返し、スレッドで `conns` 回受け付ける。`tls_test_join() -> 受け付けた数`: スレッドを待ち、作ったものを全部解放する)。

- サーバは普通の `SSL_set_fd` の blocking の OpenSSL のサーバで、`SO_RCVTIMEO`・`SO_SNDTIMEO` (10 秒) で決して止まらない。
- サーバのスレッドは `pthread_sigmask` で自分だけ `SIGPIPE` を止める (相手が先に閉じたとき、`write(2)` の SIGPIPE で試験のプロセスが止まらない)。プロセスの設定は変えないので、クライアントが SIGPIPE で止まらないことの試験は意味を保つ。
- サーバは握手の後に `SSL_get_servername` を記録し、試験はそれを出力する (名前で接続すれば `good.invalid`、IP で接続すれば SNI なし。§12.4)。
- `accept` も止まらないよう、listen の socket に `SO_RCVTIMEO` (20 秒) を付ける (クライアントが接続の前に失敗しても `tls_test_join` が止まらない)。
- `mode` で証明書と振る舞いを選ぶ: `Content-Length` の応答、チャンクの応答、`close_notify` を送ってから閉じる close-delimited、**`close_notify` を送らずに socket を閉じる close-delimited** (`SSL_shutdown` を呼ばずに `close`)、要求の本体の大きさを返す、握手の直後に閉じる、16 KiB の 1 レコードを送って黙る、**TLS 1.1 だけ** (`SSL_CTX_set_security_level(ctx, 0)`・`SSL_CTX_set_min_proto_version(TLS1_VERSION)`・`max TLS1_1_VERSION`・`@SECLEVEL=0`)。
- TLS を話さない相手 (受け付けて黙る、偽のレコードの頭を 1 バイトずつ送る) は、CirkaLang の `Std.Net` と `Std.Async.after` で試験の中に書く。

**試験の一覧** (`tests/cirkalang/run/v010/`。`-- syntax: v2`、リーク検査あり、valgrind あり):

| ファイル | 内容 | 実行 |
|---|---|---|
| `net_tls_pure.cirka` | IP のリテラルの判定、`TransportError` の番号の往復と `show`、`Show HttpError` の `Io` の印字、設定の関数 (ネットワークなし) | インタプリタとネイティブ (`requires: lib:ssl lib:crypto`。`libs` に `ssl` があるのでインタプリタも `libssl.so` を開く) |
| `net_tls_basic.cirka` | 試験の CA (`withCaPem`) で HTTPS の GET (`Content-Length`・チャンク・`close_notify` つきの close-delimited)、`withCaFile` で同じ、1 MiB の本体、1 MiB の `POST` (送信の区切りと送り残し)、`T.dial` の `Conn` に `n = 7` で読み続けて、16 KiB のレコードの残りを socket を待たずに読み切る (`SSL_pending` の規則。待てば `idleMs` の 2 秒で `Timeout` になる)、`withResolve` | ネイティブだけ |
| `net_tls_verify.cirka` | 期限切れ (`CertExpired`)、まだ有効でない (`CertNotYetValid`)、ホスト名の不一致 (`HostMismatch`)、信頼に足していない自己署名 (`CertUntrusted`)、CA を足さない既定の設定で試験の CA の証明書 (`CertUntrusted`)、IP の SAN の証明書に IP で接続 (成功)、名前だけの証明書に IP で接続 (`HostMismatch`) | ネイティブだけ |
| `net_tls_close.cirka` | `close_notify` なしで切れた close-delimited の本体 (`Truncated`)、`Content-Length` を読み切った後の `close_notify` なし (成功)、握手の直後に閉じる相手に 8 MiB の `POST` (SIGPIPE で止まらず `Io` の `EPIPE`・`ECONNRESET`)、`closeConn` の 2 回目 (偽の分解で確かめる。何も起きない) | ネイティブだけ |
| `net_tls_protocol.cirka` | TLS 1.1 だけのサーバ (`ProtocolRefused`)。**イメージの OpenSSL の既定が自分で 1.1 を断ることがあるので、この試験は最小の版の設定が効くことの証明にならない** (試験の注に書く)。設定が効くことは `SSL_CTX_ctrl` の戻り値 (0 なら `TlsFailure`) で確かめる。TLS 1.2 だけのサーバとの成功 (既定の相手は 1.3 で合意するので、これがないと 1.2 の経路が走らない) | ネイティブだけ |
| `net_tls_names.cirka` | §12.4 の名前の入力 (`""`・`"."`・`".a.invalid"`) を `withResolve` でループバックに向け、すべて拒む。CN だけの証明書は `HostMismatch`。2 つ目が壊れた PEM は `BadTrustAnchor` | ネイティブだけ |
| `net_tls_concurrent.cirka` | 2 つの接続を同時に: 一方が検証の失敗を繰り返す間に、もう一方の大きな本体が壊れずに届き、失敗する側は毎回同じ `TransportError` (必須 1 の待ち行列の混線の試験)。要求の本体を読み切らずに応答して閉じるサーバでも、応答を読める (必須 4 と §8.1) | ネイティブだけ |
| `net_tls_deadline.cirka` | 受け付けて黙る相手 (`Timeout Connect`)、**偽のレコードの頭を 100 ms ごとに 1 バイト送る相手に `connectMs` 500 で `Timeout Connect` になり、かかった時間が 3 秒未満** (待ち 1 回ごとの期限なら、1 バイトずつ届くので止まらない。時間は印字せず真偽だけを出す) | ネイティブだけ |
| `cirkalang_tls_link_scope` (Rust) | §12.9 | ネイティブ (Linux) |

- 実装での置き場所: `net_tls_protocol` の 2 つは `net_tls_close` (TLS 1.1) と `net_tls_basic` (TLS 1.2 だけ) に、`net_tls_names` の内容は `net_tls_verify` に、`net_tls_concurrent` の「本体を読み切らずに応答して閉じる」は `net_tls_close` に入れた。C の補助の本体は `net_tls_server.h` 1 つで、各試験の `net_tls_<名前>.c` はそれを `#include` するだけ。
- `net_tls_concurrent` の失敗する側は TLS 1.1 だけのサーバにした (`ProtocolRefused` は待ち行列の理由 1070 から来る。`CertExpired` は `SSL_get_verify_result` から来るので、待ち行列が混ざっても変わらない)。ただし小さな送信は socket を待たないので、混線が起きる機会は保証されない。この試験が示すのは「同時に動かしても結果が変わらない」ことだけで、混線がないことの証明ではない。
- `net_tls_close` の 413 の場合は本体が 16 KiB で送信が成功するので、`ReadOnly` の経路 (送信の失敗の後に応答を読む) は通らない。この経路は試験していない (時間に依存する試験は足さない)。
- 長さ 0 の `sendConn` (`Ok 0`) と `recvConn` (`Err` の `EINVAL`、その後も同じ接続で読める) は `net_tls_basic` で確かめる。
- ネイティブだけの理由: socket とイベントループは MIR のインタプリタが動かさない (§10 と同じ `-- skip-backend: interp`)。C の補助のスレッドも同じ。
- 出力は決定的にする: アドレス・port・時刻・OpenSSL の誤りの文字列・errno の数値を出さない。誤りは `TransportError` の `show` か `HttpError` の構築子の名前で出す。
- valgrind: OpenSSL 3 は終了時に `OPENSSL_cleanup` で大域の領域を解放する。libcrypto の中の誤りの報告が出た場合は、試験を飛ばさず、補助の側の問題か OpenSSL の既知の報告かを調べて報告する (抑制のファイルは足さない)。
- `scripts/ci.sh` が「イメージに要求のすべてがある」ことを確かめているなら、`lib:ssl`・`lib:crypto` を足す。

### 12.12 Docker のイメージ

- `libssl-dev` を別の層で足す (`libssl.so` の結合用の名前と見出し。`libssl3` は既にある)。`openssl` のコマンドは要らない (鍵と証明書は C の API で作る)。既存の層の後に置き、上の層の cache を保つ。
- CI はイメージの変更で作り直す。クロスビルドの成果物 (Windows・macOS) は libssl を含まず、依存もしない。

### 12.13 限界と未決

- **共有の `SSL_CTX`:** `dial` ごとに OS の CA を読み直す。ランタイムに「ライブラリが C の解放関数を渡す `FOREIGN` の値」が入れば、設定ごとに 1 つの `SSL_CTX` を `Handle` に持たせて共有し、TLS の状態も §9.1 の当初の形 (状態の `Handle`) に戻せる。Phase 5 のブラウザで接続の数が増える前に決める。
- セッションの再開 (session ticket の保存)・ALPN (HTTP/2)・クライアント証明書・OCSP・CRL・証明書の固定 (pinning) は扱わない。
- `withResolve` は名前 1 つにアドレス 1 つ。複数のアドレスの試行はしない (§11)。
