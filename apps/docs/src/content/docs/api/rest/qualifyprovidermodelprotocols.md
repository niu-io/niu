---
title: "Live-verify native Messages and Responses support on a Provider model under bounded probe authorization"
description: "POST /api/v1/admin/providers/connections/{id}/protocols"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/connections/{id}/protocols`

Platform administration required. Enforces the same paid-probe safety gates as onboarding: requires explicit probe_budget_authorized=true, a client-supplied idempotency_key, verified procurement pricing on the target model, and a pre-dispatch reservation within probe_budget_cap_nanos (default 2000000 nanos = $0.002). Records the reservation before dispatch. Verification requires a matching model, visible output, a complete native response and settled usage within the reservation. Actual costs above the reservation are recorded and stop further paid dispatches in the job. Replays with the same idempotency_key return durable results without resending paid upstream requests. Never infers protocol support from Chat Completions and never downgrades previously verified sibling protocols. When apply_verified is true (default), persists only newly verified protocol flags without changing active purchase prices. Saving a new capability advances the model revision. A separate successful access check is required to restore route eligibility.

Operation: `qualifyProviderModelProtocols`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}/protocols" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

### id

Location: **path**. **Required.**

```json
{
  "type": "string",
  "format": "uuid"
}
```

## Request body

### application/json

**Required.**



```json
{
  "type": "object",
  "additionalProperties": false,
  "required": [
    "alias",
    "probe_budget_authorized",
    "idempotency_key"
  ],
  "properties": {
    "alias": {
      "type": "string",
      "minLength": 1,
      "maxLength": 200
    },
    "protocols": {
      "type": "array",
      "minItems": 1,
      "maxItems": 2,
      "items": {
        "type": "string",
        "enum": [
          "messages",
          "responses"
        ]
      }
    },
    "apply_verified": {
      "type": "boolean",
      "default": true
    },
    "expected_revision": {
      "type": "integer",
      "minimum": 1,
      "description": "Saved model revision. A stale revision blocks a new paid job before any probe."
    },
    "expected_vendor_revision": {
      "type": "integer",
      "minimum": 1,
      "description": "Credential revision approved for this run."
    },
    "probe_budget_authorized": {
      "type": "boolean"
    },
    "probe_budget_currency": {
      "type": "string",
      "enum": [
        "USD",
        "CNY"
      ],
      "default": "USD"
    },
    "probe_budget_cap_nanos": {
      "type": "integer",
      "minimum": 0,
      "maximum": 50000000
    },
    "idempotency_key": {
      "type": "string",
      "format": "uuid"
    }
  }
}
```

## Responses

### HTTP 200

Per-protocol live qualification outcomes, recorded platform probe expense accounting, and resulting model capabilities.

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
      "additionalProperties": false,
      "required": [
        "job_id",
        "replayed",
        "vendor_id",
        "alias",
        "upstream_model",
        "currency",
        "probe_payer",
        "probe_budget_cap_nanos",
        "reserved_bound_nanos",
        "actual_cost_nanos",
        "has_uncertain_expense",
        "applied",
        "model_revision",
        "results",
        "capabilities"
      ],
      "properties": {
        "job_id": {
          "type": "string",
          "format": "uuid"
        },
        "replayed": {
          "type": "boolean"
        },
        "vendor_id": {
          "type": "string",
          "format": "uuid"
        },
        "alias": {
          "type": "string"
        },
        "upstream_model": {
          "type": "string"
        },
        "currency": {
          "type": "string",
          "pattern": "^[A-Z]{3}$"
        },
        "probe_payer": {
          "type": "string",
          "enum": [
            "platform",
            "owner_account"
          ]
        },
        "probe_budget_cap_nanos": {
          "type": "integer",
          "minimum": 0
        },
        "reserved_bound_nanos": {
          "type": "integer",
          "minimum": 0
        },
        "actual_cost_nanos": {
          "type": [
            "integer",
            "null"
          ],
          "minimum": 0
        },
        "has_uncertain_expense": {
          "type": "boolean"
        },
        "applied": {
          "type": "boolean"
        },
        "model_revision": {
          "type": "integer",
          "minimum": 1
        },
        "results": {
          "type": "object",
          "additionalProperties": false,
          "properties": {
            "messages": {
              "type": "object",
              "additionalProperties": false,
              "required": [
                "verified",
                "http_status",
                "has_native_structure",
                "has_usage",
                "settlement_status",
                "reserved_bound_nanos",
                "actual_cost_nanos",
                "detail"
              ],
              "properties": {
                "verified": {
                  "type": "boolean"
                },
                "streaming_verified": {
                  "type": "boolean"
                },
                "http_status": {
                  "type": [
                    "integer",
                    "null"
                  ]
                },
                "has_native_structure": {
                  "type": "boolean"
                },
                "has_usage": {
                  "type": "boolean"
                },
                "settlement_status": {
                  "type": "string",
                  "enum": [
                    "settled",
                    "reconciliation_required",
                    "released_not_executed"
                  ]
                },
                "reserved_bound_nanos": {
                  "type": "integer",
                  "minimum": 0
                },
                "actual_cost_nanos": {
                  "type": [
                    "integer",
                    "null"
                  ],
                  "minimum": 0
                },
                "detail": {
                  "type": [
                    "string",
                    "null"
                  ]
                }
              }
            },
            "responses": {
              "type": "object",
              "additionalProperties": false,
              "required": [
                "verified",
                "http_status",
                "has_native_structure",
                "has_usage",
                "settlement_status",
                "reserved_bound_nanos",
                "actual_cost_nanos",
                "detail"
              ],
              "properties": {
                "verified": {
                  "type": "boolean"
                },
                "streaming_verified": {
                  "type": "boolean"
                },
                "http_status": {
                  "type": [
                    "integer",
                    "null"
                  ]
                },
                "has_native_structure": {
                  "type": "boolean"
                },
                "has_usage": {
                  "type": "boolean"
                },
                "settlement_status": {
                  "type": "string",
                  "enum": [
                    "settled",
                    "reconciliation_required",
                    "released_not_executed"
                  ]
                },
                "reserved_bound_nanos": {
                  "type": "integer",
                  "minimum": 0
                },
                "actual_cost_nanos": {
                  "type": [
                    "integer",
                    "null"
                  ],
                  "minimum": 0
                },
                "detail": {
                  "type": [
                    "string",
                    "null"
                  ]
                }
              }
            }
          }
        },
        "capabilities": {
          "type": "object",
          "additionalProperties": false,
          "properties": {
            "catalog": {
              "type": "object",
              "additionalProperties": false,
              "description": "Descriptive provider metadata, stored under capabilities.catalog on vendor mappings and exposed as catalog on model listings. Advertised USD per-token prices are separate from billing rates. Missing values mean unknown, never zero.",
              "properties": {
                "name": {
                  "type": [
                    "string",
                    "null"
                  ],
                  "maxLength": 300
                },
                "name_pinned": {
                  "type": "boolean",
                  "readOnly": true,
                  "description": "On administrator mappings, an edited name is retained across upstream catalog syncs. Clear the name to follow the upstream name again. The server derives this flag."
                },
                "description": {
                  "type": [
                    "string",
                    "null"
                  ],
                  "maxLength": 12000
                },
                "context_length": {
                  "type": [
                    "integer",
                    "null"
                  ],
                  "minimum": 1
                },
                "max_completion_tokens": {
                  "type": [
                    "integer",
                    "null"
                  ],
                  "minimum": 1
                },
                "input_modalities": {
                  "type": "array",
                  "maxItems": 16,
                  "items": {
                    "type": "string",
                    "maxLength": 40
                  }
                },
                "output_modalities": {
                  "type": "array",
                  "maxItems": 16,
                  "items": {
                    "type": "string",
                    "maxLength": 40
                  }
                },
                "supported_parameters": {
                  "type": "array",
                  "maxItems": 64,
                  "items": {
                    "type": "string",
                    "minLength": 1,
                    "maxLength": 80
                  }
                },
                "input_price": {
                  "type": [
                    "string",
                    "null"
                  ],
                  "maxLength": 64,
                  "description": "Advertised USD per input token."
                },
                "output_price": {
                  "type": [
                    "string",
                    "null"
                  ],
                  "maxLength": 64,
                  "description": "Advertised USD per output token."
                }
              }
            },
            "video_schema": {
              "type": "object",
              "additionalProperties": false,
              "description": "Versioned constraints for the exact alias/upstream model/channel. The enclosing capabilities document is limited to 16 KiB. Backend validation enforces relative bounds, defaults, input transport, roles and incompatible controls. Configuration does not qualify a route or enable unsupported media/callback transport.",
              "required": [
                "version",
                "revision",
                "model_alias",
                "upstream_model",
                "channel",
                "maximum_body_bytes",
                "maximum_content_items",
                "inputs",
                "controls",
                "required_controls",
                "exclusive_controls",
                "callbacks_qualified"
              ],
              "properties": {
                "version": {
                  "type": "integer",
                  "const": 1
                },
                "revision": {
                  "type": "string",
                  "minLength": 1,
                  "maxLength": 256,
                  "description": "Trimmed canonical revision with no control characters; at most 256 UTF-8 bytes."
                },
                "model_alias": {
                  "type": "string",
                  "minLength": 1,
                  "maxLength": 200,
                  "description": "Must match the enclosing model alias."
                },
                "upstream_model": {
                  "type": "string",
                  "minLength": 1,
                  "maxLength": 200,
                  "description": "Must match the enclosing upstream mapping."
                },
                "channel": {
                  "type": "string",
                  "minLength": 1,
                  "maxLength": 256,
                  "description": "Exact canonical channel contract; at most 256 UTF-8 bytes."
                },
                "maximum_body_bytes": {
                  "type": "integer",
                  "minimum": 1,
                  "maximum": 16777216
                },
                "maximum_content_items": {
                  "type": "integer",
                  "minimum": 1,
                  "maximum": 32
                },
                "inputs": {
                  "type": "object",
                  "additionalProperties": false,
                  "minProperties": 1,
                  "properties": {
                    "text": {
                      "type": "object",
                      "additionalProperties": false,
                      "required": [
                        "maximum_items",
                        "maximum_bytes",
                        "https",
                        "data_mime_types",
                        "roles",
                        "role_required"
                      ],
                      "description": "Item/count bounds cannot exceed the enclosing request limits. Non-text inputs require HTTPS or at least one allowed Base64 MIME type; required roles need at least one allowed role. Names are trimmed, control-free and limited to 256 UTF-8 bytes.",
                      "properties": {
                        "maximum_items": {
                          "type": "integer",
                          "minimum": 1,
                          "maximum": 32
                        },
                        "maximum_bytes": {
                          "type": "integer",
                          "minimum": 1,
                          "maximum": 16777216
                        },
                        "https": {
                          "type": "boolean"
                        },
                        "data_mime_types": {
                          "type": "array",
                          "maxItems": 16,
                          "uniqueItems": true,
                          "items": {
                            "type": "string",
                            "minLength": 1,
                            "maxLength": 256,
                            "pattern": "/"
                          }
                        },
                        "roles": {
                          "type": "array",
                          "maxItems": 16,
                          "uniqueItems": true,
                          "items": {
                            "type": "string",
                            "minLength": 1,
                            "maxLength": 256
                          }
                        },
                        "role_required": {
                          "type": "boolean"
                        }
                      }
                    },
                    "image_url": {
                      "type": "object",
                      "additionalProperties": false,
                      "required": [
                        "maximum_items",
                        "maximum_bytes",
                        "https",
                        "data_mime_types",
                        "roles",
                        "role_required"
                      ],
                      "description": "Item/count bounds cannot exceed the enclosing request limits. Non-text inputs require HTTPS or at least one allowed Base64 MIME type; required roles need at least one allowed role. Names are trimmed, control-free and limited to 256 UTF-8 bytes.",
                      "properties": {
                        "maximum_items": {
                          "type": "integer",
                          "minimum": 1,
                          "maximum": 32
                        },
                        "maximum_bytes": {
                          "type": "integer",
                          "minimum": 1,
                          "maximum": 16777216
                        },
                        "https": {
                          "type": "boolean"
                        },
                        "data_mime_types": {
                          "type": "array",
                          "maxItems": 16,
                          "uniqueItems": true,
                          "items": {
                            "type": "string",
                            "minLength": 1,
                            "maxLength": 256,
                            "pattern": "/"
                          }
                        },
                        "roles": {
                          "type": "array",
                          "maxItems": 16,
                          "uniqueItems": true,
                          "items": {
                            "type": "string",
                            "minLength": 1,
                            "maxLength": 256
                          }
                        },
                        "role_required": {
                          "type": "boolean"
                        }
                      }
                    },
                    "video_url": {
                      "type": "object",
                      "additionalProperties": false,
                      "required": [
                        "maximum_items",
                        "maximum_bytes",
                        "https",
                        "data_mime_types",
                        "roles",
                        "role_required"
                      ],
                      "description": "Item/count bounds cannot exceed the enclosing request limits. Non-text inputs require HTTPS or at least one allowed Base64 MIME type; required roles need at least one allowed role. Names are trimmed, control-free and limited to 256 UTF-8 bytes.",
                      "properties": {
                        "maximum_items": {
                          "type": "integer",
                          "minimum": 1,
                          "maximum": 32
                        },
                        "maximum_bytes": {
                          "type": "integer",
                          "minimum": 1,
                          "maximum": 16777216
                        },
                        "https": {
                          "type": "boolean"
                        },
                        "data_mime_types": {
                          "type": "array",
                          "maxItems": 16,
                          "uniqueItems": true,
                          "items": {
                            "type": "string",
                            "minLength": 1,
                            "maxLength": 256,
                            "pattern": "/"
                          }
                        },
                        "roles": {
                          "type": "array",
                          "maxItems": 16,
                          "uniqueItems": true,
                          "items": {
                            "type": "string",
                            "minLength": 1,
                            "maxLength": 256
                          }
                        },
                        "role_required": {
                          "type": "boolean"
                        }
                      }
                    },
                    "audio_url": {
                      "type": "object",
                      "additionalProperties": false,
                      "required": [
                        "maximum_items",
                        "maximum_bytes",
                        "https",
                        "data_mime_types",
                        "roles",
                        "role_required"
                      ],
                      "description": "Item/count bounds cannot exceed the enclosing request limits. Non-text inputs require HTTPS or at least one allowed Base64 MIME type; required roles need at least one allowed role. Names are trimmed, control-free and limited to 256 UTF-8 bytes.",
                      "properties": {
                        "maximum_items": {
                          "type": "integer",
                          "minimum": 1,
                          "maximum": 32
                        },
                        "maximum_bytes": {
                          "type": "integer",
                          "minimum": 1,
                          "maximum": 16777216
                        },
                        "https": {
                          "type": "boolean"
                        },
                        "data_mime_types": {
                          "type": "array",
                          "maxItems": 16,
                          "uniqueItems": true,
                          "items": {
                            "type": "string",
                            "minLength": 1,
                            "maxLength": 256,
                            "pattern": "/"
                          }
                        },
                        "roles": {
                          "type": "array",
                          "maxItems": 16,
                          "uniqueItems": true,
                          "items": {
                            "type": "string",
                            "minLength": 1,
                            "maxLength": 256
                          }
                        },
                        "role_required": {
                          "type": "boolean"
                        }
                      }
                    }
                  }
                },
                "controls": {
                  "type": "object",
                  "additionalProperties": false,
                  "properties": {
                    "duration": {
                      "type": "object",
                      "additionalProperties": false,
                      "required": [
                        "kind",
                        "minimum",
                        "maximum"
                      ],
                      "description": "Signed 64-bit integer bounds; maximum must be at least minimum and any default must lie within them. The dashboard edits exact JavaScript-safe integers only.",
                      "properties": {
                        "kind": {
                          "type": "string",
                          "const": "integer"
                        },
                        "minimum": {
                          "type": "integer",
                          "format": "int64"
                        },
                        "maximum": {
                          "type": "integer",
                          "format": "int64"
                        },
                        "default": {
                          "type": [
                            "integer",
                            "null"
                          ],
                          "format": "int64"
                        }
                      }
                    },
                    "seed": {
                      "type": "object",
                      "additionalProperties": false,
                      "required": [
                        "kind",
                        "minimum",
                        "maximum"
                      ],
                      "description": "Signed 64-bit integer bounds; maximum must be at least minimum and any default must lie within them. The dashboard edits exact JavaScript-safe integers only.",
                      "properties": {
                        "kind": {
                          "type": "string",
                          "const": "integer"
                        },
                        "minimum": {
                          "type": "integer",
                          "format": "int64"
                        },
                        "maximum": {
                          "type": "integer",
                          "format": "int64"
                        },
                        "default": {
                          "type": [
                            "integer",
                            "null"
                          ],
                          "format": "int64"
                        }
                      }
                    },
                    "frames_per_second": {
                      "type": "object",
                      "additionalProperties": false,
                      "required": [
                        "kind",
                        "minimum",
                        "maximum"
                      ],
                      "description": "Signed 64-bit integer bounds; maximum must be at least minimum and any default must lie within them. The dashboard edits exact JavaScript-safe integers only.",
                      "properties": {
                        "kind": {
                          "type": "string",
                          "const": "integer"
                        },
                        "minimum": {
                          "type": "integer",
                          "format": "int64"
                        },
                        "maximum": {
                          "type": "integer",
                          "format": "int64"
                        },
                        "default": {
                          "type": [
                            "integer",
                            "null"
                          ],
                          "format": "int64"
                        }
                      }
                    },
                    "resolution": {
                      "type": "object",
                      "additionalProperties": false,
                      "required": [
                        "kind",
                        "values"
                      ],
                      "description": "Values are canonical names of at most 256 UTF-8 bytes; any default must be one of them.",
                      "properties": {
                        "kind": {
                          "type": "string",
                          "const": "choice"
                        },
                        "values": {
                          "type": "array",
                          "minItems": 1,
                          "maxItems": 64,
                          "uniqueItems": true,
                          "items": {
                            "type": "string",
                            "minLength": 1,
                            "maxLength": 256
                          }
                        },
                        "default": {
                          "type": [
                            "string",
                            "null"
                          ]
                        }
                      }
                    },
                    "ratio": {
                      "type": "object",
                      "additionalProperties": false,
                      "required": [
                        "kind",
                        "values"
                      ],
                      "description": "Values are canonical names of at most 256 UTF-8 bytes; any default must be one of them.",
                      "properties": {
                        "kind": {
                          "type": "string",
                          "const": "choice"
                        },
                        "values": {
                          "type": "array",
                          "minItems": 1,
                          "maxItems": 64,
                          "uniqueItems": true,
                          "items": {
                            "type": "string",
                            "minLength": 1,
                            "maxLength": 256
                          }
                        },
                        "default": {
                          "type": [
                            "string",
                            "null"
                          ]
                        }
                      }
                    },
                    "watermark": {
                      "type": "object",
                      "additionalProperties": false,
                      "required": [
                        "kind"
                      ],
                      "properties": {
                        "kind": {
                          "type": "string",
                          "const": "boolean"
                        },
                        "default": {
                          "type": [
                            "boolean",
                            "null"
                          ]
                        }
                      }
                    },
                    "camera_fixed": {
                      "type": "object",
                      "additionalProperties": false,
                      "required": [
                        "kind"
                      ],
                      "properties": {
                        "kind": {
                          "type": "string",
                          "const": "boolean"
                        },
                        "default": {
                          "type": [
                            "boolean",
                            "null"
                          ]
                        }
                      }
                    },
                    "return_last_frame": {
                      "type": "object",
                      "additionalProperties": false,
                      "required": [
                        "kind"
                      ],
                      "properties": {
                        "kind": {
                          "type": "string",
                          "const": "boolean"
                        },
                        "default": {
                          "type": [
                            "boolean",
                            "null"
                          ]
                        }
                      }
                    },
                    "callback_url": {
                      "type": "object",
                      "additionalProperties": false,
                      "required": [
                        "kind",
                        "maximum_bytes"
                      ],
                      "properties": {
                        "kind": {
                          "type": "string",
                          "const": "https_url"
                        },
                        "maximum_bytes": {
                          "type": "integer",
                          "minimum": 1,
                          "maximum": 8192
                        }
                      }
                    }
                  }
                },
                "required_controls": {
                  "type": "array",
                  "maxItems": 9,
                  "uniqueItems": true,
                  "description": "Every named control must be configured.",
                  "items": {
                    "type": "string",
                    "enum": [
                      "duration",
                      "resolution",
                      "ratio",
                      "seed",
                      "watermark",
                      "camera_fixed",
                      "return_last_frame",
                      "frames_per_second",
                      "callback_url"
                    ]
                  }
                },
                "exclusive_controls": {
                  "type": "array",
                  "maxItems": 32,
                  "description": "Each pair names distinct configured controls; both cannot have defaults.",
                  "items": {
                    "type": "array",
                    "minItems": 2,
                    "maxItems": 2,
                    "uniqueItems": true,
                    "items": {
                      "type": "string",
                      "enum": [
                        "duration",
                        "resolution",
                        "ratio",
                        "seed",
                        "watermark",
                        "camera_fixed",
                        "return_last_frame",
                        "frames_per_second",
                        "callback_url"
                      ]
                    }
                  }
                },
                "output": {
                  "type": "object",
                  "additionalProperties": false,
                  "required": [
                    "specifications",
                    "estimator",
                    "estimator_revision"
                  ],
                  "description": "Optional effective output mapping for this schema revision. Requires resolution, ratio and positive duration controls, each with a default or required input. Pixel estimation requires a positive frame-rate control or an observed output frame rate. With allow_unmapped_output enabled, owner-funded generation accepts other supported combinations without an estimate. Customer-funded generation still requires a mapped pair. Estimates never establish reported usage or maximum liability. The ark-direct-v1 adapter qualifies video_tokens only; openrouter-video-v1 supports owner-funded text generation with seconds estimates and unknown reported quantity.",
                  "properties": {
                    "estimator": {
                      "type": "string",
                      "enum": [
                        "SeedancePixelsV1",
                        "OutputSecondsV1"
                      ]
                    },
                    "observed_frames_per_second": {
                      "type": "integer",
                      "minimum": 1,
                      "maximum": 4294967295,
                      "description": "Observed output FPS for pixel estimates when no request FPS control exists. Never sent upstream."
                    },
                    "allow_unmapped_output": {
                      "type": "boolean",
                      "default": false,
                      "description": "Allow owner-funded generation for otherwise supported combinations without an effective output estimate."
                    },
                    "estimator_revision": {
                      "type": "string",
                      "minLength": 1,
                      "maxLength": 256,
                      "description": "Reviewed configuration reference; at most 256 UTF-8 bytes."
                    },
                    "specifications": {
                      "type": "array",
                      "minItems": 1,
                      "maxItems": 256,
                      "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "required": [
                          "resolution",
                          "ratio",
                          "width",
                          "height"
                        ],
                        "properties": {
                          "resolution": {
                            "type": "string",
                            "description": "Must be accepted by the configured resolution control."
                          },
                          "ratio": {
                            "type": "string",
                            "description": "Must be accepted by the configured ratio control; each resolution/ratio pair is unique."
                          },
                          "width": {
                            "type": "integer",
                            "minimum": 1,
                            "maximum": 4294967295
                          },
                          "height": {
                            "type": "integer",
                            "minimum": 1,
                            "maximum": 4294967295
                          }
                        }
                      }
                    }
                  }
                },
                "callbacks_qualified": {
                  "type": "boolean",
                  "description": "Required for a callback_url declaration; separate adapter/offer qualification and callback authentication still apply."
                }
              }
            },
            "provider_assets": {
              "description": "Explicit FastRouter asset protocol on an Ark adapter; not processing readiness or commercial qualification.",
              "oneOf": [
                {
                  "type": "null"
                },
                {
                  "type": "object",
                  "additionalProperties": false,
                  "required": [
                    "channel"
                  ],
                  "properties": {
                    "channel": {
                      "type": "string",
                      "const": "fastrouter-actions-v1"
                    }
                  }
                }
              ]
            },
            "supports_tool_calls": {
              "type": "boolean",
              "default": false
            },
            "supports_streaming_tool_calls": {
              "type": "boolean",
              "default": false
            },
            "supports_structured_output": {
              "type": "boolean",
              "default": false
            },
            "supports_embeddings": {
              "type": "boolean",
              "default": false
            },
            "supports_embedding_dimensions": {
              "type": "boolean",
              "default": false
            },
            "supports_embedding_base64": {
              "type": "boolean",
              "default": false
            },
            "supports_generate_content": {
              "type": "boolean",
              "default": false,
              "description": "Native GenerateContent opt-in for static or managed gemini routes. Pair with supports_tool_calls, supports_streaming_tool_calls, supports_structured_output, or supports_generate_content_streaming as needed."
            },
            "supports_generate_content_streaming": {
              "type": "boolean",
              "default": false,
              "description": "Explicit native :streamGenerateContent SSE/JSON stream opt-in; requires supports_generate_content on a gemini route."
            },
            "supports_messages_streaming_tools": {
              "type": "boolean",
              "default": false,
              "description": "Explicit native client-tool SSE capability; requires supports_messages_tools and supports_messages_streaming. JSON arguments are bounded and validated at block completion."
            },
            "supports_messages_tools": {
              "type": "boolean",
              "default": false,
              "description": "Explicit buffered native client-tool capability; requires supports_messages. Streaming tools require the separate supports_messages_streaming_tools capability."
            },
            "supports_messages_streaming": {
              "type": "boolean",
              "default": false,
              "description": "Explicit native text SSE opt-in; requires supports_messages."
            },
            "supports_messages": {
              "type": "boolean",
              "default": false,
              "description": "Explicit native Messages nonstreaming text capability for OpenRouter or Anthropic routes. Does not imply streaming, tools or media support."
            },
            "supports_responses": {
              "type": "boolean",
              "default": false
            }
          }
        }
      }
    }
  }
}
```

