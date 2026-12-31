-- On top of catalog.sql: the filament that the print requests ask for, two printers, and people.
-- `editor` and `admin` are users 1 and 2 (support/shelf.rs).

INSERT INTO user (id, username, password_hash, role, requester, email, password_changed_at,
                  created_at) VALUES
    (3, 'rita', 'none', 'viewer', 1, 'rita@example.com', '2026-01-01 08:00:00.000000',
     '2026-01-01 08:00:00.000000'),
    -- Another Requester, who mustn't see what rita asks for.
    (4, 'sam', 'none', 'viewer', 1, 'sam@example.com', '2026-01-01 08:00:00.000000',
     '2026-01-01 08:00:00.000000'),
    (5, 'vic', 'none', 'viewer', 0, 'vic@example.com', '2026-01-01 08:00:00.000000',
     '2026-01-01 08:00:00.000000');

INSERT INTO product
    (id, material_id, variant_id, filament_type, color_rgba, display_name, low_stock_threshold,
     provisional, created_at, catalog_auto_uuid, default_price_minor)
VALUES
    (1, 'GFA00', 'A00-K0', 'PLA', '000000FF', 'Black PLA Basic', 0, 0,
     '2026-10-01 08:00:00.000000', 'black', 2000),
    (2, NULL, NULL, 'PLA', 'c12e1fff', 'Shop red', 0, 1, '2026-10-02 08:00:00.000000', NULL, NULL),
    -- All used up.
    (3, 'GFG02', 'G02-Y0', 'PETG', 'F3E0B8FF', 'Cream PETG', 0, 0,
     '2026-10-03 08:00:00.000000', 'cream', NULL),
    -- As good as black, but another material.
    (4, NULL, NULL, 'PETG', '020202FF', 'Almost black', 0, 1, '2026-10-04 08:00:00.000000', NULL,
     NULL);

INSERT INTO spool
    (id, tray_uid, product_id, state, received_at, opened_at, emptied_at, net_weight_g,
     grams_left_g, created_at)
VALUES
    (1, 'S1', 1, 'open', '2026-11-01 08:00:00.000000', '2026-11-02 08:00:00.000000', NULL, 1000,
     300, '2026-11-01 08:00:00.000000'),
    (2, 'S2', 1, 'sealed', '2026-11-01 08:00:00.000000', NULL, NULL, 1000, 1000,
     '2026-11-01 08:00:00.000000'),
    -- Nobody knows how much is left.
    (3, 'S3', 2, 'open', '2026-11-01 08:00:00.000000', '2026-11-02 08:00:00.000000', NULL, NULL,
     NULL, '2026-11-01 08:00:00.000000'),
    (4, 'S4', 3, 'empty', '2026-11-01 08:00:00.000000', '2026-11-02 08:00:00.000000',
     '2026-11-03 08:00:00.000000', 1000, 0, '2026-11-01 08:00:00.000000'),
    (5, 'S5', 4, 'sealed', '2026-11-01 08:00:00.000000', NULL, NULL, 500, 500,
     '2026-11-01 08:00:00.000000');

INSERT INTO printer (id, name, serial, host) VALUES
    (1, 'P1S', 'TEST0001', '192.0.2.10'),
    (2, 'X1', 'TEST0002', '192.0.2.11');
