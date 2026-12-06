-- MCP 2025-03-26 OAuth 2.1 + PKCE + Dynamic Client Registration (RFC 7591 / RFC 8414 / RFC 9728)
-- bridged directly onto Niu's existing scoped /connect `agent_authorizations` flow.

CREATE TABLE mcp_oauth_clients (
    client_id TEXT PRIMARY KEY
        CHECK (char_length(client_id) BETWEEN 16 AND 64 AND client_id ~ '^[A-Za-z0-9_-]+$'),
    client_name TEXT NOT NULL
        CHECK (
            char_length(btrim(client_name)) BETWEEN 1 AND 80
            AND client_name = btrim(client_name)
            AND client_name !~ '[[:cntrl:]]'
        ),
    redirect_uris TEXT[] NOT NULL
        CHECK (cardinality(redirect_uris) BETWEEN 1 AND 8),
    token_endpoint_auth_method TEXT NOT NULL DEFAULT 'none'
        CHECK (token_endpoint_auth_method = 'none'),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);

CREATE TABLE mcp_oauth_authorizations (
    authorization_id UUID PRIMARY KEY
        REFERENCES agent_authorizations(id) ON DELETE CASCADE,
    client_id TEXT NOT NULL
        REFERENCES mcp_oauth_clients(client_id) ON DELETE CASCADE,
    redirect_uri TEXT NOT NULL
        CHECK (char_length(redirect_uri) BETWEEN 1 AND 1024),
    state TEXT
        CHECK (state IS NULL OR char_length(state) <= 512),
    scope TEXT
        CHECK (scope IS NULL OR char_length(scope) <= 512),
    resource TEXT
        CHECK (resource IS NULL OR char_length(resource) <= 512),
    code_challenge TEXT NOT NULL
        CHECK (code_challenge ~ '^[A-Za-z0-9_-]{43,128}$'),
    code_challenge_method TEXT NOT NULL DEFAULT 'S256'
        CHECK (code_challenge_method = 'S256'),
    auth_code_hash BYTEA UNIQUE
        CHECK (auth_code_hash IS NULL OR octet_length(auth_code_hash) = 32),
    auth_code_expires_at TIMESTAMPTZ,
    consumed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    CHECK ((auth_code_hash IS NULL) = (auth_code_expires_at IS NULL))
);

CREATE INDEX mcp_oauth_authorizations_client_idx ON mcp_oauth_authorizations(client_id);
CREATE INDEX mcp_oauth_authorizations_expiry_idx ON mcp_oauth_authorizations(auth_code_expires_at)
    WHERE auth_code_hash IS NOT NULL AND consumed_at IS NULL;
