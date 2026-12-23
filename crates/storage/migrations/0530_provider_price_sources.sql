CREATE TABLE provider_price_sources (
 provider_id uuid PRIMARY KEY REFERENCES provider_businesses(id) ON DELETE CASCADE,
 url text NOT NULL,
 kind text NOT NULL CHECK (kind IN ('api','doc')),
 issue text,
 daily boolean NOT NULL,
 bps int NOT NULL CHECK (bps BETWEEN 1 AND 10000),
 revision bigint NOT NULL DEFAULT 1,
 due timestamptz,
 lease uuid,
 expires timestamptz,
 checked timestamptz,
 status text NOT NULL DEFAULT 'idle',
 adjustments jsonb NOT NULL DEFAULT '{}',
 quotes jsonb NOT NULL DEFAULT '{}',
 failures jsonb NOT NULL DEFAULT '[]'
);
CREATE INDEX provider_price_due ON provider_price_sources (due) WHERE due IS NOT NULL;
