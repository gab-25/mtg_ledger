-- Cardmarket is gone and so is the concept of a market: the app talks to CardTrader only. The Cardmarket history is
-- deleted (the user empties Cardmarket on the site before updating). Deleting orders does not restore stock and
-- deleting listings does not delete collection items: both are only records of what happened on the site.
-- The `market`/`cm_*` columns and their CHECKs stay (no table rebuilds); the code just always writes 'ct'.
-- A run's stored totals counted the Cardmarket changes too: take those out before deleting them, with the
-- repricer's definitions (`raised`/`lowered` count changes with an old price that went up/down; the value delta is
-- (new - old) * the listing's quantity, a first price counting nothing). Only runs that had Cardmarket changes are
-- touched. A run left with no change keeps its row, all zeros. `blocked` also counts proposals that produced no
-- change row, which cannot be attributed to a market, so it only loses the Cardmarket rows the floor held up.
UPDATE repricing_run
SET changes = MAX(0, changes - (
        SELECT COUNT(*) FROM repricing_change c WHERE c.run_id = repricing_run.id AND c.market = 'cm')),
    raised = MAX(0, raised - (
        SELECT COUNT(*) FROM repricing_change c
        WHERE c.run_id = repricing_run.id AND c.market = 'cm'
          AND c.old_price_cents IS NOT NULL AND c.new_price_cents > c.old_price_cents)),
    lowered = MAX(0, lowered - (
        SELECT COUNT(*) FROM repricing_change c
        WHERE c.run_id = repricing_run.id AND c.market = 'cm'
          AND c.old_price_cents IS NOT NULL AND c.new_price_cents < c.old_price_cents)),
    value_delta_cents = value_delta_cents - COALESCE((
        SELECT SUM((c.new_price_cents - c.old_price_cents) * l.quantity)
        FROM repricing_change c JOIN listing l ON l.id = c.listing_id
        WHERE c.run_id = repricing_run.id AND c.market = 'cm' AND c.old_price_cents IS NOT NULL), 0),
    blocked = MAX(0, blocked - (
        SELECT COUNT(*) FROM repricing_change c
        WHERE c.run_id = repricing_run.id AND c.market = 'cm' AND c.blocked_by_floor = 1))
WHERE EXISTS (SELECT 1 FROM repricing_change c WHERE c.run_id = repricing_run.id AND c.market = 'cm');
UPDATE repricing_run
SET changes = 0, raised = 0, lowered = 0, value_delta_cents = 0, blocked = 0
WHERE EXISTS (SELECT 1 FROM repricing_change c WHERE c.run_id = repricing_run.id AND c.market = 'cm')
  AND NOT EXISTS (SELECT 1 FROM repricing_change c WHERE c.run_id = repricing_run.id AND c.market <> 'cm');
DELETE FROM repricing_change WHERE market = 'cm';
DELETE FROM "order" WHERE market = 'cm';
DELETE FROM listing WHERE market = 'cm';
DELETE FROM sync_conflict WHERE market = 'cm';
DELETE FROM market_connection WHERE market = 'cm';

UPDATE market_link SET cm_product_id = NULL, cm_learned_at = NULL;
UPDATE printing SET cm_product_id = NULL;
DELETE FROM expansion_market_link;

-- Rules for Cardmarket only, or comparing against the other market, can never apply again; the survivors apply to
-- the only market left. Their history rows keep their prices, the rule becomes NULL.
DELETE FROM repricing_rule WHERE markets = 'cm' OR reference = 'other_market';
UPDATE repricing_rule SET markets = 'all';

-- `both_markets` (listed on both markets) is no condition field any more: with one market it is always false. An
-- `eq` condition with a falsy value (null, false, 0, "", [] or {}, as the engine's `truthy` read it) always held, so
-- it is dropped and the rule keeps its meaning; any other `both_markets` condition never held, so its rule never
-- matched anything: that rule is deleted (its history rows keep their prices, the rule becomes NULL).
DELETE FROM repricing_rule
WHERE json_valid(conditions)
  AND EXISTS (
      SELECT 1 FROM json_each(repricing_rule.conditions) AS c
      WHERE json_extract(c.value, '$.field') = 'both_markets'
        AND NOT (
            json_extract(c.value, '$.op') IS 'eq'
            AND CASE json_type(c.value, '$.value')
                WHEN 'null' THEN 1
                WHEN 'false' THEN 1
                WHEN 'integer' THEN json_extract(c.value, '$.value') = 0
                WHEN 'real' THEN json_extract(c.value, '$.value') = 0
                WHEN 'text' THEN json_extract(c.value, '$.value') = ''
                WHEN 'array' THEN json_array_length(c.value, '$.value') = 0
                WHEN 'object' THEN NOT EXISTS (SELECT 1 FROM json_each(c.value, '$.value'))
                ELSE 0
            END
        )
  );

UPDATE repricing_rule
SET conditions = (
    SELECT json_group_array(json(c.value))
    FROM json_each(repricing_rule.conditions) AS c
    WHERE json_extract(c.value, '$.field') IS NOT 'both_markets'
)
WHERE json_valid(conditions)
  AND EXISTS (
      SELECT 1 FROM json_each(repricing_rule.conditions) AS c
      WHERE json_extract(c.value, '$.field') = 'both_markets'
  );

-- Saved views no longer carry the `market` filter: drop that exact key (not `market_price` and the like) from each
-- stored query string, splitting it on '&'.
WITH RECURSIVE parts(view_id, idx, piece, rest) AS (
    SELECT id, 0, '', query || '&' FROM saved_view
    UNION ALL
    SELECT view_id, idx + 1, substr(rest, 1, instr(rest, '&') - 1), substr(rest, instr(rest, '&') + 1)
    FROM parts
    WHERE rest <> ''
)
UPDATE saved_view
SET query = COALESCE((
    SELECT group_concat(piece, '&')
    FROM (
        SELECT piece FROM parts
        WHERE view_id = saved_view.id
          AND idx > 0
          AND piece <> ''
          AND piece <> 'market'
          AND piece NOT LIKE 'market=%'
        ORDER BY idx
    )
), '')
WHERE id IN (
    SELECT view_id FROM parts
    WHERE idx > 0 AND (piece = 'market' OR piece LIKE 'market=%')
);
