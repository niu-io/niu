-- Persist the installation-wide built-in guardrails mode across gateway restarts.
CREATE TABLE platform_basic_guardrail_mode (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    mode text NOT NULL CHECK (mode IN ('observe', 'redact', 'redact_restore', 'block'))
);
INSERT INTO platform_basic_guardrail_mode (mode) VALUES ('observe');
