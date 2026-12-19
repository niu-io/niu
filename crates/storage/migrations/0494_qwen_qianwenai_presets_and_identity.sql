-- Add international QwenCloud preset identity (`qwen-intl`) and extend `niu_public_model_id`
-- to recognize Qianwen AI (`maas.qianwenaiapi.com`), QwenCloud (`maas.qwencloudapi.com`),
-- and legacy/regional Alibaba Cloud Model Studio (`dashscope*.aliyuncs.com`, `*.maas.aliyuncs.com`)
-- while keeping third-party models hosted on those platforms out of the `qwen/*` namespace.
ALTER TABLE provider_integration_settings DROP CONSTRAINT provider_integration_settings_integration_type_check;
ALTER TABLE provider_integration_settings ADD CONSTRAINT provider_integration_settings_integration_type_check
    CHECK (integration_type IN ('openrouter','newapi','litellm','custom','fastrouter','babelark','qiniu','deepseek','google','openai','anthropic','qwen','qwen-intl','glm','volcengine','minimax','minimax-cn'));
ALTER TABLE vendor_integration_settings DROP CONSTRAINT vendor_integration_settings_integration_type_check;
ALTER TABLE vendor_integration_settings ADD CONSTRAINT vendor_integration_settings_integration_type_check
    CHECK (integration_type IN ('openrouter','newapi','litellm','custom','fastrouter','babelark','qiniu','deepseek','google','openai','anthropic','qwen','qwen-intl','glm','volcengine','minimax','minimax-cn'));

CREATE OR REPLACE FUNCTION niu_public_model_id(endpoint text, upstream text)
RETURNS text LANGUAGE sql IMMUTABLE STRICT AS $$
    WITH normalized AS (
        SELECT lower(rtrim(endpoint, '/')) AS ep
    ),
    source AS (
        SELECT CASE
            WHEN ep = 'https://generativelanguage.googleapis.com/v1beta' THEN
                'google/' || regexp_replace(upstream, '^models/', '')
            WHEN ep = 'https://api.openai.com/v1' THEN 'openai/' || upstream
            WHEN ep = 'https://api.anthropic.com/v1' THEN 'anthropic/' || upstream
            WHEN ep IN ('https://api.deepseek.com', 'https://api.deepseek.com/v1') THEN 'deepseek/' || upstream
            WHEN ep IN (
                'https://maas.qianwenaiapi.com/compatible-mode/v1',
                'https://maas.qwencloudapi.com/compatible-mode/v1',
                'https://dashscope.aliyuncs.com/compatible-mode/v1',
                'https://dashscope-intl.aliyuncs.com/compatible-mode/v1'
            ) OR ep ~ '^https://[a-z0-9-]+(\.[a-z0-9-]+)*\.maas\.(qianwenaiapi\.com|qwencloudapi\.com|aliyuncs\.com)/compatible-mode/v1$' THEN
                CASE
                    WHEN upstream ~ '^qwen/' THEN upstream
                    WHEN upstream ~ '^(qwen|qwq|qvq|wanx|wan)([0-9._-]|$)' THEN 'qwen/' || upstream
                END
            WHEN ep IN (
                'https://openrouter.ai/api/v1',
                'https://api.qnaigc.com/v1',
                'https://api.babelark.ai/v1',
                'https://fastrouter.wecitytech.com/v1'
            ) THEN upstream
        END AS qualified
        FROM normalized
    )
    SELECT CASE
        WHEN qualified ~ '^(google|openai|anthropic|deepseek|qwen)/[a-z0-9][a-z0-9._-]*$'
          AND length(qualified) <= 200 THEN qualified
    END FROM source
$$;
