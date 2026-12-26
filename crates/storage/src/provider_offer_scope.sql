WITH supplier AS MATERIALIZED (
    SELECT id FROM provider_businesses WHERE id=$1 AND deleted_at IS NULL
), anchor AS MATERIALIZED (
    SELECT model_alias FROM provider_offers WHERE provider_id=$1 AND model_alias=$2
), windowed AS MATERIALIZED (
    SELECT o.* FROM provider_offers o JOIN supplier s ON s.id=o.provider_id
    WHERE $2::text IS NULL OR o.model_alias>(SELECT model_alias FROM anchor)
    ORDER BY o.model_alias LIMIT ($3+1)
), page AS MATERIALIZED (
    SELECT * FROM windowed ORDER BY model_alias LIMIT $3
), model_scope AS MATERIALIZED (SELECT model_alias AS alias FROM page)
