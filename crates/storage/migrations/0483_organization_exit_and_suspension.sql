-- Organization exit & suspension controls with financial ledger preservation.
-- Suspending an organization immediately blocks new inference dispatches while
-- allowing in-flight attempts to settle and keeping all financial history
-- read-only and non-deletable.

ALTER TABLE organizations
    ADD COLUMN IF NOT EXISTS deactivated_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS deactivated_reason TEXT;

CREATE TABLE IF NOT EXISTS organization_lifecycle_events (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL REFERENCES organizations(id),
    action TEXT NOT NULL CHECK (action IN ('deactivated', 'reactivated')),
    reason TEXT,
    actor_kind TEXT NOT NULL CHECK (actor_kind IN ('installation', 'operator')),
    actor_operator_id UUID REFERENCES admin_operators(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);

CREATE INDEX IF NOT EXISTS organization_lifecycle_events_org_idx
    ON organization_lifecycle_events (organization_id, created_at DESC, id DESC);

-- Prevent accidental deletion of organizations with any financial or request history.
CREATE OR REPLACE FUNCTION niu_preserve_organization_financial_history()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM customer_balance_entries WHERE organization_id = OLD.id)
       OR EXISTS (SELECT 1 FROM customer_balance_grants WHERE organization_id = OLD.id)
       OR EXISTS (SELECT 1 FROM customer_topup_orders WHERE organization_id = OLD.id)
       OR EXISTS (SELECT 1 FROM customer_unit_lots WHERE organization_id = OLD.id)
       OR EXISTS (SELECT 1 FROM customer_unit_events WHERE organization_id = OLD.id)
       OR EXISTS (SELECT 1 FROM attempts WHERE organization_id = OLD.id)
       OR EXISTS (SELECT 1 FROM cost_reservations WHERE organization_id = OLD.id)
    THEN
        RAISE EXCEPTION 'organization has financial or request history and cannot be deleted; suspend instead'
            USING ERRCODE = '23001';
    END IF;
    RETURN OLD;
END;
$$;

DROP TRIGGER IF EXISTS preserve_organization_financial_history ON organizations;
CREATE TRIGGER preserve_organization_financial_history
    BEFORE DELETE ON organizations
    FOR EACH ROW
    EXECUTE FUNCTION niu_preserve_organization_financial_history();

-- Block new dispatch attempts for suspended/deactivated organizations at the DB boundary
-- while allowing in-flight attempts to complete and settle normally.
CREATE OR REPLACE FUNCTION niu_block_deactivated_org_dispatch()
RETURNS trigger
LANGUAGE plpgsql
AS $$
DECLARE
    org_deactivated TIMESTAMPTZ;
BEGIN
    SELECT deactivated_at INTO org_deactivated
    FROM organizations
    WHERE id = NEW.organization_id;

    IF org_deactivated IS NOT NULL THEN
        RAISE EXCEPTION 'organization is suspended and cannot start new dispatches'
            USING ERRCODE = 'P0001';
    END IF;
    RETURN NEW;
END;
$$;

DROP TRIGGER IF EXISTS block_deactivated_org_dispatch ON attempts;
CREATE TRIGGER block_deactivated_org_dispatch
    BEFORE INSERT ON attempts
    FOR EACH ROW
    EXECUTE FUNCTION niu_block_deactivated_org_dispatch();
