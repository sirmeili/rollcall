-- What the lookups read besides stock.sql, which comes first: events, tags, holds and the requests
-- they are for, possible duplicates and spools on order.

INSERT INTO user (id, username, password_hash, role, password_changed_at, created_at) VALUES
    (91, 'sam', 'none', 'viewer', '2026-01-01 08:00:00.000000', '2026-01-01 08:00:00.000000');
INSERT INTO device (id, name, token_hash, created_at) VALUES
    ('shelf', 'Shelf scanner', 'no such hash', '2026-01-01 08:00:00.000000');

INSERT INTO event
    (id, spool_id, type, source, device_id, user_id, machine_token_id, occurred_at, recorded_at,
     flagged, payload_json, reviewed_at, reviewed_by, reviewed_by_token_id)
VALUES
    ('10000000000040008000000000000001', 1, 'received', 'scanner', 'shelf', NULL, NULL,
     '2026-11-01 09:00:00.000000', '2026-11-01 09:00:01.500000', 0, 'null', NULL, NULL, NULL),
    -- Recorded at the same moment as the one before it.
    ('10000000000040008000000000000002', 2, 'received', 'scanner', 'shelf', NULL, NULL,
     '2026-11-01 09:00:00.123456', '2026-11-01 09:00:01.500000', 0, NULL, NULL, NULL, NULL),
    ('10000000000040008000000000000003', 2, 'opened', 'ui', NULL, 90, NULL,
     '2026-11-02 10:11:12.100000', '2026-11-02 10:11:13.000000', 0, 'null', NULL, NULL, NULL),
    -- Received again once it was open: flagged, and waiting in Review.
    ('10000000000040008000000000000004', 2, 'received', 'scanner', 'shelf', NULL, NULL,
     '2026-11-03 10:00:00.000000', '2026-11-03 10:00:00.000000', 1, 'null', NULL, NULL, NULL),
    -- Opened by a machine token since revoked. Then flagged, and accepted by a user.
    ('10000000000040008000000000000005', 3, 'opened', 'machine_token', NULL, NULL, 90,
     '2026-11-02 10:00:00.000000', '2026-11-02 10:00:00.000000', 0, 'null', NULL, NULL, NULL),
    ('10000000000040008000000000000006', 3, 'empty', 'scanner', 'shelf', NULL, NULL,
     '2026-11-20 23:59:59.999999', '2026-11-21 00:00:00.000000', 1, 'null',
     '2026-11-22 08:00:00.000000', 90, NULL),
    -- By hand, with neither a user nor a token. Then undone, by a machine token.
    ('10000000000040008000000000000007', 4, 'empty', 'ui', NULL, NULL, NULL,
     '2026-11-03 09:00:00.000000', '2026-11-03 09:00:00.000000', 1, 'null', NULL, NULL, NULL),
    ('10000000000040008000000000000008', 4, 'revert', 'machine_token', NULL, NULL, 90,
     '2026-11-03 09:05:00.000000', '2026-11-03 09:05:00.000000', 0,
     '{"reverts": "10000000-0000-4000-8000-000000000007"}', NULL, NULL, NULL),
    -- The AMS saw this one first, so Review offers Accept as new.
    ('10000000000040008000000000000009', 5, 'opened', 'ams', NULL, NULL, NULL,
     '2026-11-04 09:00:00.000000', '2026-11-04 09:00:00.250000', 1, 'null', NULL, NULL, NULL),
    -- Flagged, and accepted by a machine token, then by a token that wasn't recorded.
    ('1000000000004000800000000000000a', 6, 'received', 'scanner', 'shelf', NULL, NULL,
     '2026-11-05 09:00:00.000000', '2026-11-05 09:00:00.000000', 1, 'null',
     '2026-11-06 08:00:00.000000', NULL, 90),
    ('1000000000004000800000000000000b', 6, 'received', 'scanner', 'shelf', NULL, NULL,
     '2026-11-05 10:00:00.000000', '2026-11-05 10:00:00.000000', 1, 'null',
     '2026-11-06 09:00:00.000000', NULL, NULL),
    -- The AMS opened this one after it was received, so there it is only flagged.
    ('1000000000004000800000000000000c', 7, 'received', 'ui', NULL, 90, NULL,
     '2026-11-06 09:00:00.000000', '2026-11-06 09:00:00.000000', 0, 'null', NULL, NULL, NULL),
    ('1000000000004000800000000000000d', 7, 'opened', 'ams', NULL, NULL, NULL,
     '2026-11-07 09:00:00.000000', '2026-11-07 09:00:00.000000', 1, 'null', NULL, NULL, NULL);
