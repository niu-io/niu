---
title: "Hosted Streamable HTTP Model Context Protocol (MCP) JSON-RPC endpoint"
description: "POST /mcp"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /mcp`

Zero-install stateless MCP Streamable HTTP endpoint (protocol versions 2025-06-18, 2025-03-26, 2024-11-05). Discovery methods (initialize, ping, tools/list, resources/list, prompts/list) and public tools (connect_guide, list_catalog_models) work unauthenticated; workspace tools and resources authenticate via Authorization: Bearer niu_... or x-niu-api-key and enforce the exact key grants, guardrails, rate limits, and spending caps of the Niu REST API. Pass ?toolsets=all or X-Niu-Mcp-Toolsets: all to expose Tier-2 toolsets (native_protocols, video, pools, evaluations, events) alongside core tools.

Operation: `mcpStreamableHttp`.

## Authentication

Use the credential and permission scope described above. Each object below is an alternative; schemes within one object are required together.

```json
[
  {},
  {
    "bearerAuth": []
  },
  {
    "niuApiKeyAuth": []
  }
]
```

## HTTP request

Set `NIU_ORIGIN` to your installation origin (without `/v1`). Replace path, query and header placeholders with the required values. Query examples use curl 7.87 or newer to encode values with `--url-query`. Use the credential scope described above; a bearer token must have the authority required by this operation.

Authentication alternative: No credential.

```sh
curl --fail-with-body -X POST "$NIU_ORIGIN/mcp" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

Authentication alternative: `bearerAuth`.

```sh
curl --fail-with-body -X POST "$NIU_ORIGIN/mcp" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

Authentication alternative: `niuApiKeyAuth`.

```sh
curl --fail-with-body -X POST "$NIU_ORIGIN/mcp" \
  -H "X-Niu-API-Key: $NIU_API_KEY" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

### toolsets

Location: **query**. Optional. Comma-separated MCP toolsets to advertise in tools/list (core, native_protocols, video, pools, evaluations, events, or all). Defaults to core.

```json
{
  "type": "string"
}
```

### MCP-Protocol-Version

Location: **header**. Optional. Negotiated MCP protocol version (e.g. 2025-03-26 or 2025-06-18).

```json
{
  "type": "string"
}
```

### X-Niu-Mcp-Toolsets

Location: **header**. Optional. Optional header alternative to the toolsets query parameter.

```json
{
  "type": "string"
}
```

## Request body

### application/json

**Required.**



```json
{
  "oneOf": [
    {
      "type": "object"
    },
    {
      "type": "array",
      "items": {
        "type": "object"
      }
    }
  ]
}
```

## Responses

### HTTP 200

JSON-RPC 2.0 response object or batch response array.

Content type: `application/json`.

```json
{
  "oneOf": [
    {
      "type": "object"
    },
    {
      "type": "array",
      "items": {
        "type": "object"
      }
    }
  ]
}
```

### HTTP 202

Accepted JSON-RPC notification(s) requiring no response payload.

### HTTP 400

Malformed JSON or invalid MCP request payload.

## Behavior and supported scope

Zero-install stateless MCP Streamable HTTP endpoint (protocol versions 2025-06-18, 2025-03-26, 2024-11-05). Discovery methods (initialize, ping, tools/list, resources/list, prompts/list) and public tools (connect_guide, list_catalog_models) work unauthenticated; workspace tools and resources authenticate via Authorization: Bearer niu_... or x-niu-api-key and enforce the exact key grants, guardrails, rate limits, and spending caps of the Niu REST API. Pass ?toolsets=all or X-Niu-Mcp-Toolsets: all to expose Tier-2 toolsets (native_protocols, video, pools, evaluations, events) alongside core tools.

**Supported scope:** implemented