### HTTP 400

Missing probe authorization, exceeded budget cap, or incompatible connection/model.

### HTTP 401

Invalid or expired administrative credential.

### HTTP 403

Platform administration permission required.

### HTTP 404

Provider connection or model alias does not exist.

### HTTP 409

Missing verified procurement pricing, changed credential or model revision, or conflicting idempotency key. A protocol_apply_conflict means checks ran but the new capabilities were not saved. Review recorded expenses before another paid check.

## Behavior and supported scope

Platform administration required. Enforces the same paid-probe safety gates as onboarding: requires explicit probe_budget_authorized=true, a client-supplied idempotency_key, verified procurement pricing on the target model, and a pre-dispatch reservation within probe_budget_cap_nanos (default 2000000 nanos = $0.002). Records the reservation before dispatch. Verification requires a matching model, visible output, a complete native response and settled usage within the reservation. Actual costs above the reservation are recorded and stop further paid dispatches in the job. Replays with the same idempotency_key return durable results without resending paid upstream requests. Never infers protocol support from Chat Completions and never downgrades previously verified sibling protocols. When apply_verified is true (default), persists only newly verified protocol flags without changing active purchase prices. Saving a new capability advances the model revision. A separate successful access check is required to restore route eligibility.

**Supported scope:** implemented
