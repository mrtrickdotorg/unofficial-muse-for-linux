# Endo 14.1 route re-mine (M1)

Recon: Nov 30, 2026. Source: `hatch/index.html` from `Muse-14.1.dmg` (sha256 `ab629d8d2ab…`). The shipped client embeds its method registry (`{{method,httpMethod,path,service,noiseOnly,…}}` arrays); every entry was extracted with a brace-aware parser (backtick-quoted values, including path templates, are consumed whole). Full extracted table stays in scratch (`methods-14.1.json`, not committed: protocol tables are not vendored per distribution rules).
Pinned table: `muse-mcp` pin `965cc2f19` with 258 routes.

**14.1 registry: 444 methods. New vs pin: 188. In pin but no 14.1 entry: 2 (rename candidates, never removals). Same name, different path: 1.**

## Pinned routes with no 14.1 registry entry (rename candidates)

| route | path (pin) |
|---|---|
| feed.ingest | `/api/feed/ingest` |
| feed.unit.share | `/api/feed/units/{unit_id}/share` |

## Same name, different path

| route | pin | 14.1 |
|---|---|---|
| connectors.accounts_link | `/connectors/{id}/accounts/link` | `/connectors/{id}/accounts/link?capabilities={capabilities}` |

## M1 completion sweep (Nov 30, 2026, second pass)

Re-run of the diff at full coverage, seeded from the same scratch tables (`methods-14.1.json`;
`overlaps-14.1.json` in scratch holds the full 48-row path-occupancy list).

**Coverage proof: the pin closes exactly.** 258 pinned = 256 present in 14.1 with the same name
and verb + 2 rename candidates. Verb stability: **0 HTTP-verb changes** on the 256 shared
routes (names and paths moved, verbs never did). Pinned paths with no 14.1 match: exactly 3 —
`/api/feed/ingest` and `/api/feed/units/{unit_id}/share` (the two rename candidates above) and
`/connectors/{id}/accounts/link` (superseded by the query-string form, row above). Nothing else
disappeared; nothing was renamed beyond the two candidates the first pass named.

**48 path-occupancy overlaps are resource-path sharing, not renames.** The pattern is a 14.1
name at a path the pin's *different* name also owns, while both names still exist in 14.1 —
e.g. `goals.get`/`goals.update`/`goals.delete` all at `/goals/{id}`, `config.get`/`config.update`
at `/config`, `model.get`/`model.set` at `/model`, `feed.prompt.get`/`feed.prompt.update` at
`/api/feed/prompt`, `credentials.capture`/`credentials.capture.update` at
`/v1/credentials/capture`. A path being resource-shaped (one resource, many named ops) is not a
route change; only a gone name whose path a *new* name took would be a rename, and none of the
48 qualifies (the dead-path list above is empty of such cases). The overlaps are checked into
scratch as the working artifact of this classification.

## New in 14.1 (absent from the pin)

