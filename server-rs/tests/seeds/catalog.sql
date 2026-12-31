-- A small catalog: PLA Basic in Black, Jade White, Arctic Whisper and Red, and PETG HF in Cream.
-- BambuStudio's list has a tag's GFA00 and A00-K0 as Black.
INSERT INTO catalog_brand (uuid, name, moved_from) VALUES ('bambu', 'Bambu Lab', '[]');
INSERT INTO catalog_filament (uuid, brand_uuid, position, name, material, moved_from) VALUES
    ('pla-basic', 'bambu', 0, 'PLA Basic', 'PLA', '[]'),
    ('petg-hf', 'bambu', 1, 'PETG HF', 'PETG', '[]');
INSERT INTO catalog_variant
    (uuid, filament_uuid, position, name, color_hex, extra_hexes, gradient, discontinued, moved_from)
VALUES
    ('black', 'pla-basic', 0, 'Black', '000000', '[]', 0, 0, '["old-black"]'),
    ('jade', 'pla-basic', 1, 'Jade White', 'FFFFFF', '[]', 0, 0, '[]'),
    ('whisper', 'pla-basic', 2, 'Arctic Whisper', '9CDBD9', '["FFFFFF"]', 1, 0, '[]'),
    ('red', 'pla-basic', 3, 'Red', 'C12E1F', '[]', 0, 0, '[]'),
    ('cream', 'petg-hf', 0, 'Cream', 'F3E0B8', '[]', 0, 1, '[]');
INSERT INTO catalog_size
    (uuid, variant_uuid, filament_weight, refill, article_number, discontinued, purchase_links,
     moved_from)
VALUES
    -- The second has no Bambu code, which doesn't count against the first.
    ('black-refill', 'black', 1000, 1, '10101', 0, '[]', '[]'),
    ('black-spool', 'black', 1000, 0, NULL, 0, '[]', '[]'),
    -- One weight, so a spool without a tag takes it.
    ('jade-refill', 'jade', 499.5, 1, '10100', 0, '[]', '[]'),
    ('jade-spool', 'jade', 499.5, 0, '10100', 0, '[]', '[]'),
    -- Two weights, and two codes, so it has neither.
    ('red-small', 'red', 250, 0, '10200', 0, '[]', '[]'),
    ('red-large', 'red', 1000, 0, '10201', 0, '[]', '[]'),
    ('cream-spool', 'cream', 1000, 0, '33401', 0, '[]', '[]');
INSERT INTO bambu_color_code (bambu_code, filament_id, color_code) VALUES
    ('10101', 'GFA00', 'K0'), ('10100', 'GFA00', 'W1'), ('10200', 'GFA00', 'R0'),
    -- No catalog color has this code.
    ('99999', 'GFA00', 'Z9'),
    -- A tag that reads A00-D0 could be either.
    ('10101', 'GFA00', 'D0'), ('10100', 'GFA00', 'D0'),
    ('33401', 'GFG02', 'Y0');
