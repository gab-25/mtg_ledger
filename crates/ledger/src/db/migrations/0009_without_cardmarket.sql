-- Cardmarket is gone and so is the concept of a market: the app talks to CardTrader only. The Cardmarket history is
-- deleted (the user empties Cardmarket on the site before updating). Deleting orders does not restore stock and
-- deleting listings does not delete collection items: both are only records of what happened on the site.
-- The `market`/`cm_*` columns and their CHECKs stay (no table rebuilds); the code just always writes 'ct'.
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
