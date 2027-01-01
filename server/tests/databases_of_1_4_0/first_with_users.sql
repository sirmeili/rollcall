-- A database of the first release with users (Alembic revision 4c7498d5acb1), before settings,
-- printer slots, machine tokens and push registrations. The frozen Alembic history in
-- server/src/rollcall/migrations/, which is 1.4.0's, made it once; the text is what
-- `iterdump()` of Python's sqlite3 gives. Don't edit it or make it again.
BEGIN TRANSACTION;
CREATE TABLE alembic_version (
	version_num VARCHAR(32) NOT NULL, 
	CONSTRAINT alembic_version_pkc PRIMARY KEY (version_num)
);
INSERT INTO "alembic_version" VALUES('4c7498d5acb1');
CREATE TABLE device (
	id VARCHAR(64) NOT NULL, 
	name VARCHAR(100) NOT NULL, 
	token_hash VARCHAR(64) NOT NULL, 
	revoked_at DATETIME, 
	last_seen_at DATETIME, 
	fw_version VARCHAR(32), 
	created_at DATETIME NOT NULL, 
	CONSTRAINT pk_device PRIMARY KEY (id), 
	CONSTRAINT uq_device_token_hash UNIQUE (token_hash)
);
CREATE TABLE "event" (
	id CHAR(32) NOT NULL, 
	spool_id INTEGER NOT NULL, 
	type VARCHAR(8) NOT NULL, 
	source VARCHAR(7) NOT NULL, 
	device_id VARCHAR(64), 
	occurred_at DATETIME NOT NULL, 
	recorded_at DATETIME NOT NULL, 
	flagged BOOLEAN NOT NULL, 
	payload_json JSON, 
	reverted_by CHAR(32), 
	result_json JSON, 
	user_id INTEGER, 
	CONSTRAINT pk_event PRIMARY KEY (id), 
	CONSTRAINT fk_event_reverted_by_event FOREIGN KEY(reverted_by) REFERENCES event (id), 
	CONSTRAINT fk_event_device_id_device FOREIGN KEY(device_id) REFERENCES device (id), 
	CONSTRAINT fk_event_spool_id_spool FOREIGN KEY(spool_id) REFERENCES spool (id), 
	CONSTRAINT ck_event_event_type CHECK (type IN ('received', 'opened', 'empty', 'revert')), 
	CONSTRAINT ck_event_event_source CHECK (source IN ('scanner', 'ui', 'ams')), 
	CONSTRAINT fk_event_user_id_user FOREIGN KEY(user_id) REFERENCES user (id)
);
CREATE TABLE printer (
	id INTEGER NOT NULL, 
	name VARCHAR(100) NOT NULL, 
	serial VARCHAR(32) NOT NULL, 
	host VARCHAR(255) NOT NULL, 
	CONSTRAINT pk_printer PRIMARY KEY (id), 
	CONSTRAINT uq_printer_serial UNIQUE (serial)
);
CREATE TABLE product (
	id INTEGER NOT NULL, 
	material_id VARCHAR(16), 
	variant_id VARCHAR(16), 
	filament_type VARCHAR(32) NOT NULL, 
	color_rgba VARCHAR(8) NOT NULL, 
	display_name VARCHAR(100) NOT NULL, 
	low_stock_threshold INTEGER NOT NULL, 
	provisional BOOLEAN NOT NULL, 
	created_at DATETIME NOT NULL, 
	CONSTRAINT pk_product PRIMARY KEY (id), 
	CONSTRAINT uq_product_material_id UNIQUE (material_id, variant_id, color_rgba)
);
CREATE TABLE session (
	id INTEGER NOT NULL, 
	token_hash VARCHAR(64) NOT NULL, 
	user_id INTEGER NOT NULL, 
	created_at DATETIME NOT NULL, 
	expires_at DATETIME NOT NULL, 
	last_seen_at DATETIME NOT NULL, 
	CONSTRAINT pk_session PRIMARY KEY (id), 
	CONSTRAINT fk_session_user_id_user FOREIGN KEY(user_id) REFERENCES user (id), 
	CONSTRAINT uq_session_token_hash UNIQUE (token_hash)
);
CREATE TABLE "spool" (
	id INTEGER NOT NULL, 
	tray_uid VARCHAR(32), 
	product_id INTEGER NOT NULL, 
	state VARCHAR(6), 
	received_at DATETIME, 
	opened_at DATETIME, 
	emptied_at DATETIME, 
	remaining_pct INTEGER, 
	location VARCHAR(100), 
	notes VARCHAR(2000), 
	created_at DATETIME NOT NULL, 
	CONSTRAINT pk_spool PRIMARY KEY (id), 
	CONSTRAINT uq_spool_tray_uid UNIQUE (tray_uid), 
	CONSTRAINT ck_spool_spool_state CHECK (state IN ('sealed', 'open', 'empty')), 
	CONSTRAINT fk_spool_product_id_product FOREIGN KEY(product_id) REFERENCES product (id)
);
CREATE TABLE tag (
	id INTEGER NOT NULL, 
	uid VARCHAR(8) NOT NULL, 
	spool_id INTEGER, 
	raw_blocks JSON, 
	decoded_json JSON, 
	decoder_version INTEGER, 
	first_seen_at DATETIME NOT NULL, 
	CONSTRAINT pk_tag PRIMARY KEY (id), 
	CONSTRAINT fk_tag_spool_id_spool FOREIGN KEY(spool_id) REFERENCES spool (id), 
	CONSTRAINT uq_tag_uid UNIQUE (uid)
);
CREATE TABLE user (
	id INTEGER NOT NULL, 
	username VARCHAR(32) NOT NULL, 
	password_hash VARCHAR(255) NOT NULL, 
	role VARCHAR(6) NOT NULL, 
	disabled_at DATETIME, 
	last_login_at DATETIME, 
	password_changed_at DATETIME NOT NULL, 
	created_at DATETIME NOT NULL, 
	CONSTRAINT pk_user PRIMARY KEY (id), 
	CONSTRAINT uq_user_username UNIQUE (username), 
	CONSTRAINT ck_user_user_role CHECK (role IN ('viewer', 'editor', 'admin'))
);
CREATE INDEX ix_tag_spool_id ON tag (spool_id);
CREATE INDEX ix_spool_product_id ON spool (product_id);
CREATE INDEX ix_session_user_id ON session (user_id);
CREATE INDEX ix_event_spool_id ON event (spool_id);
COMMIT;
