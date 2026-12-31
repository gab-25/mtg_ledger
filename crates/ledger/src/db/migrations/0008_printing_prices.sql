-- EUR prices of a printing from Scryfall's bulk file (cents), rewritten by every catalog import.
ALTER TABLE printing ADD COLUMN price_eur_cents INTEGER NULL;
ALTER TABLE printing ADD COLUMN price_eur_foil_cents INTEGER NULL;
