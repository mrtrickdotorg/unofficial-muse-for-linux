# Credential catalog and autofill — M2 (recorded surface and proposal)

Recon: Nov 30, 2026. Everything here is a literal from the shipped 14.1 bundle
(`hatch/index.html`, sha256 `ab629d8d…`) or the pinned route table
(`muse-mcp` `965cc2f19`); nothing is inferred.

## The 14.1 credential surface (recorded)

Registry entries in the bundle (service `authd`, most `noiseOnly`):

| method | http | path | in pin |
|---|---|---|---|
| credentials.list | GET | `/v1/credentials/list` | yes |
| credentials.catalog | GET | `/v1/credentials/catalog` | yes |
| credentials.catalog.details | GET | `/v1/credentials/catalog/details` | yes |
| credentials.catalog.update | POST | `/v1/credentials/catalog/update` | yes |
| credentials.catalog.delete | POST | `/v1/credentials/catalog/delete` | yes |
| credentials.register | POST | `/v1/credentials/register` | yes |
| credentials.capture | POST | `/v1/credentials/capture` | yes |
| credentials.delete | POST | `/v1/credentials/delete` | yes |
| credentials.capture.update | PUT | `/v1/credentials/capture` | **new in 14.1** |
| credentials.capture.external_provider.request | POST | `/v1/credentials/capture/external-provider/request` | **new in 14.1** |
| credentials.capture.external_provider.fulfill | POST | `/v1/credentials/capture/external-provider/fulfill` | **new in 14.1** |
| widgets.credential_capture_completed | POST | `/widgets/credential-capture-completed` | **new in 14.1** |

UI observations: capture is tied to the browser clipboard ("Browser clipboard
requests require typed Noise methods"), so it is a sensitive, OS-touching
capability; the catalog is the saved-login list the reader sees.

## Shipped in this batch (read-only)

- Bridge ops `credentials_catalog` and `credentials_list` (GET reads) with the
  `credential_catalog_rows` projection: **display fields only**. Secret-like
  keys (password/token/secret/cookie/value/key/auth/payload/raw) are withheld
  before they can ride, and unknown fields are counted, not echoed —
  `skipped_fields` + `secret_fields_withheld` per row so a shape change
  surfaces as a number instead of a leak. 7 new offline tests.
- These are the only credential ops there are. Nothing registered, captured,
  updated or deleted by this client.

## Not built (recorded boundaries)

- **Writes** (`register`, `capture*`, `catalog.update/delete`, `delete`): their
  request bodies are not recorded anywhere in the bundle (the registry carries
  method/path only), so they stay unbuilt until a live probe records them —
  the standing "one route probe per phase" rule. Capture additionally reaches
  the browser clipboard, which the matrix (row 15) keeps behind its own grant.
- **Autofill**: Linux form filling needs the browser bridge the extension
  does not expose (tabs-only today). Proposal, subject to the safety rules:
  a vault read fills a form only inside an explicit autofill session, each
  fill is a fresh detail-specific approval naming the target site and the
  fields, and submit-shaped actions wait for approval. The exit gate stays
  the recon plan's: *one real autofill completes only after approval*.

## Staged for a live seat (Patrick)

One probe with a session: `credentials.catalog` then `credentials.list`,
capture the real container key and row shapes, and verify the projection
withholds everything secret. Until then these ops are wired and tested, not
live-proven — the matrix convention's "never pressed live" status.
