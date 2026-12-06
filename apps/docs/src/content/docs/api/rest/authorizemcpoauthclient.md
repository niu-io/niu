---
title: "OAuth 2.1 authorization endpoint bridged to Niu /connect review"
description: "GET /oauth/authorize"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /oauth/authorize`

Validates the registered public MCP client, exact redirect_uri, and S256 PKCE code_challenge, creates a scoped 10-minute /connect authorization request, and redirects the browser to /connect?code=<USER_CODE> for explicit human workspace/model approval.

Operation: `authorizeMcpOAuthClient`.

## Authentication

No OpenAPI security scheme is required. Other request validation still applies.

```json
[]
```

## HTTP request

Set `NIU_ORIGIN` to your installation origin (without `/v1`). Replace path, query and header placeholders with the required values. Query examples use curl 7.87 or newer to encode values with `--url-query`. Use the credential scope described above; a bearer token must have the authority required by this operation.

```sh
curl --fail-with-body -X GET "$NIU_ORIGIN/oauth/authorize" \
  --url-query 'response_type=<RESPONSE_TYPE>' \
  --url-query 'client_id=<CLIENT_ID>' \
  --url-query 'redirect_uri=<REDIRECT_URI>' \
  --url-query 'code_challenge=<CODE_CHALLENGE>' \
  --url-query 'code_challenge_method=<CODE_CHALLENGE_METHOD>'
```

## Parameters

### response_type

Location: **query**. **Required.**

```json
{
  "type": "string",
  "enum": [
    "code"
  ]
}
```

### client_id

Location: **query**. **Required.**

```json
{
  "type": "string"
}
```

### redirect_uri

Location: **query**. **Required.**

```json
{
  "type": "string",
  "format": "uri"
}
```

### code_challenge

Location: **query**. **Required.**

```json
{
  "type": "string"
}
```

### code_challenge_method

Location: **query**. **Required.**

```json
{
  "type": "string",
  "enum": [
    "S256"
  ]
}
```

### state

Location: **query**. Optional.

```json
{
  "type": "string"
}
```

### scope

Location: **query**. Optional.

```json
{
  "type": "string"
}
```

### resource

Location: **query**. Optional.

```json
{
  "type": "string",
  "format": "uri"
}
```

## Request body

No request body is declared.

## Responses

### HTTP 302

Redirects browser to /connect?code=<USER_CODE> for human consent or returns an OAuth error redirect to the verified redirect_uri.

### HTTP 400

Unknown client_id or unregistered redirect_uri (never redirected).

## Behavior and supported scope

Validates the registered public MCP client, exact redirect_uri, and S256 PKCE code_challenge, creates a scoped 10-minute /connect authorization request, and redirects the browser to /connect?code=<USER_CODE> for explicit human workspace/model approval.

**Supported scope:** implemented
