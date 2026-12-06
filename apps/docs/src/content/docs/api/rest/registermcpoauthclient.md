---
title: "RFC 7591 Dynamic Client Registration for public PKCE MCP clients"
description: "POST /oauth/register"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /oauth/register`

Registers a public OAuth 2.1 PKCE client for connecting to Niu's hosted MCP endpoint. Accepts HTTPS, RFC 8252 loopback HTTP (localhost / 127.0.0.1 / [::1]), and native IDE URI schemes. Rate-limited per trusted source IP. No grants or credentials are issued by registration.

Operation: `registerMcpOAuthClient`.

## Authentication

No OpenAPI security scheme is required. Other request validation still applies.

```json
[]
```

## HTTP request

Set `NIU_ORIGIN` to your installation origin (without `/v1`). Replace path, query and header placeholders with the required values. Query examples use curl 7.87 or newer to encode values with `--url-query`. Use the credential scope described above; a bearer token must have the authority required by this operation.

```sh
curl --fail-with-body -X POST "$NIU_ORIGIN/oauth/register" \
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
  "required": [
    "redirect_uris"
  ],
  "properties": {
    "client_name": {
      "type": "string",
      "minLength": 1,
      "maxLength": 80
    },
    "redirect_uris": {
      "type": "array",
      "minItems": 1,
      "maxItems": 8,
      "items": {
        "type": "string"
      }
    },
    "grant_types": {
      "type": "array",
      "items": {
        "type": "string"
      }
    },
    "response_types": {
      "type": "array",
      "items": {
        "type": "string"
      }
    },
    "token_endpoint_auth_method": {
      "type": "string",
      "enum": [
        "none"
      ]
    }
  }
}
```

## Responses

### HTTP 201

Client registered

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "client_id",
    "client_name",
    "redirect_uris",
    "grant_types",
    "response_types",
    "token_endpoint_auth_method",
    "client_id_issued_at"
  ],
  "properties": {
    "client_id": {
      "type": "string"
    },
    "client_name": {
      "type": "string"
    },
    "redirect_uris": {
      "type": "array",
      "items": {
        "type": "string"
      }
    },
    "grant_types": {
      "type": "array",
      "items": {
        "type": "string"
      }
    },
    "response_types": {
      "type": "array",
      "items": {
        "type": "string"
      }
    },
    "token_endpoint_auth_method": {
      "type": "string"
    },
    "client_id_issued_at": {
      "type": "integer",
      "format": "int64"
    }
  }
}
```

### HTTP 400

Invalid client metadata or disallowed redirect URI

### HTTP 429

Registration rate limit reached

## Behavior and supported scope

Registers a public OAuth 2.1 PKCE client for connecting to Niu's hosted MCP endpoint. Accepts HTTPS, RFC 8252 loopback HTTP (localhost / 127.0.0.1 / [::1]), and native IDE URI schemes. Rate-limited per trusted source IP. No grants or credentials are issued by registration.

**Supported scope:** implemented
