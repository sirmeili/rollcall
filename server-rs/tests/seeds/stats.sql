-- A few months of printing in the first half of 2026, for the stats. It gives every list in them
-- several entries.

INSERT INTO user (id, username, password_hash, role, password_changed_at, created_at) VALUES
    (1, 'sam', 'none', 'viewer', '2026-01-01 08:00:00.000000', '2026-01-01 08:00:00.000000'),
    (2, 'ann', 'none', 'editor', '2026-01-01 08:00:00.000000', '2026-01-01 08:00:00.000000'),
    (3, 'Zoë', 'none', 'editor', '2026-01-01 08:00:00.000000', '2026-01-01 08:00:00.000000');

-- PLA Basic is sold for material ID GFA00, under two Bambu codes. GFL99 is sold in two lines.
INSERT INTO catalog_brand (uuid, name, moved_from) VALUES ('brand', 'Bambu Lab', '[]');
INSERT INTO catalog_filament (uuid, brand_uuid, position, name, material, moved_from) VALUES
    ('basic', 'brand', 1, 'PLA Basic', 'PLA', '[]'),
    ('matte', 'brand', 2, 'PLA Matte', 'PLA', '[]'),
    ('petg-hf', 'brand', 3, 'PETG HF', 'PETG', '[]');
INSERT INTO catalog_variant
    (uuid, filament_uuid, position, name, color_hex, extra_hexes, discontinued, moved_from)
VALUES
    ('jade', 'basic', 1, 'Jade White', 'F5F5F0', '[]', 0, '[]'),
    ('black', 'basic', 2, 'Black', '000000', '[]', 0, '[]'),
    ('ivory', 'matte', 1, 'Ivory', 'FFFFF0', '[]', 0, '[]'),
    ('white', 'petg-hf', 1, 'White', 'FFFFFF', '[]', 0, '[]');
INSERT INTO catalog_size
    (uuid, variant_uuid, filament_weight, refill, article_number, discontinued, purchase_links,
     moved_from)
VALUES
    ('jade-1', 'jade', 1000, 0, '10101', 0, '[]', '[]'),
    ('black-1', 'black', 1000, 0, '10102', 0, '[]', '[]'),
    ('ivory-1', 'ivory', 1000, 0, '20101', 0, '[]', '[]'),
    -- Its sizes disagree, so White has no Bambu code.
    ('white-1', 'white', 1000, 0, '30101', 0, '[]', '[]'),
    ('white-2', 'white', 500, 0, '30102', 0, '[]', '[]');
INSERT INTO bambu_color_code (bambu_code, filament_id, color_code) VALUES
    ('10101', 'GFA00', 'W0'), ('10102', 'GFA00', 'K0'), ('99999', 'GFA00', 'X0'),
    ('10101', 'GFL99', 'W0'), ('20101', 'GFL99', 'W1'),
    ('30101', 'GFG02', 'W0');

INSERT INTO product
    (id, material_id, variant_id, filament_type, color_rgba, display_name, low_stock_threshold,
     provisional, created_at, catalog_manual_uuid, default_price_minor)
VALUES
    -- In a line by its material ID.
    (1, 'GFA00', 'A00-Z9', 'PLA', '000000FF', 'Black', 0, 0, '2026-01-01 08:00:00.000000', NULL,
     1999),
    -- In a line by its link.
    (2, 'GFG02', 'G02-W0', 'PETG', 'FFFFFFFF', 'White PETG', 0, 0, '2026-01-01 08:00:00.000000',
     'white', NULL),
    -- Its material ID is sold in two lines, so it goes under its material.
    (3, 'GFL99', 'L99-1', 'PLA', 'FF0000FF', 'Red', 0, 0, '2026-01-01 08:00:00.000000', NULL, NULL),
    -- Without a material ID, or with one that no color is sold for.
    (4, NULL, NULL, 'TPU', '00FF00FF', 'Spare', 0, 1, '2026-01-01 08:00:00.000000', NULL, NULL),
    (5, 'GFG02', 'G02-Z1', 'PETG', '0000FFFF', 'Blue', 0, 0, '2026-01-01 08:00:00.000000', NULL,
     3000),
    -- Linked to a color that has left the catalog.
    (6, 'GFA00', 'A00-Z8', 'PLA', '111111FF', 'Another black', 0, 0, '2026-01-01 08:00:00.000000',
     'gone', NULL),
    -- Not used.
    (7, NULL, NULL, 'ABS', '111111FF', 'Unused', 0, 1, '2026-01-01 08:00:00.000000', NULL, NULL);

INSERT INTO spool
    (id, tray_uid, product_id, state, received_at, opened_at, emptied_at, net_weight_g,
     grams_left_g, spool_price_minor, location, created_at)
