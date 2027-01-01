-- Five products and seven spools, which between them give every field of the spool list each of
-- its forms. Times have microseconds or none, as the server stores them.

INSERT INTO user (id, username, password_hash, role, password_changed_at, created_at) VALUES
    (90, 'frank', 'none', 'admin', '2026-01-01 08:00:00.000000', '2026-01-01 08:00:00.000000');
INSERT INTO machine_token (id, name, role, token_hash, created_at, revoked_at) VALUES
    (90, 'Label printer', 'editor', 'no such hash', '2026-01-01 08:00:00.000000',
     '2026-06-01 08:00:00.000000');

INSERT INTO catalog_brand (uuid, name, moved_from) VALUES ('brand', 'Bambu Lab', '[]');
INSERT INTO catalog_filament (uuid, brand_uuid, position, name, material, moved_from) VALUES
    ('line-basic', 'brand', 1, 'PLA Basic', 'PLA', '[]'),
    ('line-silk', 'brand', 2, 'PLA Silk Multi-Color', 'PLA', '[]');
INSERT INTO catalog_variant
    (uuid, filament_uuid, position, name, color_hex, extra_hexes, discontinued, moved_from)
VALUES
    ('color-black', 'line-basic', 1, 'Black', '000000', '[]', 0, '[]'),
    ('color-dawn', 'line-silk', 1, 'Dawn Radiance', 'EC984C', '["6CD4BC", "A66EB9"]', 0, '[]'),
    ('color-jade', 'line-basic', 2, 'Jade White', 'FFFFFF', '[]', 0, '[]');
-- Black's sizes agree on its Bambu code. Dawn Radiance's don't, so it has none.
INSERT INTO catalog_size
    (uuid, variant_uuid, filament_weight, refill, article_number, discontinued, purchase_links,
     moved_from)
VALUES
    ('size-1', 'color-black', 1000, 0, '10101', 0, '[]', '[]'),
    ('size-2', 'color-black', 1000, 1, '10101', 0, '[]', '[]'),
    ('size-3', 'color-black', 250, 1, NULL, 0, '[]', '[]'),
    ('size-4', 'color-dawn', 1000, 0, '13912', 0, '[]', '[]'),
    ('size-5', 'color-dawn', 1000, 1, '13913', 0, '[]', '[]');

-- Linked by its tag.
INSERT INTO product
    (id, material_id, variant_id, filament_type, color_rgba, display_name, low_stock_threshold,
     nearly_out_pct, almost_gone_pct, default_price_minor, provisional, created_at,
     catalog_auto_uuid)
VALUES
    (1, 'GFA00', 'A00-K00', 'PLA', '000000FF', 'Black PLA Basic', 2, 20, 0, 1999, 0,
     '2026-10-01 08:00:00.000000', 'color-black');
-- Linked by hand, by a user, over the color its tag gives.
INSERT INTO product
    (id, material_id, variant_id, filament_type, color_rgba, display_name, low_stock_threshold,
     provisional, created_at, catalog_auto_uuid, catalog_manual_uuid, catalog_manual_by,
     catalog_manual_at, catalog_manual_line, catalog_manual_name)
VALUES
    (2, 'GFA05', 'A05-M1', 'PLA', 'EC984CFF', 'Silk "Dawn" \ Radiance', 0, 0,
     '2026-10-02 08:00:00.000000', 'color-black', 'color-dawn', 90, '2026-10-03 09:30:15.120000',
     'PLA Silk Multi-Color', 'Dawn Radiance');
-- Linked by hand, by a machine token since revoked, to a color no longer in the catalog.
INSERT INTO product
    (id, material_id, filament_type, color_rgba, display_name, low_stock_threshold, provisional,
     from_ams, created_at, catalog_manual_uuid, catalog_manual_token_id, catalog_manual_at,
     catalog_manual_line, catalog_manual_name)
VALUES
    (3, 'GFG02', 'PETG', '00AE42FF', 'Vert forêt — PETG 森', 0, 1, 1,
     '2026-10-04 08:00:00.000000', 'color-gone', 90, '2026-10-05 10:00:00.000000', 'PETG HF',
     'Forest Green');
-- Linked by hand, by a token that wasn't recorded.
INSERT INTO product
    (id, filament_type, color_rgba, display_name, low_stock_threshold, provisional, from_catalog,
     created_at, catalog_manual_uuid, catalog_manual_at)
VALUES
    (4, 'PLA', 'FFFFFFFF', 'PLA Basic Jade White', 0, 1, 1, '2026-10-06 08:00:00.000000',
     'color-jade', '2026-10-06 08:00:00.000001');
-- Not linked. SQLite's own lower() leaves the Ü as it is.
INSERT INTO product
    (id, filament_type, color_rgba, display_name, low_stock_threshold, provisional, created_at)
VALUES
    (5, 'TPU', '112233FF', 'ÜBER TPU 95A', 0, 1, '2026-10-07 08:00:00.000000');

INSERT INTO spool
    (id, tray_uid, product_id, state, received_at, opened_at, emptied_at, remaining_pct,
     net_weight_g, grams_left_g, spool_price_minor, location, notes, created_at)
VALUES
    -- Sealed, at its product's price.
    (1, 'A1', 1, 'sealed', '2026-11-01 09:00:00.000000', NULL, NULL, NULL, 1000, 1000, NULL,
     'Shelf A', NULL, '2026-11-01 09:00:00.000000'),
    -- Open in an AMS, at a price of its own.
    (2, 'A2', 1, 'open', '2026-11-01 09:00:00.123456', '2026-11-02 10:11:12.100000', NULL, 12,
     1000, 120, 0, 'AMS slot 1', 'for the 100% infill test', '2026-11-01 09:00:00.000000'),
    (3, 'A3', 2, 'empty', '2026-11-01 09:00:00.000000', '2026-11-02 10:00:00.000000',
     '2026-11-20 23:59:59.999999', 0, 250, 0, 2450, NULL, 'snake_case', '2026-11-01 09:00:00.000000'),
    -- Added by hand, and with every event undone.
    (4, NULL, 3, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, 'Étagère "2"', 'back\slash',
     '2026-11-03 09:00:00.000000'),
    -- In two AMS slots: the later report wins.
    (5, 'A5', 4, 'open', '2026-11-04 09:00:00.000000', '2026-11-04 09:00:00.000000', NULL, 100,
     1000, NULL, NULL, 'shelf a', NULL, '2026-11-04 09:00:00.000000'),
    (6, NULL, 5, 'sealed', '2026-11-05 09:00:00.000000', NULL, NULL, NULL, 500, 500, 3000,
     NULL, 'line one' || char(10) || 'line two' || char(9, 1, 127) || '😀',
     '2026-11-05 09:00:00.000000'),
    (7, 'A7', 1, 'sealed', '2026-11-06 09:00:00.000000', NULL, NULL, NULL, 1000, 1000, NULL,
     'Shelf A', NULL, '2026-11-06 09:00:00.000000');

INSERT INTO printer (id, name, serial, host) VALUES
    (1, 'P1S', 'TEST0001', '192.0.2.10'),
    (2, 'Küche X1', 'TEST0002', '192.0.2.11');
INSERT INTO printer_slot (id, printer_id, ams_index, tray_index, spool_id, updated_at) VALUES
    (1, 1, 0, 0, 2, '2026-11-10 12:00:00.000000'),
    (2, 1, 0, 1, 5, '2026-11-10 12:00:00.000000'),
    (3, 2, 128, 0, 5, '2026-11-10 12:00:00.000001'),
    (4, 2, 0, 3, NULL, '2026-11-10 12:00:00.000000');
