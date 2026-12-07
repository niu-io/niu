---
title: "Hosted Streamable HTTP Model Context Protocol (MCP) JSON-RPC endpoint"
description: "POST /mcp"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /mcp`

Zero-install stateless MCP Streamable HTTP endpoint (protocol versions 2025-06-18, 2025-03-26, 2024-11-05). By default, unauthenticated requests return HTTP 401 with an RFC 9728 WWW-Authenticate Bearer challenge pointing at /.well-known/oauth-protected-resource so MCP clients (Cursor, Claude Desktop, VS Code, Claude Code) initiate 1-click OAuth 2.1 + PKCE automatically. Headless agents can also authenticate directly via Authorization: Bearer niu_... or x-niu-api-key. Pass ?discovery=public (or header X-Niu-Mcp-Public-Discovery: 1) to allow unauthenticated metadata discovery (initialize, tools/list, connect_guide, list_catalog_models) while still challenging protected workspace tool/resource calls with HTTP 401. Pass ?toolsets=all or X-Niu-Mcp-Toolsets: all to expose Tier-2 toolsets (native_protocols, video, pools, evaluations, events) alongside core tools.

Operation: `mcpStreamableHttp`.

## Authentication

Use the credential and permission scope described above. Each object below is an alternative; schemes within one object are required together.

```json
[
  {
    "bearerAuth": []
  },
  {
    "niuApiKeyAuth": []
  },
  {}
]
```

## HTTP request

Set `NIU_ORIGIN` to your installation origin (without `/v1`). Replace path, query and header placeholders with the required values. Query examples use curl 7.87 or newer to encode values with `--url-query`. Use the credential scope described above; a bearer token must have the authority required by this operation.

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

Authentication alternative: No credential.

```sh
curl --fail-with-body -X POST "$NIU_ORIGIN/mcp" \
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

### discovery

Location: **query**. Optional. Set to `public` to allow unauthenticated metadata discovery (initialize, tools/list, connect_guide, list_catalog_models). Protected tools and resources still return HTTP 401 with an OAuth 2.1 WWW-Authenticate challenge.

```json
{
  "type": "string",
  "enum": [
    "public"
  ]
}
```

### auth

Location: **query**. Optional. Optional explicit authentication mode (`oauth` or `required`). Authentication is required by default unless `discovery=public` is set.

```json
{
  "type": "string",
  "enum": [
    "oauth",
    "required"
  ]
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

### X-Niu-Mcp-Public-Discovery

Location: **header**. Optional. Set to `1` or `true` as a header alternative to ?discovery=public.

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

### HTTP 401

Authentication required or invalid token. Includes RFC 9728 WWW-Authenticate Bearer challenge with resource_metadata pointing to /.well-known/oauth-protected-resource.

## Behavior and supported scope

Zero-install stateless MCP Streamable HTTP endpoint (protocol versions 2025-06-18, 2025-03-26, 2024-11-05). By default, unauthenticated requests return HTTP 401 with an RFC 9728 WWW-Authenticate Bearer challenge pointing at /.well-known/oauth-protected-resource so MCP clients (Cursor, Claude Desktop, VS Code, Claude Code) initiate 1-click OAuth 2.1 + PKCE automatically. Headless agents can also authenticate directly via Authorization: Bearer niu_... or x-niu-api-key. Pass ?discovery=public (or header X-Niu-Mcp-Public-Discovery: 1) to allow unauthenticated metadata discovery (initialize, tools/list, connect_guide, list_catalog_models) while still challenging protected workspace tool/resource calls with HTTP 401. Pass ?toolsets=all or X-Niu-Mcp-Toolsets: all to expose Tier-2 toolsets (native_protocols, video, pools, evaluations, events) alongside core tools.

**Supported scope:** implemented
