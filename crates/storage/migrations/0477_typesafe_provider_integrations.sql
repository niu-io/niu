ALTER TABLE provider_integration_settings DROP CONSTRAINT provider_integration_settings_integration_type_check;
ALTER TABLE provider_integration_settings ADD CONSTRAINT provider_integration_settings_integration_type_check
    CHECK (integration_type IN ('openrouter','newapi','litellm','custom','fastrouter','babelark','qiniu','deepseek','google','openai','anthropic','qwen','glm','volcengine','minimax','minimax-cn','typesafe'));
ALTER TABLE vendor_integration_settings DROP CONSTRAINT vendor_integration_settings_integration_type_check;
ALTER TABLE vendor_integration_settings ADD CONSTRAINT vendor_integration_settings_integration_type_check
    CHECK (integration_type IN ('openrouter','newapi','litellm','custom','fastrouter','babelark','qiniu','deepseek','google','openai','anthropic','qwen','glm','volcengine','minimax','minimax-cn','typesafe'));

CREATE OR REPLACE FUNCTION niu_public_model_id(endpoint text, upstream text)
RETURNS text LANGUAGE sql IMMUTABLE STRICT AS $$
    WITH source AS (
        SELECT CASE rtrim(endpoint, '/')
            WHEN 'https://generativelanguage.googleapis.com/v1beta' THEN
                'google/' || regexp_replace(upstream, '^models/', '')
            WHEN 'https://api.typesafe.ai/v1' THEN 'typesafe/' || upstream
            WHEN 'https://api.openai.com/v1' THEN 'openai/' || upstream
            WHEN 'https://api.anthropic.com/v1' THEN 'anthropic/' || upstream
            WHEN 'https://api.deepseek.com' THEN 'deepseek/' || upstream
            WHEN 'https://api.deepseek.com/v1' THEN 'deepseek/' || upstream
            WHEN 'https://dashscope.aliyuncs.com/compatible-mode/v1' THEN 'qwen/' || upstream
            WHEN 'https://openrouter.ai/api/v1' THEN upstream
            WHEN 'https://api.qnaigc.com/v1' THEN upstream
            WHEN 'https://api.babelark.ai/v1' THEN upstream
            WHEN 'https://fastrouter.wecitytech.com/v1' THEN upstream
        END AS qualified
    )
    SELECT CASE
        WHEN qualified ~ '^(google|openai|anthropic|deepseek|qwen|typesafe)/[a-z0-9][a-z0-9._-]*$'
          AND length(qualified) <= 200 THEN qualified
    END FROM source
$$;
