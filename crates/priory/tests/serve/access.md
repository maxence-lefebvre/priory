# Access table

How today's build answers each request. `access.rs` writes this file: run
`PRIORY_UPDATE_ACCESS=1 cargo test -p priory --test serve -- access` after an intended change.

## Endpoints

Each endpoint of the serve pages, sent to `priory daemon` with no task, ask or run, and
an empty JSON body on a write. Every hook is configured, and no request is signed.

| Request | No token | Wrong token | Token |
| ------- | -------- | ----------- | ----- |
| `DELETE /api/ack/{call}` | 401 | 401 | 200 |
| `DELETE /api/asks/{id}/answer/{call}` | 401 | 401 | 200 |
| `DELETE /api/asks/{id}/handover/{call}` | 401 | 401 | 404 |
| `DELETE /api/tasks/{id}/review/{call}` | 401 | 401 | 404 |
| `GET /api/abbots` | 401 | 401 | 200 |
| `GET /api/abbots/order` | 401 | 401 | 200 |
| `GET /api/abbots/{id}` | 401 | 401 | 404 |
| `GET /api/abbots/{id}/avatar` | 401 | 401 | 404 |
| `GET /api/asks` | 401 | 401 | 200 |
| `GET /api/asks/{ask}/pictures/{n}` | 401 | 401 | 404 |
| `GET /api/attention` | 401 | 401 | 200 |
| `GET /api/batches` | 401 | 401 | 200 |
| `GET /api/batches/{id}` | 401 | 401 | 404 |
| `GET /api/costs` | 401 | 401 | 200 |
| `GET /api/desk` | 401 | 401 | 200 |
| `GET /api/events` | 401 | 401 | 400 |
| `GET /api/evidence/{id}` | 401 | 401 | 404 |
| `GET /api/flows` | 401 | 401 | 200 |
| `GET /api/grades` | 401 | 401 | 200 |
| `GET /api/history` | 401 | 401 | 200 |
| `GET /api/inbox` | 401 | 401 | 200 |
| `GET /api/journals` | 401 | 401 | 200 |
| `GET /api/journals/{trigger}` | 401 | 401 | 200 |
| `GET /api/journals/{trigger}/documents` | 401 | 401 | 200 |
| `GET /api/journals/{trigger}/documents/{name}` | 401 | 401 | 404 |
| `GET /api/links` | 401 | 401 | 200 |
| `GET /api/pulls/{owner}/{name}/{number}` | 401 | 401 | 404 |
| `GET /api/pulls/{owner}/{name}/{number}/description` | 401 | 401 | 404 |
| `GET /api/pulls/{owner}/{name}/{number}/diff` | 401 | 401 | 404 |
| `GET /api/pulls/{owner}/{name}/{number}/files` | 401 | 401 | 404 |
| `GET /api/pulls/{owner}/{name}/{number}/guide` | 401 | 401 | 404 |
| `GET /api/pulls/{owner}/{name}/{number}/review` | 401 | 401 | 404 |
| `GET /api/pulls/{owner}/{name}/{number}/review/merges` | 401 | 401 | 404 |
| `GET /api/push/key` | 401 | 401 | 200 |
| `GET /api/queue` | 401 | 401 | 200 |
| `GET /api/reports` | 401 | 401 | 200 |
| `GET /api/reports/compare` | 401 | 401 | 400 |
| `GET /api/reports/due` | 401 | 401 | 200 |
| `GET /api/reports/latest` | 401 | 401 | 200 |
| `GET /api/reports/unread` | 401 | 401 | 200 |
| `GET /api/reports/{task}` | 401 | 401 | 404 |
| `GET /api/request` | 401 | 401 | 200 |
| `GET /api/runbooks` | 401 | 401 | 200 |
| `GET /api/runs` | 401 | 401 | 200 |
| `GET /api/runs/{id}/screen` | 401 | 401 | 404 |
| `GET /api/runs/{runner}:{run}/screen` | 401 | 401 | 404 |
| `GET /api/search` | 401 | 401 | 400 |
| `GET /api/tasks` | 401 | 401 | 200 |
| `GET /api/tasks/{id}` | 401 | 401 | 404 |
| `GET /api/tasks/{id}/description` | 401 | 401 | 404 |
| `GET /api/tasks/{id}/diff` | 401 | 401 | 404 |
| `GET /api/tasks/{id}/files` | 401 | 401 | 404 |
| `GET /api/tasks/{id}/guide` | 401 | 401 | 404 |
| `GET /api/tasks/{id}/review` | 401 | 401 | 404 |
| `GET /api/tasks/{runner}:{key}` | 401 | 401 | 404 |
| `GET /api/usage` | 401 | 401 | 200 |
| `GET /api/views` | 401 | 401 | 200 |
| `POST /api/abbots/order` | 401 | 401 | 400 |
| `POST /api/abbots/{id}/say` | 401 | 401 | 404 |
| `POST /api/ack` | 401 | 401 | 400 |
| `POST /api/asks/{id}/answer` | 401 | 401 | 400 |
| `POST /api/asks/{id}/comments` | 401 | 401 | 400 |
| `POST /api/asks/{id}/comments/{comment}/delete` | 401 | 401 | 400 |
| `POST /api/asks/{id}/dismiss` | 401 | 401 | 400 |
| `POST /api/asks/{id}/handover` | 401 | 401 | 400 |
| `POST /api/asks/{id}/overturn` | 401 | 401 | 400 |
| `POST /api/asks/{id}/takeback` | 401 | 401 | 400 |
| `POST /api/autopilot/off` | 401 | 401 | 200 |
| `POST /api/batches/{id}/edit` | 401 | 401 | 400 |
| `POST /api/handovers` | 401 | 401 | 400 |
| `POST /api/inbox/{seq}/read` | 401 | 401 | 422 |
| `POST /api/memories/{id}/accept` | 401 | 401 | 404 |
| `POST /api/memories/{id}/drop` | 401 | 401 | 404 |
| `POST /api/pulls/{owner}/{name}/{number}/guide` | 401 | 401 | 404 |
| `POST /api/pulls/{owner}/{name}/{number}/review` | 401 | 401 | 404 |
| `POST /api/push/subscribe` | 401 | 401 | 400 |
| `POST /api/push/unsubscribe` | 401 | 401 | 400 |
| `POST /api/quiet` | 401 | 401 | 400 |
| `POST /api/reports/comment` | 401 | 401 | 400 |
| `POST /api/reports/comments` | 401 | 401 | 400 |
| `POST /api/reports/pick` | 401 | 401 | 400 |
| `POST /api/reports/read` | 401 | 401 | 400 |
| `POST /api/reports/reopen` | 401 | 401 | 400 |
| `POST /api/reports/reply` | 401 | 401 | 400 |
| `POST /api/reports/resolve` | 401 | 401 | 400 |
| `POST /api/request` | 401 | 401 | 400 |
| `POST /api/runbooks` | 401 | 401 | 400 |
| `POST /api/runbooks/{key}/close` | 401 | 401 | 404 |
| `POST /api/runbooks/{key}/gates` | 401 | 401 | 404 |
| `POST /api/runbooks/{key}/notes` | 401 | 401 | 404 |
| `POST /api/runbooks/{key}/steps` | 401 | 401 | 404 |
| `POST /api/runbooks/{key}/steps/{step}/done` | 401 | 401 | 404 |
| `POST /api/runbooks/{key}/steps/{step}/edit` | 401 | 401 | 404 |
| `POST /api/runbooks/{key}/steps/{step}/move` | 401 | 401 | 404 |
| `POST /api/runbooks/{key}/steps/{step}/remove` | 401 | 401 | 404 |
| `POST /api/runs/{id}/keyboard` | 401 | 401 | 404 |
| `POST /api/runs/{id}/keyboard/return` | 401 | 401 | 404 |
| `POST /api/runs/{id}/keys` | 401 | 401 | 404 |
| `POST /api/seen` | 401 | 401 | 400 |
| `POST /api/snooze` | 401 | 401 | 400 |
| `POST /api/subscribe` | 401 | 401 | 400 |
| `POST /api/tasks/{id}/cancel` | 401 | 401 | 404 |
| `POST /api/tasks/{id}/guide` | 401 | 401 | 404 |
| `POST /api/tasks/{id}/guide/answers` | 401 | 401 | 400 |
| `POST /api/tasks/{id}/guide/stop` | 401 | 401 | 400 |
| `POST /api/tasks/{id}/label` | 401 | 401 | 400 |
| `POST /api/tasks/{id}/move` | 401 | 401 | 400 |
| `POST /api/tasks/{id}/release` | 401 | 401 | 404 |
| `POST /api/tasks/{id}/resume` | 401 | 401 | 404 |
| `POST /api/tasks/{id}/review` | 401 | 401 | 400 |
| `POST /api/tasks/{id}/review/drafts` | 401 | 401 | 400 |
| `POST /api/tasks/{id}/review/drafts/{draft}/delete` | 401 | 401 | 404 |
| `POST /api/tasks/{id}/review/{call}/retry` | 401 | 401 | 404 |
| `POST /api/tasks/{id}/revive` | 401 | 401 | 404 |
| `POST /api/tasks/{id}/say` | 401 | 401 | 400 |
| `POST /api/tasks/{id}/unsay` | 401 | 401 | 400 |
| `POST /api/tasks/{runner}:{key}/give` | 401 | 401 | 400 |
| `POST /api/tasks/{runner}:{key}/{act}` | 401 | 401 | 404 |
| `POST /api/todos` | 401 | 401 | 400 |
| `POST /api/todos/{id}/done` | 401 | 401 | 422 |
| `POST /api/unsubscribe` | 401 | 401 | 400 |
| `POST /hooks/cloudwatch` | 401 | 401 | 401 |
| `POST /hooks/figma` | 400 | 400 | 400 |
| `POST /hooks/github` | 401 | 401 | 401 |
| `POST /hooks/honeycomb` | 401 | 401 | 401 |
| `POST /hooks/intercom` | 401 | 401 | 401 |
| `POST /hooks/linear` | 401 | 401 | 401 |
| `POST /hooks/sentry` | 401 | 401 | 401 |
| `HEAD /hooks/cloudwatch` | 200 | 200 | 200 |
| `HEAD /hooks/figma` | 200 | 200 | 200 |
| `HEAD /hooks/github` | 200 | 200 | 200 |
| `HEAD /hooks/honeycomb` | 200 | 200 | 200 |
| `HEAD /hooks/intercom` | 200 | 200 | 200 |
| `HEAD /hooks/linear` | 200 | 200 | 200 |
| `HEAD /hooks/sentry` | 200 | 200 | 200 |
| `GET /boot.js` | 200 | 200 | 200 |
| `GET /app.js` | 200 | 200 | 200 |
| `GET /md-worker.js` | 200 | 200 | 200 |
| `GET /app.css` | 200 | 200 | 200 |
| `GET /tokens/structure.css` | 200 | 200 | 200 |
| `GET /tokens/themes.css` | 200 | 200 | 200 |
| `GET /sw.js` | 200 | 200 | 200 |
| `GET /licenses.txt` | 200 | 200 | 200 |
| `GET /manifest.webmanifest` | 200 | 200 | 200 |
| `GET /favicon.ico` | 200 | 200 | 200 |
| `GET /favicon.svg` | 200 | 200 | 200 |
| `GET /apple-touch-icon.png` | 200 | 200 | 200 |
| `GET /icon-192.png` | 200 | 200 | 200 |
| `GET /icon-512.png` | 200 | 200 | 200 |
| `GET /icon-maskable-192.png` | 200 | 200 | 200 |
| `GET /icon-maskable-512.png` | 200 | 200 | 200 |
| `GET /` | 200 | 200 | 200 |
| `GET /asks/42` | 200 | 200 | 200 |