| method | http | path | service | noiseOnly |
|---|---|---|---|---|
| activity.goal_actions | GET | `/activity/goals/{goal_id}/actions` |  | False |
| ads.details | GET | `/api/ads/details` |  | False |
| announcements.get | GET | `/announcements` |  | False |
| announcements.seen | POST | `/announcements/seen` |  | False |
| api.idea-cards.share | POST | `/api/idea-cards/{ideaCardId}/share` |  | True |
| api.idea-cards.share-preview | GET | `/api/idea-cards/{ideaCardId}/share-preview` |  | True |
| appeals.packet | GET | `/api/safety-appeals/file` | daemon | False |
| appeals.submit | POST | `/api/safety-appeals` | daemon | True |
| artifacts.participation.get | GET | `/api/artifacts/participation` |  | True |
| artifacts.participation.update | POST | `/api/artifacts/participation` |  | True |
| artifacts.placement.set | POST | `/api/artifacts/placement` |  | True |
| artifacts.save | POST | `/api/artifacts/save` |  | True |
| artifacts.slides.rebuild | POST | `/api/artifacts/slides/rebuild` |  | False |
| avatar.assets | GET | `/avatar/assets` |  | False |
| avatar.videos | GET | `/avatar/videos` | daemon | True |
| browser.cookies.clear | POST | `/api/browser/cookies/clear` |  | False |
| browser.debug_access.get | GET | `/api/browser/debug-access` |  | True |
| browser.lease | POST | `/api/browser/lease` |  | False |
| browser.lease_overrides.get | GET | `/api/browser/lease-overrides` |  | True |
| browser.lease_overrides.release | POST | `/api/browser/lease-overrides/release` |  | False |
| browser.lease_overrides.set | PATCH | `/api/browser/lease-overrides` |  | True |
| browser.local_testing.get | GET | `/api/browser/local-testing` |  | False |
| browser.local_testing.set | PATCH | `/api/browser/local-testing` |  | False |
| browser_task.clipboard.copy | POST | `/api/browser-task/{task_id}/clipboard/copy` |  | False |
| browser_task.clipboard.paste | POST | `/api/browser-task/{task_id}/clipboard/paste` |  | False |
| browser_task.clipboard.readiness | POST | `/api/browser-task/{task_id}/clipboard/readiness` |  | False |
| browser_task.end_and_release | POST | `/api/browser-task/{task_id}/end-and-release` |  | False |
| browser_task.lease_info | GET | `/api/browser-task/{task_id}/lease` |  | False |
| browser_task.refresh_environment | POST | `/api/browser-task/{task_id}/refresh-environment` |  | False |
| browser_task.viewer | PATCH | `/api/browser-task/{task_id}/viewer` | daemon | True |
| bug_report_logs.create | POST | `/api/debug/bug-report-logs` |  | False |
| bug_report_logs.download | GET | `/api/debug/bug-report-logs/{file_id}` |  | False |
| chat.delete_message | POST | `/api/chat/delete-message` |  | True |
| client.runtime_state | POST | `/api/client/runtime-state` |  | True |
| computer.context | GET | `/api/computer/context` |  | False |
| computer.preview | GET | `/api/computer/previews/{task_id}/{sha256}` |  | False |
| computer.subscribe | POST | `/api/computer/subscribe` |  | False |
| connectors.accounts_link_with_callback_client | POST | `/connectors/{id}/accounts/link?capabilities={capabilities}&callback_client={callback_client}` |  | False |
| connectors.accounts_reconnect | POST | `/connectors/{id}/accounts/{account_id}/reconnect` |  | False |
| connectors.connect | POST | `/connectors/{id}/connect` |  | False |
| connectors.homepage | GET | `/connectors/homepage` |  | False |
| connectors.reconnect | POST | `/connectors/{id}/reconnect` |  | False |
| connectors.scope_status | POST | `/connectors/{id}/scopes/{method}/status` |  | False |
| credentials.capture.external_provider.fulfill | POST | `/v1/credentials/capture/external-provider/fulfill` | authd | True |
| credentials.capture.external_provider.request | POST | `/v1/credentials/capture/external-provider/request` | authd | True |
| credentials.capture.update | PUT | `/v1/credentials/capture` | authd | True |
| dyi.export | POST | `/api/dyi/export` | daemon | False |
| egress.approval.edit_message | POST | `/approvals/{approval_id}/edit-message` | sentinel | False |
| egress.approval.editable_message | GET | `/approvals/{approval_id}/editable-message` | sentinel | False |
| egress.permissions.scoped | GET | `/permissions/scopes/{scope_type}/{scope_id}` | sentinel | False |
| egress.permissions.scoped.update | PATCH | `/permissions/scopes/{scope_type}/{scope_id}` | sentinel | False |
| email.attachment.get | GET | `/api/email/messages/{message_id}/attachments/{index}` | daemon | False |
| email.mailbox.address_availability | GET | `/api/email/mailbox/address-availability` | daemon | True |
| email.mailbox.create | POST | `/api/email/mailbox` | daemon | True |
| email.mailbox.delete | DELETE | `/api/email/mailbox` | daemon | False |
| email.mailbox.get | GET | `/api/email/mailbox` | daemon | True |
| email.mailbox.setup | GET | `/api/email/mailbox/setup` | daemon | True |
| email.mailbox.setup.end | POST | `/api/email/mailbox/setup/end` | daemon | False |
| email.mailbox.update | PATCH | `/api/email/mailbox` | daemon | True |
| email.messages.delete | DELETE | `/api/email/messages/{message_id}` | daemon | False |
| email.messages.get | GET | `/api/email/messages/{message_id}` | daemon | True |
| email.owner_candidates.list | GET | `/api/email/owner-candidates` | daemon | True |
| email.owner_challenges.create | POST | `/api/email/owners/challenges` | daemon | True |
| email.owner_challenges.verify | POST | `/api/email/owners/challenges/{challenge_id}/verify` | daemon | True |
| email.owners.list | GET | `/api/email/owners` | daemon | True |
| email.owners.revoke | DELETE | `/api/email/owners/{owner_id}` | daemon | False |
| email.settings.get | GET | `/api/email/settings` | daemon | True |
| email.settings.update | PATCH | `/api/email/settings` | daemon | True |
| email.threads.get | GET | `/api/email/threads/{thread_id}` | daemon | True |
| email.threads.list | GET | `/api/email/threads` | daemon | True |
| fs.raw | GET | `/fs/raw/{*path}` |  | False |
| fs.thumbnail | GET | `/fs/thumbnail/{*path}` |  | False |
| github.installation.callback | POST | `/api/github/installation/callback` |  | False |
| goals.reorder | PATCH | `/goals/{id}/order` |  | False |
| home_link_bug_reports.collect | POST | `/api/debug/home-link-bug-reports` |  | False |
| hotels.details | GET | `/api/hotels/details` | daemon | False |
| hotels.events | POST | `/api/hotels/events` | daemon | False |
| hotels.results | GET | `/api/hotels/results` | daemon | False |
| link_preview | POST | `/api/link-preview` |  | False |
| navigation.tab_order.get | GET | `/api/navigation/tab-order` |  | True |
| navigation.tab_order.set | PUT | `/api/navigation/tab-order` |  | True |
| peerSpaces.accessRequest | POST | `/peer-spaces/by-id/{host_muse}/{space_id}/_access_request` | daemon | True |
| peerSpaces.asset | GET | `/peer-spaces/{host_muse}/{slug}/{*subpath}` | daemon | False |
| peerSpaces.collaborators.get | GET | `/peer-spaces/collaborators/{slug}` | daemon | True |
| peerSpaces.collaborators.set | PUT | `/peer-spaces/collaborators/{slug}` | daemon | True |
| peerSpaces.document | GET | `/peer-spaces/{host_muse}/{slug}/` | daemon | False |
| peerSpaces.export_html | GET | `/peer-spaces/by-id/{host_muse}/{space_id}/export.html` | daemon | False |
| peerSpaces.get | GET | `/peer-spaces/by-id/{host_muse}/{space_id}/{*subpath}` | daemon | False |
| peerSpaces.invited.get | GET | `/peer-spaces/invited/{host_muse}/{space_id}` | daemon | True |
| peerSpaces.members | GET | `/peer-spaces/by-id/{host_muse}/{space_id}/_members` | daemon | True |
| peerSpaces.post | POST | `/peer-spaces/by-id/{host_muse}/{space_id}/{*subpath}` | daemon | False |
| peerSpaces.share | POST | `/peer-spaces/share` | daemon | True |
| peerSpaces.sharedWithMe.list | GET | `/peer-spaces/shared-with-me` | daemon | True |
| peerSpaces.shares.list | GET | `/peer-spaces/shares/{slug}` | daemon | True |
| peerSpaces.unshare | POST | `/peer-spaces/unshare` | daemon | True |
| peers.activity.dismiss | POST | `/peers/activity/{activity_id}/dismiss` | daemon | True |
| peers.activity.list | GET | `/peers/activity` | daemon | True |
| peers.avatar | GET | `/peers/{muse_id}/avatar/{sha256}` | daemon | False |
| peers.connections.connect | POST | `/peers/connections/{connection_id}/connect` | daemon | True |
| peers.connections.disconnect | POST | `/peers/connections/{connection_id}/disconnect` | daemon | True |
| peers.connections.get | GET | `/peers/connections/{connection_id}` | daemon | True |
| peers.connections.list | GET | `/peers/connections` | daemon | True |
| peers.connections.related | GET | `/peers/connections/{connection_id}/related` | daemon | True |
| peers.connections.resources | GET | `/peers/connections/{connection_id}/resources` | daemon | True |
| peers.disconnect | DELETE | `/peers/{muse_id}?relationship_generation_id={relationship_generation_id}&relationship_revision={relationship_revision}&relationship_started_at_ms={relationship_started_at_ms}&request_expires_at_ms={request_expires_at_ms}` | daemon | True |
| peers.discretion.write | POST | `/fs/write` |  | False |
| peers.groupPicture | GET | `/peers/{connection_id}/photo/{sha256}` | daemon | False |
| peers.inbox.acceptById | POST | `/peers/inbox/{delivery_id}/accept` | daemon | True |
| peers.inbox.decline | POST | `/peers/inbox/decline` | daemon | True |
| peers.inbox.deliver | POST | `/peers/inbox/deliver` | daemon | True |
| peers.inbox.list | GET | `/peers/inbox` | daemon | True |
| peers.invites.accept | POST | `/peers/invites/accept` | daemon | True |
| peers.invites.create | POST | `/peers/invites` | daemon | True |
| peers.invites.delivery | POST | `/peers/invites/{invite_id}/delivery` | daemon | True |
| peers.invites.link | GET | `/peers/invites/{invite_id}/link` | daemon | True |
| peers.invites.list | GET | `/peers/invites` | daemon | True |
| peers.invites.open | POST | `/peers/invites/open` | daemon | True |
| peers.invites.opened | GET | `/peers/invites/opened` | daemon | True |
| peers.invites.revoke | DELETE | `/peers/invites/{invite_id}` | daemon | True |
| peers.list | GET | `/peers` | daemon | True |
| peers.photo | GET | `/peers/{muse_id}/photo/{sha256}` | daemon | False |
| peers.requests.confirm | POST | `/peers/requests/{relationship_generation_id}/confirm` | daemon | True |
| peers.requests.list | GET | `/peers/requests` | daemon | True |
| peers.requests.sas | GET | `/peers/requests/{relationship_generation_id}/sas` | daemon | True |
| peers.requests.sas.confirm | POST | `/peers/requests/{relationship_generation_id}/sas/confirm` | daemon | False |
| peers.reset_conversation | POST | `/peers/{muse_id}/reset_conversation` | daemon | True |
| peers.rules.delete | DELETE | `/peers/{muse_id}/rules/{rule_id}` | daemon | True |
| peers.rules.list | GET | `/peers/{muse_id}/rules` | daemon | True |
| peers.shared.target | GET | `/peers/shared/{share_id}/target` | daemon | True |
| peers.status | GET | `/peers/status` | daemon | True |
| peers.suggestions | GET | `/peers/suggestions` | daemon | True |
| peers.suggestions.search | POST | `/peers/suggestions/search` | daemon | True |
| peers.update | PATCH | `/peers/{muse_id}` | daemon | True |
| permissions.inventory | GET | `/permissions/inventory` | daemon | False |
| phone_call.stop | POST | `/api/phone-call/{phone_call_id}/stop` |  | False |
| phone_call.watch | POST | `/api/phone-call/{phone_call_id}/subscribe` |  | False |
| podcasts.feeds.list | GET | `/api/podcasts/feeds` |  | False |
| professional_consent.resume | POST | `/api/professional-consent/resume` |  | False |
| rv_migration.enable_export | POST | `/yolk/v1/rv-migration/enable-export` | yolk | False |
| saved.default_save | POST | `/api/saved/default` |  | False |
| saved.default_status | GET | `/api/saved/default` |  | False |
| saved.item_delete | DELETE | `/api/saved/items/{item_id}` |  | False |
| search.debug_overrides.get | GET | `/api/search/debug-overrides` |  | True |
| search.debug_overrides.set | PATCH | `/api/search/debug-overrides` |  | True |
| sharing.attempt | POST | `/api/sharing/attempt` | daemon | False |
| sharing.eligibility | GET | `/api/sharing/eligibility` | daemon | False |
| shopping.cart | GET | `/api/shopping/cart` |  | False |
| shopping.merchant_details | GET | `/api/shopping` |  | False |
| spaces.audience.get | GET | `/spaces/share/{slug}/audience` |  | False |
| spaces.audience.set | POST | `/spaces/share/{slug}/audience/update` |  | False |
| spaces.glyph | GET | `/api/spaces/icons/{asset}` |  | False |
| spaces.owned.delete | DELETE | `/spaces/v2/{slug}?source=space` |  | False |
| spaces.rename | POST | `/spaces/rename` |  | False |
| spaces.share | POST | `/spaces/share/{slug}` |  | False |
| spaces.share.settings | GET | `/spaces/share/{slug}/settings` |  | False |
| spaces.share.settings.save | POST | `/spaces/share/{slug}/settings` |  | False |
| spaces.share.template.publish | POST | `/api/spaces/share/{slug}/template` |  | True |
| spaces.sharing.settings | GET | `/spaces/share/{slug}/settings` |  | False |
| spaces.side_chat.get | GET | `/api/spaces/{space_id}/side-chat` |  | True |
| spaces.side_chat.set | PUT | `/api/spaces/{space_id}/side-chat` |  | True |
| ssh.operator.disable | POST | `/v1/ssh/operator/disable` | ssh_access | True |
| ssh.operator.enable | POST | `/v1/ssh/operator/enable` | ssh_access | True |
| subscription.redeem_complimentary | POST | `/subscription/redeem-complimentary` |  | False |
| tasks.pause | POST | `/api/tasks/{job_id}/pause` |  | False |
| tasks.resume | POST | `/api/tasks/{job_id}/resume` |  | False |
| tasks.run | POST | `/tasks/{job_id}/run` |  | False |
| travelers.delete | POST | `/api/travelers/delete` | daemon | True |
| travelers.form | GET | `/api/travelers/form` | daemon | True |
| travelers.list | GET | `/api/travelers` | daemon | True |
| travelers.save | POST | `/api/travelers/save` | daemon | True |
| vm_migrations.latest | GET | `/api/vm-migrations/latest` |  | True |
| voice.active_voice.save | POST | `/api/voice/active-voice` |  | False |
| voice.announcement | GET | `/api/voice/announcement` |  | False |
| voice.avatar_video.prepare | POST | `/api/voice/avatar-video/prepare` |  | False |
| voice.calls.media_endpoint | GET | `/api/voice/calls/media-endpoint` |  | False |
| voice.calls.user_speech | POST | `/api/voice/calls/user-speech` |  | False |
| voice.catalog | GET | `/api/voice/catalog` |  | False |
| voice.catalog_filters | GET | `/api/voice/catalog/filters` |  | False |
| voice.companion_models | GET | `/api/voice/companion-models` |  | False |
| voice.custom_voices.delete | DELETE | `/api/voice/custom-voices/{saved_voice_id}` |  | False |
| voice.custom_voices.list | GET | `/api/voice/custom-voices` |  | False |
| voice.custom_voices.rename | PATCH | `/api/voice/custom-voices/{saved_voice_id}` |  | False |
| voice.s2s_prompts | GET | `/api/voice/s2s-prompts` |  | False |
| voice.select_companion_model | POST | `/api/voice/companion-model` |  | False |
| voice.select_s2s_prompt | POST | `/api/voice/s2s-prompt` |  | False |
| voice.speak | POST | `/api/voice/speak` |  | False |
| wallet.checkout_info | GET | `/wallet/checkout-info` |  | False |
| widgets.credential_capture_completed | POST | `/widgets/credential-capture-completed` | daemon | True |

