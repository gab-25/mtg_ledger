-- EUR prices of a printing from Scryfall's bulk file (cents), rewritten by every catalog import.
ALTER TABLE printing ADD COLUMN price_eur_cents INTEGER NULL;
ALTER TABLE printing ADD COLUMN price_eur_foil_cents INTEGER NULL;
-- The date of the catalog's Scryfall file is the date of its prices: a catalog imported before prices were stored has
-- none until the next update, so the UI does not date prices it does not have.
UPDATE catalog_state SET scryfall_updated_at = NULL;