## Person's commands

Each command whose line only a person sends, with no token in its environment, run where
`PRIORY_SESSION` is set, as in a run's shell, and where it is not, as in a person's.

| Command | Run's shell | Person's shell |
| ------- | ----------- | -------------- |
| `priory ack` | refused | exit 1 |
| `priory answer` | refused | exit 1 |
| `priory autopilot` | refused | exit 1 |
| `priory batch edit` | refused | exit 1 |
| `priory cancel` | refused | exit 1 |
| `priory claim` | refused | exit 1 |
| `priory deliver` | refused | exit 1 |
| `priory dismiss` | refused | exit 1 |
| `priory fresh` | refused | exit 1 |
| `priory handover` | refused | exit 1 |
| `priory hold` | refused | exit 1 |
| `priory hook SessionEnd` | exit 0 | exit 0 |
| `priory label` | refused | exit 1 |
| `priory move` | refused | exit 1 |
| `priory overturn` | refused | exit 1 |
| `priory preview` | refused | exit 1 |
| `priory release` | refused | exit 1 |
| `priory report pick` | refused | exit 1 |
| `priory report reopen` | refused | exit 1 |
| `priory report resolve` | refused | exit 1 |
| `priory resume` | refused | exit 1 |
| `priory revive` | refused | exit 1 |
| `priory say` | refused | exit 1 |
| `priory seen` | refused | exit 0 |
| `priory snooze` | refused | exit 1 |
| `priory subscribe` | refused | exit 1 |
| `priory todo add` | refused | exit 0 |
| `priory todo done` | refused | exit 1 |
| `priory unsay` | refused | exit 1 |
| `priory unsubscribe` | refused | exit 1 |

## MCP tools

The tools each server lists to a process that holds no token. `--session` names the run
the calls act for.

| Tool | `priory mcp --session ID` | `priory mcp --outside` |
| ---- | ------------------------ | ---------------------- |
| `add` | - | listed |
| `answer` | - | listed |
| `ask` | listed | listed |
| `asks` | - | listed |
| `check_later` | listed | - |
| `claim` | - | listed |
| `compact` | listed | - |
| `desk` | - | listed |
| `dismiss` | - | listed |
| `finding` | listed | - |
| `forget` | listed | - |
| `hand_over` | listed | - |
| `journal_append` | listed | - |
| `journal_get` | listed | - |
| `journal_put` | listed | - |
| `journal_read` | listed | - |
| `memory` | listed | - |
| `message` | listed | - |
| `note` | listed | - |
| `notify` | listed | - |
| `progress` | listed | - |
| `relate` | listed | - |
| `remember` | listed | - |
| `report` | listed | - |
| `result` | listed | - |
| `runbook` | listed | - |
| `search` | listed | - |
| `subscribe` | listed | - |
| `task` | - | listed |
| `tldr` | listed | - |
| `unsubscribe` | listed | - |
| `wait` | listed | - |
