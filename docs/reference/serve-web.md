# `serve` web view files

The files the HTTP server sends the web view, their headers, and its Web Push notifications.
[serve.md](serve.md) holds the reads and the status codes, and [serve-writes.md](serve-writes.md)
the writes. [The server](../daemon/serve.md) explains where it runs, its token and its limits.

## Web view files

With `web = true`, the server sends these without the token:

| Path | Type | What it is |
| ---- | ---- | ---------- |
| `/boot.js` | `text/javascript; charset=utf-8` |  |
| `/app.js` | `text/javascript; charset=utf-8` |  |
| `/md-worker.js` | `text/javascript; charset=utf-8` | The worker that parses long markdown |
| `/chart.<hash>.js` | `text/javascript; charset=utf-8` | The code that draws charts, under the first 12 hex digits of the SHA-256 of its bytes, so chart.js under any other name is a 404 |
| `/app.css` | `text/css; charset=utf-8` |  |
| `/tokens/structure.css` | `text/css; charset=utf-8` |  |
| `/tokens/themes.css` | `text/css; charset=utf-8` |  |
| `/fonts/<file>.woff2` | `font/woff2` | Each font file |
| `/diff.<hash>/<name>.js` | `text/javascript; charset=utf-8` | The review page's own code, its diff library, the library's worker and one grammar a language, such as `/diff.<hash>/rust.js`, under the first 12 hex digits of the SHA-256 of all of them, so these files under any other hash are a 404 |
| `/sw.js` | `text/javascript; charset=utf-8` | The service worker |
| `/licenses.txt` | `text/plain; charset=utf-8` | The license text of each package that `/app.js`, `/md-worker.js`, `/chart.<hash>.js` and the review page's files bundle, of the Lucide icons they inline and of each font the server serves |
| `/manifest.webmanifest` | `application/manifest+json` |  |
| `/favicon.ico` | the image's type |  |
| `/favicon.svg` | the image's type |  |
| `/apple-touch-icon.png` | the image's type |  |
| `/icon-192.png` | the image's type |  |
| `/icon-512.png` | the image's type |  |
| `/icon-maskable-192.png` | the image's type |  |
| `/icon-maskable-512.png` | the image's type |  |
| any other path outside `/hooks` | `text/html; charset=utf-8` | The page, such as at `/`, `/asks/42` or `/batches/4` |

An unknown file under `/fonts/` or `/tokens/`, or at the top level with a `.` in its name, such as
`/nothing.js`, gets `404`.

Every file carries `Content-Security-Policy: default-src 'none'; script-src 'self'; style-src
'self'; font-src 'self'; img-src 'self' blob:; media-src blob:; connect-src 'self'; manifest-src
'self'; worker-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'`,
`X-Content-Type-Options: nosniff` and `Referrer-Policy: no-referrer`. The page loads nothing from
another host. `blob:` admits the object URLs the page makes from what it reads with its token: the
avatars, and an ask's pictures and videos.

A file goes out compressed only to a browser whose `Accept-Encoding` takes `br`, or `*`, with a `q`
above 0:

| Header | On a web view file |
| ------ | ------------------ |
| `Content-Encoding` | `br` for `/app.js`, `/md-worker.js`, `/chart.<hash>.js`, the `/diff.<hash>/` files, `/sw.js`, `/licenses.txt`, `/app.css` and both `/tokens/` files, to a browser that takes Brotli. Absent otherwise, and on every other file. `build.rs` compresses them at build time |
| `Vary` | `Accept-Encoding` on each file that has a Brotli form, whichever form goes out |
| `ETag` | The first 16 hex digits of the SHA-256 of the file's plain bytes, quoted. The Brotli form's tag adds `-br` inside the quotes |
| `Cache-Control` | `no-cache`: the browser keeps the file and asks again before each use. Every reply under `/api` carries `no-store` |
| `Content-Length` | The length of the body sent, compressed or not. A `304` carries none |

A request whose `If-None-Match` names the tag of the form it would get, or `*`, gets `304` with
that tag and no body. The server sends no ranges: a `Range` header gets the whole file with `200`.

## Notifications

[serve.md](../daemon/serve.md#notifications) explains when the daemon sends a notification.

`GET /api/push/key` returns `{"key": "<base64url>"}`: the uncompressed P-256 public key, 65 bytes,
that a browser passes to `PushManager.subscribe` as `applicationServerKey`. Before a daemon made the
key pair, it returns `503`. A full daemon and a view-only daemon each make their own pair.

`POST /api/push/subscribe` stores the browser's subscription, or replaces the keys of one with the
same `endpoint`. The daemon refuses it with `422` when:

- `endpoint` is not an `https://` URL, with no port and no user info, on one of the push
  services browsers use: `push.apple.com`, `fcm.googleapis.com`, `push.services.mozilla.com` or
  `notify.windows.com`, or a name under one of them;
- `keys.p256dh` is not a base64url P-256 public key, or `keys.auth` is not a base64url 16 byte
  secret;
- 20 other subscriptions exist.

`POST /api/push/unsubscribe` drops the subscription with that `endpoint`, and answers `200` even
when none had it, with `{"ok": "unsubscribed"}`.

`kinds` turns kinds of notification on or off for that subscription. It adds to the stored choice,
and a kind no one turned on or off takes its default. Without `kinds`, a known `endpoint`
keeps its choice. The reply is `{"ok": "subscribed", "kinds": {...}}`, with every kind and whether the subscription
gets it:

| Kind | Default | Notifies for |
| ---- | ------- | ------------ |
| `ask` | on | a new ask, and an ask asked again |
| `stopped` | on | a task that turns `blocked` or `failed`, and an answer whose delivery failed |
| `intake` | on | a report the intake posts when a poll fails |
| `uncertain` | on | a prompt or an answer's command that turns `uncertain` |
| `cap` | on | a `day` or `week` spend cap reached |
| `landed` | off | a merge that landed wrong |
| `stall` | off | a queue stall whose desk row turned an alarm, after 5 minutes |
| `jam` | on | a queue jam, once its head waited `[queue] jam_after`; on a diocese, another runner's jam too |

Each notification is a Web Push message encrypted as RFC 8291 says (`Content-Encoding:
aes128gcm`), signed with VAPID (RFC 8292), with `TTL: 86400` and `Urgency: high`. Its plaintext is
JSON with three fields and nothing else:

| Field | For a new ask | For an alarm |
| ----- | ------------- | ------------ |
| `id` | `<queued>/<row>`: when the daemon queued the notification and its row, so a service worker drops a copy | as for an ask |
| `title` | the ask's title, cut to 120 characters; without one, `task <key> asks at <step>`, or `ask <name>` for an outside ask | `task <key> <state>`, such as `task gh:o/r#42 blocked`; for a spend cap reached, the desk's line for it, cut to 120 characters; for a stall, `the queue is stalled: short of <resource>`; for a jam, `The queue is full: <key> has waited <time> for <missing>`, with `on <runner>` after `queue` on a factory of several runners; for a failed delivery, `an answer did not reach its session` |
| `url` | `/asks/<id>`, with the ask's `id` as `/api/asks` lists it: an outside ask's or the daemon's ask's name, else its number | `/tasks/<id>`, with the task's `id` as `/api/tasks` lists it, `/` for a spend cap or a report, `/work?group=room` for a stall or a jam, or `/asks/<name>` for a failed delivery |