## Namespace presence (pinned routes with a 14.1 entry)

| namespace | pinned | 14.1 |
|---|---|---|
| spaces | 17 | 17 |
| egress | 17 | 17 |
| feed | 18 | 16 |
| chat | 15 | 15 |
| shared_agents | 15 | 15 |
| fs | 13 | 13 |
| voice | 10 | 10 |
| onboarding | 9 | 9 |
| connectors | 9 | 9 |
| credentials | 8 | 8 |
| browser_task | 7 | 7 |
| session | 7 | 7 |
| api | 7 | 7 |
| artifacts | 6 | 6 |
| goals | 5 | 5 |
| node | 5 | 5 |
| memory | 4 | 4 |
| redteam | 4 | 4 |
| tasks | 4 | 4 |
| channels | 3 | 3 |
| custom_connectors | 3 | 3 |
| skills | 3 | 3 |
| podcasts | 3 | 3 |
| nodes | 3 | 3 |
| activity | 3 | 3 |
| navigation | 3 | 3 |
| model | 2 | 2 |
| permissions | 2 | 2 |
| invite | 2 | 2 |
| sessions | 2 | 2 |
| identity | 2 | 2 |
| whatsapp | 2 | 2 |
| client | 2 | 2 |
| wallet | 2 | 2 |
| git | 2 | 2 |
| subagents | 2 | 2 |
| shopping | 2 | 2 |
| messenger | 2 | 2 |
| product_improvements | 2 | 2 |
| config | 2 | 2 |
| widgets | 2 | 2 |
| whatsapp_companion | 2 | 2 |
| pin | 2 | 2 |
| vm | 2 | 2 |
| ac_oauth | 1 | 1 |
| theme | 1 | 1 |
| subscription | 1 | 1 |
| iframe | 1 | 1 |
| api_key_auth | 1 | 1 |
| bootstrap | 1 | 1 |
| browser_activity | 1 | 1 |
| foa_auth | 1 | 1 |
| browser_stream | 1 | 1 |
| consent_auth | 1 | 1 |
| messenger_companion | 1 | 1 |
| connection | 1 | 1 |
| reactions | 1 | 1 |
| username_password_auth | 1 | 1 |
| idea-cards | 1 | 1 |
| vault | 1 | 1 |
| oauth | 1 | 1 |
| messenger-read | 1 | 1 |
| check | 1 | 1 |
| goal_prompt | 1 | 1 |
| foa | 1 | 1 |
