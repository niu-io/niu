---
title: "OAuth 2.1 PKCE authorization code exchange for hosted MCP"
description: "POST /oauth/token"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /oauth/token`

Exchanges a single-use authorization code approved on /connect and its matching PKCE S256 code_verifier for a scoped workspace Niu Bearer credential. Accepts both application/x-www-form-urlencoded and application/json request bodies.

Operation: `exchangeMcpOAuthToken`.

## Authentication

No OpenAPI security scheme is required. Other request validation still applies.

```json
[]
```

## HTTP request

Set `NIU_ORIGIN` to your installation origin (without `/v1`). Replace path, query and header placeholders with the required values. Query examples use curl 7.87 or newer to encode values with `--url-query`. Use the credential scope described above; a bearer token must have the authority required by this operation.

```sh
curl --fail-with-body -X POST "$NIU_ORIGIN/oauth/token" \
  -H 'Content-Type: application/x-www-form-urlencoded' \
  --data-binary @request-body
```

## Parameters

No path, query, or header parameters are declared.

## Request body

### application/x-www-form-urlencoded

**Required.**



```json
{
  "type": "object",
  "required": [
    "grant_type",
    "code",
    "redirect_uri",
    "client_id",
    "code_verifier"
  ],
  "properties": {
    "grant_type": {
      "type": "string",
      "enum": [
        "authorization_code"
      ]
    },
    "code": {
      "type": "string"
    },
    "redirect_uri": {
      "type": "string",
      "format": "uri"
    },
    "client_id": {
      "type": "string"
    },
    "code_verifier": {
      "type": "string"
    }
  }
}
```

### application/json

**Required.**



```json
{
  "type": "object",
  "required": [
    "grant_type",
    "code",
    "redirect_uri",
    "client_id",
    "code_verifier"
  ],
  "properties": {
    "grant_type": {
      "type": "string",
      "enum": [
        "authorization_code"
      ]
    },
    "code": {
      "type": "string"
    },
    "redirect_uri": {
      "type": "string",
      "format": "uri"
    },
    "client_id": {
      "type": "string"
    },
    "code_verifier": {
      "type": "string"
    }
  }
}
```

## Responses

### HTTP 200

Scoped workspace Bearer access token issued

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "access_token",
    "token_type",
    "scope"
  ],
  "properties": {
    "access_token": {
      "type": "string"
    },
    "token_type": {
      "type": "string",
      "const": "Bearer"
    },
    "expires_in": {
      "type": "integer",
      "format": "int64"
    },
    "scope": {
      "type": "string"
    }
  }
}
```

### HTTP 400

Invalid grant, PKCE mismatch, expired/replayed code, or unsupported grant_type

## Behavior and supported scope

Exchanges a single-use authorization code approved on /connect and its matching PKCE S256 code_verifier for a scoped workspace Niu Bearer credential. Accepts both application/x-www-form-urlencoded and application/json request bodies.

**Supported scope:** implemented
