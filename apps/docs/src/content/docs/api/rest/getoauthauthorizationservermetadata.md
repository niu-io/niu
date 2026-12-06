---
title: "RFC 8414 OAuth 2.0 Authorization Server Metadata for hosted MCP"
description: "GET /.well-known/oauth-authorization-server"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /.well-known/oauth-authorization-server`

Publishes RFC 8414 OAuth 2.1 authorization server metadata for MCP clients, advertising /oauth/authorize, /oauth/token, /oauth/register, and mandatory S256 PKCE.

Operation: `getOAuthAuthorizationServerMetadata`.

## Authentication

No OpenAPI security scheme is required. Other request validation still applies.

```json
[]
```

## HTTP request

Set `NIU_ORIGIN` to your installation origin (without `/v1`). Replace path, query and header placeholders with the required values. Query examples use curl 7.87 or newer to encode values with `--url-query`. Use the credential scope described above; a bearer token must have the authority required by this operation.

```sh
curl --fail-with-body -X GET "$NIU_ORIGIN/.well-known/oauth-authorization-server"
```

## Parameters

No path, query, or header parameters are declared.

## Request body

No request body is declared.

## Responses

### HTTP 200

Authorization server metadata document

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "issuer",
    "authorization_endpoint",
    "token_endpoint",
    "registration_endpoint",
    "response_types_supported",
    "grant_types_supported",
    "code_challenge_methods_supported"
  ],
  "properties": {
    "issuer": {
      "type": "string",
      "format": "uri"
    },
    "authorization_endpoint": {
      "type": "string",
      "format": "uri"
    },
    "token_endpoint": {
      "type": "string",
      "format": "uri"
    },
    "registration_endpoint": {
      "type": "string",
      "format": "uri"
    },
    "response_types_supported": {
      "type": "array",
      "items": {
        "type": "string"
      }
    },
    "response_modes_supported": {
      "type": "array",
      "items": {
        "type": "string"
      }
    },
    "grant_types_supported": {
      "type": "array",
      "items": {
        "type": "string"
      }
    },
    "token_endpoint_auth_methods_supported": {
      "type": "array",
      "items": {
        "type": "string"
      }
    },
    "code_challenge_methods_supported": {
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
    "service_documentation": {
      "type": "string",
      "format": "uri"
    }
  }
}
```

## Behavior and supported scope

Publishes RFC 8414 OAuth 2.1 authorization server metadata for MCP clients, advertising /oauth/authorize, /oauth/token, /oauth/register, and mandatory S256 PKCE.

**Supported scope:** implemented
