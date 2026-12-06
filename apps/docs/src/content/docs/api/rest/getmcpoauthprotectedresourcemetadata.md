---
title: "RFC 9728 path-scoped OAuth Protected Resource Metadata for /mcp"
description: "GET /.well-known/oauth-protected-resource/mcp"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /.well-known/oauth-protected-resource/mcp`

Path-scoped RFC 9728 protected-resource metadata endpoint corresponding directly to the hosted /mcp resource.

Operation: `getMcpOAuthProtectedResourceMetadata`.

## Authentication

No OpenAPI security scheme is required. Other request validation still applies.

```json
[]
```

## HTTP request

Set `NIU_ORIGIN` to your installation origin (without `/v1`). Replace path, query and header placeholders with the required values. Query examples use curl 7.87 or newer to encode values with `--url-query`. Use the credential scope described above; a bearer token must have the authority required by this operation.

```sh
curl --fail-with-body -X GET "$NIU_ORIGIN/.well-known/oauth-protected-resource/mcp"
```

## Parameters

No path, query, or header parameters are declared.

## Request body

No request body is declared.

## Responses

### HTTP 200

Protected resource metadata document

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "resource",
    "authorization_servers",
    "bearer_methods_supported",
    "scopes_supported"
  ],
  "properties": {
    "resource": {
      "type": "string",
      "format": "uri"
    },
    "authorization_servers": {
      "type": "array",
      "items": {
        "type": "string",
        "format": "uri"
      }
    },
    "bearer_methods_supported": {
      "type": "array",
      "items": {
        "type": "string"
      }
    },
    "scopes_supported": {
      "type": "array",
      "items": {
        "type": "string"
      }
    },
    "resource_documentation": {
      "type": "string",
      "format": "uri"
    }
  }
}
```

## Behavior and supported scope

Path-scoped RFC 9728 protected-resource metadata endpoint corresponding directly to the hosted /mcp resource.

**Supported scope:** implemented