VALUES
    (1, 'S1', 1, 'open', '2026-01-05 12:00:00.000000', '2026-02-01 12:00:00.000000', NULL, 1000,
     500, NULL, 'AMS slot 1', '2026-01-05 12:00:00.000000'),
    (2, 'S2', 1, 'empty', '2026-01-05 12:00:00.000000', '2026-02-01 12:00:00.000000',
     '2026-03-03 12:00:00.000000', 750, 0, 2499, NULL, '2026-01-05 12:00:00.000000'),
    (3, 'S3', 2, 'empty', '2026-01-06 12:00:00.000000', '2026-02-02 12:00:00.000000',
     '2026-04-20 12:00:00.000000', 1000, 0, NULL, NULL, '2026-01-06 12:00:00.000000'),
    (4, 'S4', 3, 'open', '2026-01-07 12:00:00.000000', '2026-01-10 08:30:00.500000', NULL, 1000,
     900, 2000, NULL, '2026-01-07 12:00:00.000000'),
    (5, 'S5', 4, 'sealed', '2026-01-08 12:00:00.000000', NULL, NULL, NULL, NULL, 1000, NULL,
     '2026-01-08 12:00:00.000000'),
    (6, 'S6', 5, 'open', '2026-01-09 12:00:00.000000', '2026-01-10 08:30:00.500000', NULL, 1000,
     900, NULL, 'Shelf', '2026-01-09 12:00:00.000000'),
    (7, 'S7', 6, 'empty', '2026-01-09 12:00:00.000000', '2026-01-09 12:00:00.000000',
     '2026-03-31 23:59:59.999999', 250, 0, NULL, NULL, '2026-01-09 12:00:00.000000'),
    (8, 'S8', 1, 'empty', '2026-01-05 12:00:00.000000', '2026-04-01 12:00:00.000000',
     '2026-04-02 12:00:00.000000', 1000, 0, 0, NULL, '2026-01-05 12:00:00.000000'),
    -- Without a state, or with one that says it is open but not since when.
    (9, 'S9', 7, NULL, NULL, NULL, NULL, 1000, 1000, NULL, NULL, '2026-01-05 12:00:00.000000'),
    (10, 'S10', 7, 'open', NULL, NULL, NULL, 1000, 1000, NULL, NULL, '2026-01-05 12:00:00.000000');

-- The empty spools were full when they came, except the last, which the AMS saw first.
INSERT INTO event (id, spool_id, type, source, occurred_at, recorded_at, flagged) VALUES
    ('00000000000000000000000000000002', 2, 'received', 'scanner', '2026-01-05 12:00:00.000000',
     '2026-01-05 12:00:00.000000', 0),
    ('00000000000000000000000000000003', 3, 'received', 'scanner', '2026-01-06 12:00:00.000000',
     '2026-01-06 12:00:00.000000', 0),
    ('00000000000000000000000000000007', 7, 'opened', 'scanner', '2026-01-09 12:00:00.000000',
     '2026-01-09 12:00:00.000000', 0),
    ('00000000000000000000000000000008', 8, 'opened', 'ams', '2026-04-01 12:00:00.000000',
     '2026-04-01 12:00:00.000000', 0);

INSERT INTO print_job (id, printer_name, task_id, started_at, ended_at, result, person_id) VALUES
    (1, 'P1S', '1', '2026-02-10 11:00:00.000000', '2026-02-10 12:00:00.000000', 'finished', NULL),
    (2, 'P1S', '2', '2026-02-28 23:00:00.000000', '2026-03-01 00:00:00.000000', 'failed', 2),
    (3, 'P1S', '3', '2026-03-10 11:00:00.000000', '2026-03-10 12:00:00.000000', 'finished', 3),
    (4, 'P1S', '4', '2026-04-01 13:00:00.000000', '2026-04-01 14:00:00.000000', 'end_not_seen', 1),
    (5, 'P1S', '5', '2026-05-10 11:00:00.000000', '2026-05-10 12:00:00.000000', 'finished', 2),
    -- Still running, and outside the range.
    (6, 'P1S', '6', '2026-06-10 11:00:00.000000', NULL, NULL, 2),
    (7, 'P1S', '7', '2025-12-31 11:00:00.000000', '2025-12-31 12:00:00.000000', 'finished', 2),
    (8, 'P1S', '8', '2026-06-30 11:00:00.000000', '2026-06-30 23:59:59.999999', 'finished', NULL);
INSERT INTO print_job_slot
    (print_job_id, ams_index, tray_index, spool_id, start_pct, ams_g, estimate_g, admin_g)
VALUES
    (1, 0, 0, 1, 100, 123, NULL, NULL),
    (1, 0, 1, 2, 100, 77, NULL, NULL),
    (1, 0, 2, 3, 100, 211, 199, NULL),
    (2, 0, 0, 2, 90, 100, 111, NULL),
    (2, 0, 1, 3, 90, NULL, 333, NULL),
    (3, 0, 1, 4, 100, 37, NULL, NULL),
    (3, 0, 2, 5, NULL, NULL, 15, NULL),
    (3, 0, 3, NULL, NULL, 500, NULL, NULL),
    (4, 0, 0, 8, 80, 60, NULL, 55),
    (4, 0, 1, 6, 100, 37, NULL, NULL),
    (5, 0, 0, 1, 60, -5, NULL, NULL),
    (5, 0, 1, 4, 60, NULL, NULL, NULL),
    (5, 0, 2, 6, 60, 5, 0, 13),
    (6, 0, 0, 1, 50, 400, 400, NULL),
    (7, 0, 0, 1, 100, 400, NULL, NULL),
    (8, 0, 0, 1, 40, 1, NULL, NULL);

-- Jobs 1 and 3 are for requests of sam's and ann's, and job 5 is in a collection of Zoë's.
INSERT INTO print_request
    (id, requester_id, title, notes, quantity, priority, status, created_at, updated_at)
VALUES
    (1, 1, 'Lamp', '', 1, 'normal', 'done', '2026-02-01 09:00:00.000000',
     '2026-02-01 09:00:00.000000'),
    (2, 2, 'Vase', '', 1, 'normal', 'done', '2026-02-01 09:00:00.000000',
     '2026-02-01 09:00:00.000000');
INSERT INTO request_print_job (id, print_job_id, request_id, attempt) VALUES (1, 1, 1, 1), (2, 3, 2, 1);
INSERT INTO collection (id, name, owner_id, created_at) VALUES
    (1, 'Holders', 3, '2026-02-01 09:00:00.000000');
INSERT INTO collection_print_job (id, print_job_id, collection_id, put_in_at) VALUES
    (1, 5, 1, '2026-05-11 09:00:00.000000');
