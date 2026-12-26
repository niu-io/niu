---
title: "Check whether a customer owner email is available before onboarding"
description: "GET /api/v1/admin/customers/availability"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/customers/availability`

Explicit platform administration required. Checks whether the supplied email address is already bound to an existing sign-in account so administrators receive immediate feedback before submitting atomic customer onboarding. Final uniqueness remains enforced atomically inside POST /api/v1/admin/customers.

Operation: `checkCustomerEmailAvailability`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/customers/availability" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  --url-query 'email=<EMAIL>'
```

## Parameters

### email

Location: **query**. **Required.**

```json
{
  "type": "string",
  "maxLength": 254
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

Availability status

### HTTP 400

Invalid email format

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

## Behavior and supported scope

Explicit platform administration required. Checks whether the supplied email address is already bound to an existing sign-in account so administrators receive immediate feedback before submitting atomic customer onboarding. Final uniqueness remains enforced atomically inside POST /api/v1/admin/customers.

**Supported scope:** implemented
