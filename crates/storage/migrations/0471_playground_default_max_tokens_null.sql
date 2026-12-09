-- Upgrade legacy Playground chat drafts that auto-saved the old hardcoded
-- 4096 maxTokens default to null (Model default) so reasoning models and
-- long code completions are not artificially truncated on first run.
UPDATE chat_drafts
SET payload = jsonb_set(payload, '{settings,maxTokens}', 'null'::jsonb, false)
WHERE payload IS NOT NULL
  AND payload->'settings'->>'maxTokens' = '4096';
