---
title: "Parse and preview a procurement agreement expression without persisting"
description: "POST /api/v1/admin/providers/agreements/parse"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/agreements/parse`

Platform administration only. Deterministically parses human-entered procurement terms (multipliers, per-modality discounts, caps, monthly minimums, quarterly rebates, threshold surcharges, and cancellation intents) into exact rational terms, an evaluation order tree, and explicit draft gaps. Performs zero database writes.

Operation: `parseProviderProcurementAgreement`.

## Authentication

Use the credential and permission scope described above. Each object below is an alternative; schemes within one object are required together.

```json
[
  {
    "bearerAuth": []
  }
]
```

## HTTP request

Set `NIU_ORIGIN` to your installation origin (without `/v1`). Replace path, query and header placeholders with the required values. Query examples use curl 7.87 or newer to encode values with `--url-query`. Use the credential scope described above; a bearer token must have the authority required by this operation.

```sh
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/agreements/parse" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

No path, query, or header parameters are declared.

## Request body

### application/json

**Required.**



```json
{
  "type": "object",
  "additionalProperties": false,
  "required": [
    "expression",
    "effective_from"
  ],
  "properties": {
    "expression": {
      "type": "string",
      "minLength": 1
    },
    "effective_from": {
      "type": "string",
      "format": "date-time"
    },
    "effective_until": {
      "type": [
        "string",
        "null"
      ],
      "format": "date-time"
    }
  }
}
```

## Responses

### HTTP 200

Deterministic parse preview and any ambiguity gaps

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "data"
  ],
  "properties": {
    "data": {
      "type": "object",
      "required": [
        "intent",
        "parse_status",
        "parse_gaps",
        "terms",
        "computation_tree"
      ],
      "properties": {
        "intent": {
          "type": "string"
        },
        "parse_status": {
          "type": "string",
          "enum": [
            "deterministic",
            "needs_clarification"
          ]
        },
        "parse_gaps": {
          "type": "array",
          "items": {
            "type": "string"
          }
        },
        "terms": {
          "type": "array",
          "items": {
            "type": "object",
            "additionalProperties": true
          }
        },
        "computation_tree": {
          "type": "object",
          "additionalProperties": true
        }
      }
    }
  }
}
```

### HTTP 400

Invalid parse input

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

## Behavior and supported scope

Platform administration only. Deterministically parses human-entered procurement terms (multipliers, per-modality discounts, caps, monthly minimums, quarterly rebates, threshold surcharges, and cancellation intents) into exact rational terms, an evaluation order tree, and explicit draft gaps. Performs zero database writes.

**Supported scope:** implemented
