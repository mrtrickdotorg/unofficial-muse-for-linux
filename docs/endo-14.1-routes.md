# Endo 14.1 route re-mine (M1)

Recon: Nov 30, 2026. Source: `hatch/index.html` from `Muse-14.1.dmg` (sha256 `ab629d8d2ab…`, 44,235,230 chars).
Pinned table: `muse-mcp` pin `965cc2f19` via `muse.ROUTES` (258 entries). Method: literal word-boundary count; a 0 count is a rename/minify candidate, never a removal (the 14.1 UI may build names dynamically).

## Pinned routes with no 14.1 literal (rename candidates)

| route | http | path |
|---|---|---|
| feed.unit.share | POST | `/api/feed/units/{unit_id}/share` |
| feed.ingest | POST | `/api/feed/ingest` |

(2 of 258 pinned routes have no literal; every one is a candidate for a renamed spelling, not evidence of removal.)

## 14.1 endpoint-path literals absent from the pin (new candidates)

| literal | hits |
|---|---|
| `/fs/raw` | 2 |

## Namespace presence in 14.1 (pinned routes with >=1 literal)

| namespace | pinned | literal hits |
|---|---|---|
| spaces | 17 | 17 |
| egress | 17 | 17 |
| feed | 18 | 16 |
| chat | 15 | 15 |
| shared_agents | 15 | 15 |
| fs | 13 | 13 |
| voice | 10 | 10 |
| connectors | 9 | 9 |
| onboarding | 9 | 9 |
| credentials | 8 | 8 |
| browser_task | 7 | 7 |
| api | 7 | 7 |
| session | 7 | 7 |
| artifacts | 6 | 6 |
| goals | 5 | 5 |
| node | 5 | 5 |
| tasks | 4 | 4 |
| memory | 4 | 4 |
| redteam | 4 | 4 |
| activity | 3 | 3 |
| skills | 3 | 3 |
| channels | 3 | 3 |
| custom_connectors | 3 | 3 |
| podcasts | 3 | 3 |
| nodes | 3 | 3 |
| navigation | 3 | 3 |
| sessions | 2 | 2 |
| subagents | 2 | 2 |
| config | 2 | 2 |
| vm | 2 | 2 |
| product_improvements | 2 | 2 |
| invite | 2 | 2 |
| messenger | 2 | 2 |
| whatsapp | 2 | 2 |
| whatsapp_companion | 2 | 2 |
| identity | 2 | 2 |
| shopping | 2 | 2 |
| git | 2 | 2 |
| pin | 2 | 2 |
| wallet | 2 | 2 |
| permissions | 2 | 2 |
| client | 2 | 2 |
| model | 2 | 2 |
| widgets | 2 | 2 |
| vault | 1 | 1 |
| messenger_companion | 1 | 1 |
| messenger-read | 1 | 1 |
| foa | 1 | 1 |
| foa_auth | 1 | 1 |
| bootstrap | 1 | 1 |
| subscription | 1 | 1 |
| reactions | 1 | 1 |
| oauth | 1 | 1 |
| ac_oauth | 1 | 1 |
| api_key_auth | 1 | 1 |
| consent_auth | 1 | 1 |
| username_password_auth | 1 | 1 |
| browser_stream | 1 | 1 |
| browser_activity | 1 | 1 |
| iframe | 1 | 1 |
| goal_prompt | 1 | 1 |
| check | 1 | 1 |
| idea-cards | 1 | 1 |
| connection | 1 | 1 |
| theme | 1 | 1 |
