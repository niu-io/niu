-- Allow nullable actor_key_id on workspace evaluation and model pool history
-- rows (for operator-scoped writes) via migration instead of runtime ALTER TABLE DDL.

ALTER TABLE workspace_evaluation_history
    ALTER COLUMN actor_key_id DROP NOT NULL;

ALTER TABLE workspace_model_pool_history
    ALTER COLUMN actor_key_id DROP NOT NULL;
