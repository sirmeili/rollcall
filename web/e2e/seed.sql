-- The end-to-end tests' data: one user per role and a little stock, in a database that the server
-- has made (server.mjs). Plain rows: the server has the rules that would make them.

-- Times as the server stores them, and when the stock came.
CREATE TEMP TABLE day AS
SELECT number, strftime('%Y-%m-%d %H:%M:%f000', 'now', '-10 days', '+' || number || ' days') AS time
FROM (SELECT 0 AS number UNION SELECT 1 UNION SELECT 2 UNION SELECT 3 UNION SELECT 10);
CREATE TEMP VIEW today AS SELECT time FROM day WHERE number = 10;

-- The password is the one in helpers.ts.
INSERT INTO user (id, username, password_hash, role, password_changed_at, created_at)
SELECT id, 'e2e-' || role, '$argon2id$v=19$m=65536,t=3,p=4$JGum2V1/tN2Qugi2UsmqBA$nA9t0bYBXfV1HTjWVq+KYvKAn675llTeweuBxujtc2U',
       role, time, time
FROM (SELECT 1 AS id, 'viewer' AS role UNION SELECT 2, 'editor' UNION SELECT 3, 'admin'), today;

INSERT INTO product (id, material_id, variant_id, filament_type, color_rgba, display_name,
                     low_stock_threshold, provisional, created_at)
SELECT 1, 'GFA00', 'A00-K00', 'PLA', '000000FF', 'Black PLA Basic', 1, 0, time FROM today
UNION ALL
SELECT 2, NULL, NULL, 'PETG', '515151FF', 'Dark Gray PETG HF', 0, 1, time FROM today
UNION ALL
SELECT 3, 'GFA00', 'A00-W01', 'PLA', 'FFFFFFFF', 'White PLA Basic', 0, 0, time FROM today;

-- Black PLA: spool 1 sealed, spool 2 open at 12% (low stock, nearly out). Gray PETG: spool 3
-- sealed. White PLA: spool 4 open at 0%, so Review suggests marking it empty.
INSERT INTO spool (id, product_id, state, received_at, opened_at, remaining_pct, location,
                   created_at, net_weight_g, grams_left_g, arrival_counted)
SELECT spool.id, product_id, state, received.time, opened.time, remaining_pct, location,
       today.time, 1000, 1000, 1
FROM (SELECT 1 AS id, 1 AS product_id, 'sealed' AS state, NULL AS opened_on, NULL AS remaining_pct,
             'Shelf A' AS location
      UNION ALL SELECT 2, 1, 'open', 1, 12, 'AMS slot 1'
      UNION ALL SELECT 3, 2, 'sealed', NULL, NULL, 'Shelf B'
      UNION ALL SELECT 4, 3, 'open', 3, 0, NULL) AS spool, today
JOIN day AS received ON received.number = 0
LEFT JOIN day AS opened ON opened.number = opened_on;

-- Spool 1 also has a second Received, flagged for Review.
INSERT INTO event (id, spool_id, type, source, occurred_at, recorded_at, flagged, payload_json)
SELECT lower(hex(randomblob(16))), spool_id, type, 'ui', day.time, today.time, flagged, 'null'
FROM (SELECT 1 AS spool_id, 'received' AS type, 0 AS on_day, 0 AS flagged
      UNION ALL SELECT 1, 'received', 2, 1
      UNION ALL SELECT 2, 'received', 0, 0
      UNION ALL SELECT 2, 'opened', 1, 0
      UNION ALL SELECT 3, 'received', 0, 0
      UNION ALL SELECT 4, 'received', 0, 0
      UNION ALL SELECT 4, 'opened', 3, 0) AS event, today
JOIN day ON day.number = on_day;

-- A printer that is not in PRINTERS (so not connected): its AMS has spool 2 in slot 1, spool 4 in
-- slot 2, a filament without a Bambu tag in slot 3 and nothing in slot 4.
INSERT INTO printer (id, name, serial, host, port)
VALUES (1, 'E2E P1S', 'E2E0001', '192.0.2.10', 8883);
INSERT INTO printer_slot (printer_id, ams_index, tray_index, spool_id, filament_type, color_rgba,
                          remaining_pct, updated_at)
SELECT 1, 0, 0, 2, 'PLA', '000000FF', 12, time FROM today
UNION ALL SELECT 1, 0, 1, 4, 'PLA', 'FFFFFFFF', 0, time FROM today
UNION ALL SELECT 1, 0, 2, NULL, 'PETG', 'FF0000FF', NULL, time FROM today
UNION ALL SELECT 1, 0, 3, NULL, NULL, NULL, NULL, time FROM today;
