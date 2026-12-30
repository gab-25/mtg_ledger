-- Magic is the only game and `game` is no repricing condition field any more: every `game` condition is dropped from
-- the stored rules. One with "mtg" always held, so dropping it changes nothing; one without "mtg" never held, so its
-- rule never matched anything: that rule is deleted (its history rows keep their prices, the rule becomes NULL).
DELETE FROM repricing_rule
WHERE json_valid(conditions)
  AND EXISTS (
      SELECT 1 FROM json_each(repricing_rule.conditions) AS c
      WHERE json_extract(c.value, '$.field') = 'game'
        AND NOT EXISTS (
            SELECT 1 FROM json_each(c.value, '$.value') AS v
            WHERE lower(trim(v.value)) = 'mtg'
        )
  );

UPDATE repricing_rule
SET conditions = (
    SELECT json_group_array(json(c.value))
    FROM json_each(repricing_rule.conditions) AS c
    WHERE json_extract(c.value, '$.field') IS NOT 'game'
)
WHERE json_valid(conditions)
  AND EXISTS (
      SELECT 1 FROM json_each(repricing_rule.conditions) AS c
      WHERE json_extract(c.value, '$.field') = 'game'
  );
