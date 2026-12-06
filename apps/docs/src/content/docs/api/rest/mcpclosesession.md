---
title: "Stateless Streamable HTTP MCP session termination"
description: "DELETE /mcp"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`DELETE /mcp`

Acknowledges MCP Streamable HTTP session termination cleanly with HTTP 204. The hosted Niu MCP endpoint is stateless and does not retain server-side sessions.

Operation: `mcpCloseSession`.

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
curl --fail-with-body -X DELETE "$NIU_ORIGIN/mcp"
```

Authentication alternative: `bearerAuth`.

```sh
curl --fail-with-body -X DELETE "$NIU_ORIGIN/mcp" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

Authentication alternative: `niuApiKeyAuth`.

```sh
curl --fail-with-body -X DELETE "$NIU_ORIGIN/mcp" \
  -H "X-Niu-API-Key: $NIU_API_KEY"
```

## Parameters

No path, query, or header parameters are declared.

## Request body

No request body is declared.

## Responses

### HTTP 204

Session acknowledged as closed.

## Behavior and supported scope

Acknowledges MCP Streamable HTTP session termination cleanly with HTTP 204. The hosted Niu MCP endpoint is stateless and does not retain server-side sessions.

**Supported scope:** implemented