UPDATE event SET reverted_by = '10000000000040008000000000000008'
WHERE id = '10000000000040008000000000000007';

-- The JSON is as Python writes it. A tag that couldn't be read has the JSON value null, or none.
INSERT INTO tag
    (id, uid, spool_id, raw_blocks, decoded_json, decoder_version, first_seen_at, dismissed_at)
VALUES
    (1, 'BBBBBBBB', 2, '["00"]', 'null', NULL, '2026-11-02 10:11:12.000000', NULL),
    (2, 'AAAAAAAA', 2, '["00"]',
     '{"variant_id": "A00-K00", "material_id": "GFA00", "spool_weight_g": 1000, "diameter_mm": 1.75, "width_mm": 66.0, "extra": {"z": [1, null, true], "a": "\u00e9 \u68ee"}}',
     1, '2026-11-01 09:00:00.123456', NULL),
    (3, 'CCCCCCCC', NULL, 'null', NULL, NULL, '2026-11-08 09:00:00.000000', NULL),
    (4, 'DDDDDDDD', NULL, '["00"]', '{"tray_uid": "", "material_id": "GFA00"}', 1,
     '2026-11-09 09:00:00.000000', NULL),
    -- Seen at the same moment as the one before.
    (5, 'EEEEEEEE', NULL, 'null', 'null', NULL, '2026-11-09 09:00:00.000000', NULL),
    (6, 'FFFFFFFF', NULL, 'null', 'null', NULL, '2026-11-10 09:00:00.000000',
     '2026-11-11 09:00:00.000000');

INSERT INTO print_request
    (id, requester_id, title, notes, quantity, priority, status, created_at, updated_at)
VALUES
    (1, 91, 'Lamp "shade"', '', 1, 'normal', 'queued', '2026-11-01 09:00:00.000000',
     '2026-11-01 09:00:00.000000'),
    (2, 91, 'Vase', '', 1, 'normal', 'printing', '2026-11-01 09:00:00.000000',
     '2026-11-01 09:00:00.000000');
-- The lamp has two choices.
INSERT INTO filament_choice (id, request_id, position, product_id, note) VALUES
    (1, 1, 0, 1, ''), (2, 1, 1, 1, ''), (3, 2, 0, 1, '');
INSERT INTO spool_hold
    (id, spool_id, grams, holder_type, holder_id, created_at, released_at, release_reason)
VALUES
    -- More than is left, but not without the request that is printing.
    (1, 1, 600, 'filament_choice', 3, '2026-11-02 09:00:00.000000', NULL, NULL),
    (2, 1, 300, 'filament_choice', 1, '2026-11-02 09:00:00.000000', NULL, NULL),
    (3, 1, 200, 'filament_choice', 2, '2026-11-02 09:00:00.000000', NULL, NULL),
    -- Released, so it holds nothing.
    (4, 1, 999, 'filament_choice', 1, '2026-11-02 09:00:00.000000', '2026-11-03 09:00:00.000000',
     'changed'),
    -- More than is left.
    (5, 2, 150, 'filament_choice', 2, '2026-11-02 09:00:00.000000', NULL, NULL),
    -- Not a request's.
    (6, 7, 10, 'something_else', 1, '2026-11-02 09:00:00.000000', NULL, NULL),
    (7, 7, 20, 'filament_choice', 99, '2026-11-02 09:00:00.000000', NULL, NULL);

INSERT INTO shopping_list_item (id, product_id, on_order) VALUES (1, 1, 2), (2, 5, 0);

INSERT INTO possible_duplicate (id, product_id, state, created_at) VALUES
    (1, 1, 'open', '2026-11-10 09:00:00.000000'),
    (2, 2, 'kept_separate', '2026-11-11 09:00:00.000000'),
    (3, 3, 'open', '2026-11-12 09:00:00.000000'),
    -- At the same moment as the one before.
    (4, 5, 'open', '2026-11-12 09:00:00.000000');
-- Listed by the product's age, not in this order.
INSERT INTO possible_duplicate_candidate (id, duplicate_id, product_id) VALUES
    (1, 1, 4), (2, 1, 2), (3, 2, 4), (4, 3, 4), (5, 4, 4);
