-- A model quote can already include the unit rates or discount of a procurement
-- agreement. Keep that provenance on the immutable revision used at dispatch.
ALTER TABLE provider_offer_revisions
    ADD COLUMN resolved_agreement_id UUID REFERENCES procurement_agreements(id);
