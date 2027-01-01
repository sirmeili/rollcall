-- The tables as release 1.4.0 has them, the last release whose schema the Python server kept.
-- A new database gets them from here. One made by 1.4.0 has them already, so there this only
-- counts as done (src/schema.rs). Never edit it: sqlx refuses a database whose migrations changed.

CREATE TABLE alembic_version (
	version_num VARCHAR(32) NOT NULL, 
	CONSTRAINT alembic_version_pkc PRIMARY KEY (version_num)
);

CREATE TABLE printer (
	id INTEGER NOT NULL, 
	name VARCHAR(100) NOT NULL, 
	serial VARCHAR(32) NOT NULL, 
	host VARCHAR(255) NOT NULL, port INTEGER DEFAULT '8883' NOT NULL, cert_sha256 VARCHAR(64), last_report_at DATETIME, access_code VARCHAR(512), 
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
	created_at DATETIME NOT NULL, nearly_out_pct INTEGER DEFAULT '15' NOT NULL, from_ams BOOLEAN DEFAULT 0 NOT NULL, catalog_auto_uuid VARCHAR(36), catalog_manual_uuid VARCHAR(36), catalog_manual_by INTEGER, catalog_manual_at DATETIME, catalog_manual_line VARCHAR(200), catalog_manual_name VARCHAR(200), from_catalog BOOLEAN DEFAULT 0 NOT NULL, catalog_manual_token_id INTEGER, almost_gone_pct INTEGER DEFAULT '5' NOT NULL, default_price_minor INTEGER, 
	CONSTRAINT pk_product PRIMARY KEY (id), 
	CONSTRAINT uq_product_material_id UNIQUE (material_id, variant_id, color_rgba)
);

CREATE TABLE tag (
	id INTEGER NOT NULL, 
	uid VARCHAR(8) NOT NULL, 
	spool_id INTEGER, 
	raw_blocks JSON, 
	decoded_json JSON, 
	decoder_version INTEGER, 
	first_seen_at DATETIME NOT NULL, dismissed_at DATETIME, 
	CONSTRAINT pk_tag PRIMARY KEY (id), 
	CONSTRAINT fk_tag_spool_id_spool FOREIGN KEY(spool_id) REFERENCES spool (id), 
	CONSTRAINT uq_tag_uid UNIQUE (uid)
);

CREATE INDEX ix_tag_spool_id ON tag (spool_id);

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
	created_at DATETIME NOT NULL, likely_empty_dismissed_at DATETIME, net_weight_g INTEGER, grams_left_g INTEGER, arrival_counted BOOLEAN DEFAULT 0 NOT NULL, arrival_event_id CHAR(32), nearly_out_notified_at DATETIME, almost_gone_notified_at DATETIME, spool_price_minor INTEGER, 
	CONSTRAINT pk_spool PRIMARY KEY (id), 
	CONSTRAINT uq_spool_tray_uid UNIQUE (tray_uid), 
	CONSTRAINT fk_spool_product_id_product FOREIGN KEY(product_id) REFERENCES product (id), 
	CONSTRAINT ck_spool_spool_state CHECK (state IN ('sealed', 'open', 'empty'))
);

CREATE INDEX ix_spool_product_id ON spool (product_id);

CREATE TABLE user (
	id INTEGER NOT NULL, 
	username VARCHAR(32) NOT NULL, 
	password_hash VARCHAR(255) NOT NULL, 
	role VARCHAR(6) NOT NULL, 
	disabled_at DATETIME, 
	last_login_at DATETIME, 
	password_changed_at DATETIME NOT NULL, 
	created_at DATETIME NOT NULL, requester BOOLEAN DEFAULT 0 NOT NULL, email VARCHAR(254), 
	CONSTRAINT pk_user PRIMARY KEY (id), 
	CONSTRAINT uq_user_username UNIQUE (username), 
	CONSTRAINT ck_user_user_role CHECK (role IN ('viewer', 'editor', 'admin'))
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

CREATE INDEX ix_session_user_id ON session (user_id);

CREATE TABLE printer_slot (
	id INTEGER NOT NULL, 
	printer_id INTEGER NOT NULL, 
	ams_index INTEGER NOT NULL, 
	tray_index INTEGER NOT NULL, 
	tray_uuid VARCHAR(32), 
	spool_id INTEGER, 
	filament_type VARCHAR(32), 
	color_rgba VARCHAR(8), 
	remaining_pct INTEGER, 
	updated_at DATETIME NOT NULL, 
	CONSTRAINT pk_printer_slot PRIMARY KEY (id), 
	CONSTRAINT fk_printer_slot_printer_id_printer FOREIGN KEY(printer_id) REFERENCES printer (id), 
	CONSTRAINT fk_printer_slot_spool_id_spool FOREIGN KEY(spool_id) REFERENCES spool (id), 
	CONSTRAINT uq_printer_slot_printer_id UNIQUE (printer_id, ams_index, tray_index)
);

CREATE INDEX ix_printer_slot_printer_id ON printer_slot (printer_id);

CREATE INDEX ix_printer_slot_spool_id ON printer_slot (spool_id);

CREATE TABLE seeded_printer (
	serial VARCHAR(32) NOT NULL, 
	seeded_at DATETIME NOT NULL, 
	CONSTRAINT pk_seeded_printer PRIMARY KEY (serial)
);

CREATE TABLE "device" (
	id VARCHAR(64) NOT NULL, 
	name VARCHAR(100) NOT NULL, 
	token_hash VARCHAR(64) NOT NULL, 
	revoked_at DATETIME, 
	last_seen_at DATETIME, 
	fw_version VARCHAR(32), 
	created_at DATETIME NOT NULL, 
	queue_length INTEGER, 
	user_id INTEGER, 
	CONSTRAINT pk_device PRIMARY KEY (id), 
	CONSTRAINT uq_device_token_hash UNIQUE (token_hash), 
	CONSTRAINT fk_device_user_id_user FOREIGN KEY(user_id) REFERENCES user (id)
);

CREATE INDEX ix_device_user_id ON device (user_id);

CREATE TABLE catalog_brand (
	uuid VARCHAR(36) NOT NULL, 
	name VARCHAR(200) NOT NULL, 
	moved_from JSON NOT NULL, 
	CONSTRAINT pk_catalog_brand PRIMARY KEY (uuid)
);

CREATE TABLE catalog_sync (
	id INTEGER NOT NULL, 
	started_at DATETIME NOT NULL, 
	finished_at DATETIME NOT NULL, 
	result VARCHAR(12) NOT NULL, 
	reason VARCHAR(200), 
	dataset_version VARCHAR(64), 
	etag VARCHAR(200), 
	last_modified VARCHAR(64), source VARCHAR(11) DEFAULT 'ofdb' NOT NULL CONSTRAINT ck_catalog_sync_catalog_source CHECK (source IN ('ofdb', 'bambustudio')), 
	CONSTRAINT pk_catalog_sync PRIMARY KEY (id), 
	CONSTRAINT ck_catalog_sync_sync_result CHECK (result IN ('updated', 'not_modified', 'failed'))
);

CREATE TABLE catalog_filament (
	uuid VARCHAR(36) NOT NULL, 
	brand_uuid VARCHAR(36) NOT NULL, 
	position INTEGER NOT NULL, 
	name VARCHAR(200) NOT NULL, 
	material VARCHAR(64) NOT NULL, 
	density FLOAT, 
	min_print_temperature INTEGER, 
	max_print_temperature INTEGER, 
	min_bed_temperature INTEGER, 
	max_bed_temperature INTEGER, 
	moved_from JSON NOT NULL, 
	CONSTRAINT pk_catalog_filament PRIMARY KEY (uuid), 
	CONSTRAINT fk_catalog_filament_brand_uuid_catalog_brand FOREIGN KEY(brand_uuid) REFERENCES catalog_brand (uuid)
);

CREATE INDEX ix_catalog_filament_brand_uuid ON catalog_filament (brand_uuid);

CREATE TABLE catalog_variant (
	uuid VARCHAR(36) NOT NULL, 
	filament_uuid VARCHAR(36) NOT NULL, 
	position INTEGER NOT NULL, 
	name VARCHAR(200) NOT NULL, 
	color_hex VARCHAR(6) NOT NULL, 
	extra_hexes JSON NOT NULL, 
	discontinued BOOLEAN NOT NULL, 
	moved_from JSON NOT NULL, gradient BOOLEAN DEFAULT '0' NOT NULL, 
	CONSTRAINT pk_catalog_variant PRIMARY KEY (uuid), 
	CONSTRAINT fk_catalog_variant_filament_uuid_catalog_filament FOREIGN KEY(filament_uuid) REFERENCES catalog_filament (uuid)
);

CREATE INDEX ix_catalog_variant_filament_uuid ON catalog_variant (filament_uuid);

CREATE TABLE catalog_size (
	uuid VARCHAR(36) NOT NULL, 
	variant_uuid VARCHAR(36) NOT NULL, 
	filament_weight FLOAT NOT NULL, 
	refill BOOLEAN NOT NULL, 
	article_number VARCHAR(64), 
	discontinued BOOLEAN NOT NULL, 
	purchase_links JSON NOT NULL, 
	moved_from JSON NOT NULL, 
	CONSTRAINT pk_catalog_size PRIMARY KEY (uuid), 
	CONSTRAINT fk_catalog_size_variant_uuid_catalog_variant FOREIGN KEY(variant_uuid) REFERENCES catalog_variant (uuid)
);

CREATE INDEX ix_catalog_size_variant_uuid ON catalog_size (variant_uuid);

CREATE TABLE bambu_color_code (
	id INTEGER NOT NULL, 
	bambu_code VARCHAR(16) NOT NULL, 
	filament_id VARCHAR(16) NOT NULL, 
	color_code VARCHAR(16) NOT NULL, 
	CONSTRAINT pk_bambu_color_code PRIMARY KEY (id)
);

CREATE TABLE request_upload (
	id CHAR(32) NOT NULL, 
	user_id INTEGER NOT NULL, 
	stored_name VARCHAR(64) NOT NULL, 
	file_name VARCHAR(255) NOT NULL, 
	size INTEGER NOT NULL, 
	sha256 VARCHAR(64) NOT NULL, 
	kind VARCHAR(3) NOT NULL, 
	created_at DATETIME NOT NULL, model_details JSON, 
	CONSTRAINT pk_request_upload PRIMARY KEY (id), 
	CONSTRAINT fk_request_upload_user_id_user FOREIGN KEY(user_id) REFERENCES user (id), 
	CONSTRAINT uq_request_upload_stored_name UNIQUE (stored_name), 
	CONSTRAINT ck_request_upload_upload_file_kind CHECK (kind IN ('3mf', 'stl'))
);

CREATE INDEX ix_request_upload_user_id ON request_upload (user_id);

CREATE TABLE filament_choice (
	id INTEGER NOT NULL, 
	request_id INTEGER NOT NULL, 
	position INTEGER NOT NULL, 
	product_id INTEGER, 
	catalog_uuid VARCHAR(36), 
	catalog_line VARCHAR(200), 
	catalog_name VARCHAR(200), 
	catalog_hexes JSON, 
	note VARCHAR(80) NOT NULL, grams INTEGER, model_filament INTEGER, 
	CONSTRAINT pk_filament_choice PRIMARY KEY (id), 
	CONSTRAINT ck_filament_choice_product_or_catalog_color CHECK ((product_id IS NULL) <> (catalog_uuid IS NULL)), 
	CONSTRAINT fk_filament_choice_product_id_product FOREIGN KEY(product_id) REFERENCES product (id), 
	CONSTRAINT fk_filament_choice_request_id_print_request FOREIGN KEY(request_id) REFERENCES print_request (id)
);

CREATE INDEX ix_filament_choice_request_id ON filament_choice (request_id);

CREATE TABLE request_photo (
	id CHAR(32) NOT NULL, 
	request_id INTEGER, 
	stored_name VARCHAR(64) NOT NULL, 
	email_stored_name VARCHAR(64) NOT NULL, 
	uploaded_by INTEGER NOT NULL, 
	uploaded_at DATETIME NOT NULL, 
	file_name VARCHAR(255) NOT NULL, 
	CONSTRAINT pk_request_photo PRIMARY KEY (id), 
	CONSTRAINT fk_request_photo_request_id_print_request FOREIGN KEY(request_id) REFERENCES print_request (id), 
	CONSTRAINT fk_request_photo_uploaded_by_user FOREIGN KEY(uploaded_by) REFERENCES user (id), 
	CONSTRAINT uq_request_photo_email_stored_name UNIQUE (email_stored_name), 
	CONSTRAINT uq_request_photo_stored_name UNIQUE (stored_name)
);

CREATE INDEX ix_request_photo_request_id ON request_photo (request_id);

CREATE INDEX ix_request_photo_uploaded_by ON request_photo (uploaded_by);

CREATE TABLE spool_hold (
	id INTEGER NOT NULL, 
	spool_id INTEGER NOT NULL, 
	grams INTEGER NOT NULL, 
	holder_type VARCHAR(32) NOT NULL, 
	holder_id INTEGER NOT NULL, 
	created_at DATETIME NOT NULL, 
	released_at DATETIME, 
	release_reason VARCHAR(10), 
	CONSTRAINT pk_spool_hold PRIMARY KEY (id), 
	CONSTRAINT fk_spool_hold_spool_id_spool FOREIGN KEY(spool_id) REFERENCES spool (id), 
	CONSTRAINT ck_spool_hold_hold_release_reason CHECK (release_reason IN ('done', 'failed', 'cancelled', 'spool_gone', 'changed'))
);

CREATE INDEX ix_spool_hold_holder_id ON spool_hold (holder_id);

CREATE INDEX ix_spool_hold_spool_id ON spool_hold (spool_id);

CREATE TABLE shopping_list_item (
	id INTEGER NOT NULL, 
	product_id INTEGER NOT NULL, 
	on_order INTEGER DEFAULT '0' NOT NULL, 
	chosen_size_g INTEGER, 
	dismissed_need INTEGER, 
	CONSTRAINT pk_shopping_list_item PRIMARY KEY (id), 
	CONSTRAINT fk_shopping_list_item_product_id_product FOREIGN KEY(product_id) REFERENCES product (id), 
	CONSTRAINT uq_shopping_list_item_product_id UNIQUE (product_id)
);

CREATE TABLE possible_duplicate_candidate (
	id INTEGER NOT NULL, 
	duplicate_id INTEGER NOT NULL, 
	product_id INTEGER NOT NULL, 
	CONSTRAINT pk_possible_duplicate_candidate PRIMARY KEY (id), 
	CONSTRAINT fk_possible_duplicate_candidate_duplicate_id_possible_duplicate FOREIGN KEY(duplicate_id) REFERENCES possible_duplicate (id), 
	CONSTRAINT fk_possible_duplicate_candidate_product_id_product FOREIGN KEY(product_id) REFERENCES product (id), 
	CONSTRAINT uq_possible_duplicate_candidate_duplicate_id UNIQUE (duplicate_id, product_id)
);

CREATE INDEX ix_possible_duplicate_candidate_duplicate_id ON possible_duplicate_candidate (duplicate_id);

CREATE INDEX ix_possible_duplicate_candidate_product_id ON possible_duplicate_candidate (product_id);

CREATE TABLE vapid_key (
	id INTEGER NOT NULL, 
	private_key TEXT NOT NULL, 
	public_key VARCHAR(128) NOT NULL, 
	created_at DATETIME NOT NULL, 
	CONSTRAINT pk_vapid_key PRIMARY KEY (id)
);

CREATE TABLE "push_endpoint" (
	device_id VARCHAR(64) NOT NULL, 
	route VARCHAR(8) NOT NULL, 
	endpoint TEXT NOT NULL, 
	p256dh VARCHAR(128), 
	auth VARCHAR(64), 
	registered_at DATETIME NOT NULL, 
	last_success_at DATETIME, 
	failures INTEGER NOT NULL, failing_since DATETIME, 
	CONSTRAINT pk_push_endpoint PRIMARY KEY (device_id), 
	CONSTRAINT fk_push_endpoint_device_id_device FOREIGN KEY(device_id) REFERENCES device (id), 
	CONSTRAINT ck_push_endpoint_push_route CHECK (route IN ('web_push', 'fcm'))
);

CREATE TABLE next_to_print (
	id INTEGER NOT NULL, 
	printer_id INTEGER NOT NULL, 
	request_id INTEGER NOT NULL, 
	printer_name VARCHAR(100) NOT NULL, 
	marked_at DATETIME NOT NULL, 
	CONSTRAINT pk_next_to_print PRIMARY KEY (id), 
	CONSTRAINT fk_next_to_print_printer_id_printer FOREIGN KEY(printer_id) REFERENCES printer (id) ON DELETE CASCADE, 
	CONSTRAINT fk_next_to_print_request_id_print_request FOREIGN KEY(request_id) REFERENCES print_request (id), 
	CONSTRAINT uq_next_to_print_printer_id UNIQUE (printer_id)
);

CREATE INDEX ix_next_to_print_request_id ON next_to_print (request_id);

CREATE TABLE request_print_job (
	id INTEGER NOT NULL, 
	print_job_id INTEGER NOT NULL, 
	request_id INTEGER NOT NULL, 
	attempt INTEGER NOT NULL, 
	CONSTRAINT pk_request_print_job PRIMARY KEY (id), 
	CONSTRAINT fk_request_print_job_print_job_id_print_job FOREIGN KEY(print_job_id) REFERENCES print_job (id) ON DELETE CASCADE, 
	CONSTRAINT fk_request_print_job_request_id_print_request FOREIGN KEY(request_id) REFERENCES print_request (id), 
	CONSTRAINT uq_request_print_job_print_job_id UNIQUE (print_job_id)
);

CREATE INDEX ix_request_print_job_request_id ON request_print_job (request_id);

CREATE TABLE hold_share (
	hold_id INTEGER NOT NULL, 
	grams INTEGER NOT NULL, 
	CONSTRAINT pk_hold_share PRIMARY KEY (hold_id), 
	CONSTRAINT fk_hold_share_hold_id_spool_hold FOREIGN KEY(hold_id) REFERENCES spool_hold (id)
);

CREATE TABLE taken_share (
	id INTEGER NOT NULL, 
	request_print_job_id INTEGER NOT NULL, 
	hold_id INTEGER NOT NULL, 
	grams INTEGER NOT NULL, 
	CONSTRAINT pk_taken_share PRIMARY KEY (id), 
	CONSTRAINT fk_taken_share_hold_id_spool_hold FOREIGN KEY(hold_id) REFERENCES spool_hold (id), 
	CONSTRAINT fk_taken_share_request_print_job_id_request_print_job FOREIGN KEY(request_print_job_id) REFERENCES request_print_job (id) ON DELETE CASCADE
);

CREATE INDEX ix_taken_share_hold_id ON taken_share (hold_id);

CREATE INDEX ix_taken_share_request_print_job_id ON taken_share (request_print_job_id);

CREATE TABLE "print_job_slot" (
	id INTEGER NOT NULL, 
	print_job_id INTEGER NOT NULL, 
	ams_index INTEGER NOT NULL, 
	tray_index INTEGER NOT NULL, 
	spool_id INTEGER, 
	start_pct INTEGER, 
	ams_g INTEGER, 
	estimate_g INTEGER, 
	admin_g INTEGER, 
	admin_by_id INTEGER, 
	admin_at DATETIME, 
	applied_g INTEGER DEFAULT '0' NOT NULL, 
	CONSTRAINT pk_print_job_slot PRIMARY KEY (id), 
	CONSTRAINT fk_print_job_slot_spool_id_spool FOREIGN KEY(spool_id) REFERENCES spool (id) ON DELETE SET NULL, 
	CONSTRAINT fk_print_job_slot_print_job_id_print_job FOREIGN KEY(print_job_id) REFERENCES print_job (id) ON DELETE CASCADE, 
	CONSTRAINT uq_print_job_slot_print_job_id UNIQUE (print_job_id, ams_index, tray_index), 
	CONSTRAINT fk_print_job_slot_admin_by_id_user FOREIGN KEY(admin_by_id) REFERENCES user (id) ON DELETE SET NULL
);

CREATE INDEX ix_print_job_slot_spool_id ON print_job_slot (spool_id);

CREATE INDEX ix_print_job_slot_print_job_id ON print_job_slot (print_job_id);

CREATE TABLE "event" (
	id CHAR(32) NOT NULL, 
	spool_id INTEGER NOT NULL, 
	type VARCHAR(8) NOT NULL, 
	source VARCHAR(13) NOT NULL, 
	device_id VARCHAR(64), 
	occurred_at DATETIME NOT NULL, 
	recorded_at DATETIME NOT NULL, 
	flagged BOOLEAN NOT NULL, 
	payload_json JSON, 
	reverted_by CHAR(32), 
	result_json JSON, 
	user_id INTEGER, 
	reviewed_at DATETIME, 
	reviewed_by INTEGER, 
	machine_token_id INTEGER, 
	reviewed_by_token_id INTEGER, 
	CONSTRAINT pk_event PRIMARY KEY (id), 
	CONSTRAINT fk_event_user_id_user FOREIGN KEY(user_id) REFERENCES user (id), 
	CONSTRAINT fk_event_spool_id_spool FOREIGN KEY(spool_id) REFERENCES spool (id), 
	CONSTRAINT fk_event_reverted_by_event FOREIGN KEY(reverted_by) REFERENCES event (id), 
	CONSTRAINT fk_event_device_id_device FOREIGN KEY(device_id) REFERENCES device (id), 
	CONSTRAINT ck_event_event_source CHECK (source IN ('scanner', 'ui', 'ams', 'machine_token')), 
	CONSTRAINT fk_event_machine_token_id_machine_token FOREIGN KEY(machine_token_id) REFERENCES machine_token (id), 
	CONSTRAINT fk_event_reviewed_by_user FOREIGN KEY(reviewed_by) REFERENCES user (id), 
	CONSTRAINT ck_event_event_type CHECK (type IN ('received', 'opened', 'empty', 'revert')), 
	CONSTRAINT fk_event_reviewed_by_token_id_machine_token FOREIGN KEY(reviewed_by_token_id) REFERENCES machine_token (id)
);

CREATE INDEX ix_event_spool_id ON event (spool_id);

CREATE TABLE "machine_token" (
	id INTEGER NOT NULL, 
	name VARCHAR(100) NOT NULL, 
	role VARCHAR(6) NOT NULL, 
	token_hash VARCHAR(64) NOT NULL, 
	created_by INTEGER, 
	created_at DATETIME NOT NULL, 
	last_used_at DATETIME, 
	revoked_at DATETIME, 
	created_by_token_id INTEGER, 
	CONSTRAINT pk_machine_token PRIMARY KEY (id), 
	CONSTRAINT ck_machine_token_machine_token_role CHECK (role IN ('viewer', 'editor', 'admin')), 
	CONSTRAINT fk_machine_token_created_by_user FOREIGN KEY(created_by) REFERENCES user (id), 
	CONSTRAINT uq_machine_token_token_hash UNIQUE (token_hash), 
	CONSTRAINT fk_machine_token_created_by_token_id_machine_token FOREIGN KEY(created_by_token_id) REFERENCES machine_token (id)
);

CREATE TABLE "possible_duplicate" (
	id INTEGER NOT NULL, 
	product_id INTEGER NOT NULL, 
	state VARCHAR(13) NOT NULL, 
	created_at DATETIME NOT NULL, 
	decided_by INTEGER, 
	decided_at DATETIME, 
	decided_by_token_id INTEGER, 
	CONSTRAINT pk_possible_duplicate PRIMARY KEY (id), 
	CONSTRAINT fk_possible_duplicate_decided_by_user FOREIGN KEY(decided_by) REFERENCES user (id), 
	CONSTRAINT ck_possible_duplicate_duplicate_state CHECK (state IN ('open', 'same_product', 'kept_separate')), 
	CONSTRAINT fk_possible_duplicate_product_id_product FOREIGN KEY(product_id) REFERENCES product (id), 
	CONSTRAINT fk_possible_duplicate_decided_by_token_id_machine_token FOREIGN KEY(decided_by_token_id) REFERENCES machine_token (id)
);

CREATE INDEX ix_possible_duplicate_product_id ON possible_duplicate (product_id);

CREATE TABLE "setting" (
	"key" VARCHAR(64) NOT NULL, 
	value VARCHAR(4096) NOT NULL, 
	secret BOOLEAN NOT NULL, 
	updated_at DATETIME NOT NULL, 
	updated_by INTEGER, 
	updated_by_token_id INTEGER, 
	CONSTRAINT pk_setting PRIMARY KEY ("key"), 
	CONSTRAINT fk_setting_updated_by_user FOREIGN KEY(updated_by) REFERENCES user (id) ON DELETE SET NULL, 
	CONSTRAINT fk_setting_updated_by_token_id_machine_token FOREIGN KEY(updated_by_token_id) REFERENCES machine_token (id)
);

CREATE TABLE "shopping_hand_reason" (
	id INTEGER NOT NULL, 
	product_id INTEGER NOT NULL, 
	spools INTEGER NOT NULL, 
	user_id INTEGER, 
	at DATETIME NOT NULL, 
	machine_token_id INTEGER, 
	CONSTRAINT pk_shopping_hand_reason PRIMARY KEY (id), 
	CONSTRAINT fk_shopping_hand_reason_user_id_user FOREIGN KEY(user_id) REFERENCES user (id), 
	CONSTRAINT fk_shopping_hand_reason_product_id_product FOREIGN KEY(product_id) REFERENCES product (id), 
	CONSTRAINT fk_shopping_hand_reason_machine_token_id_machine_token FOREIGN KEY(machine_token_id) REFERENCES machine_token (id)
);

CREATE INDEX ix_shopping_hand_reason_product_id ON shopping_hand_reason (product_id);

CREATE TABLE "shopping_history" (
	id INTEGER NOT NULL, 
	product_id INTEGER NOT NULL, 
	action VARCHAR(20) NOT NULL, 
	spools INTEGER, 
	size_g INTEGER, 
	on_order INTEGER NOT NULL, 
	user_id INTEGER, 
	at DATETIME NOT NULL, 
	machine_token_id INTEGER, 
	CONSTRAINT pk_shopping_history PRIMARY KEY (id), 
	CONSTRAINT fk_shopping_history_product_id_product FOREIGN KEY(product_id) REFERENCES product (id), 
	CONSTRAINT ck_shopping_history_shopping_action CHECK (action IN ('added_by_hand', 'removed_by_hand', 'suggested', 'suggestion_added', 'suggestion_dismissed', 'ordered', 'on_order_changed', 'dismissed', 'brought_back', 'size_changed', 'same_product')), 
	CONSTRAINT fk_shopping_history_user_id_user FOREIGN KEY(user_id) REFERENCES user (id), 
	CONSTRAINT fk_shopping_history_machine_token_id_machine_token FOREIGN KEY(machine_token_id) REFERENCES machine_token (id)
);

CREATE INDEX ix_shopping_history_product_id ON shopping_history (product_id);

CREATE TABLE "shopping_suggestion" (
	id INTEGER NOT NULL, 
	product_id INTEGER, 
	catalog_uuid VARCHAR(36), 
	spools INTEGER NOT NULL, 
	suggested_by INTEGER, 
	suggested_at DATETIME NOT NULL, 
	status VARCHAR(9) NOT NULL, 
	decided_by INTEGER, 
	decided_at DATETIME, 
	suggested_by_token_id INTEGER, 
	decided_by_token_id INTEGER, 
	CONSTRAINT pk_shopping_suggestion PRIMARY KEY (id), 
	CONSTRAINT fk_shopping_suggestion_product_id_product FOREIGN KEY(product_id) REFERENCES product (id), 
	CONSTRAINT ck_shopping_suggestion_suggestion_status CHECK (status IN ('open', 'added', 'dismissed')), 
	CONSTRAINT ck_shopping_suggestion_product_or_catalog_color CHECK ((product_id IS NULL) != (catalog_uuid IS NULL)), 
	CONSTRAINT fk_shopping_suggestion_decided_by_user FOREIGN KEY(decided_by) REFERENCES user (id), 
	CONSTRAINT fk_shopping_suggestion_suggested_by_token_id_machine_token FOREIGN KEY(suggested_by_token_id) REFERENCES machine_token (id), 
	CONSTRAINT fk_shopping_suggestion_suggested_by_user FOREIGN KEY(suggested_by) REFERENCES user (id), 
	CONSTRAINT fk_shopping_suggestion_decided_by_token_id_machine_token FOREIGN KEY(decided_by_token_id) REFERENCES machine_token (id)
);

CREATE INDEX ix_shopping_suggestion_product_id ON shopping_suggestion (product_id);

CREATE TABLE "notification_choice" (
	user_id INTEGER NOT NULL, 
	kind VARCHAR(14) NOT NULL, 
	channel VARCHAR(5) NOT NULL, 
	"on" BOOLEAN NOT NULL, 
	CONSTRAINT pk_notification_choice PRIMARY KEY (user_id, kind, channel), 
	CONSTRAINT fk_notification_choice_user_id_user FOREIGN KEY(user_id) REFERENCES user (id), 
	CONSTRAINT ck_notification_choice_notification_channel CHECK (channel IN ('email', 'phone')), 
	CONSTRAINT ck_notification_choice_notification_kind CHECK (kind IN ('new_request', 'request_update', 'new_photo', 'low_stock', 'suggestion', 'nearly_out', 'almost_gone', 'backup_failed'))
);

CREATE TABLE "print_job" (
	id INTEGER NOT NULL, 
	printer_id INTEGER, 
	printer_name VARCHAR(100) NOT NULL, 
	task_id VARCHAR(64) NOT NULL, 
	name VARCHAR(255), 
	started_at DATETIME NOT NULL, 
	ended_at DATETIME, 
	result VARCHAR(12), 
	result_corrected BOOLEAN DEFAULT 0 NOT NULL, 
	progress_pct INTEGER, 
	person_id INTEGER, 
	person_by_id INTEGER, 
	person_at DATETIME, 
	CONSTRAINT pk_print_job PRIMARY KEY (id), 
	CONSTRAINT ck_print_job_print_job_result CHECK (result IN ('finished', 'failed', 'end_not_seen')), 
	CONSTRAINT fk_print_job_printer_id_printer FOREIGN KEY(printer_id) REFERENCES printer (id) ON DELETE SET NULL, 
	CONSTRAINT fk_print_job_person_id_user FOREIGN KEY(person_id) REFERENCES user (id) ON DELETE SET NULL, 
	CONSTRAINT fk_print_job_person_by_id_user FOREIGN KEY(person_by_id) REFERENCES user (id) ON DELETE SET NULL
);

CREATE INDEX ix_print_job_printer_id ON print_job (printer_id);

CREATE TABLE collection (
	id INTEGER NOT NULL, 
	name VARCHAR(100) NOT NULL, 
	description VARCHAR(2000) DEFAULT '' NOT NULL, 
	owner_id INTEGER, 
	created_at DATETIME NOT NULL, 
	renamed_at DATETIME, 
	CONSTRAINT pk_collection PRIMARY KEY (id), 
	CONSTRAINT fk_collection_owner_id_user FOREIGN KEY(owner_id) REFERENCES user (id) ON DELETE SET NULL
);

CREATE INDEX ix_collection_owner_id ON collection (owner_id);

CREATE UNIQUE INDEX uq_collection_owner_name ON collection (owner_id, lower(name));

CREATE TABLE collection_print_job (
	id INTEGER NOT NULL, 
	print_job_id INTEGER NOT NULL, 
	collection_id INTEGER NOT NULL, 
	put_in_at DATETIME NOT NULL, 
	CONSTRAINT pk_collection_print_job PRIMARY KEY (id), 
	CONSTRAINT fk_collection_print_job_collection_id_collection FOREIGN KEY(collection_id) REFERENCES collection (id) ON DELETE CASCADE, 
	CONSTRAINT fk_collection_print_job_print_job_id_print_job FOREIGN KEY(print_job_id) REFERENCES print_job (id) ON DELETE CASCADE, 
	CONSTRAINT uq_collection_print_job_print_job_id UNIQUE (print_job_id)
);

CREATE INDEX ix_collection_print_job_collection_id ON collection_print_job (collection_id);

CREATE TABLE collection_label (
	id INTEGER NOT NULL, 
	collection_id INTEGER NOT NULL, 
	label VARCHAR(40) NOT NULL, 
	CONSTRAINT pk_collection_label PRIMARY KEY (id), 
	CONSTRAINT fk_collection_label_collection_id_collection FOREIGN KEY(collection_id) REFERENCES collection (id) ON DELETE CASCADE
);

CREATE INDEX ix_collection_label_collection_id ON collection_label (collection_id);

CREATE UNIQUE INDEX uq_collection_label ON collection_label (collection_id, lower(label));

CREATE TABLE "print_request" (
	id INTEGER NOT NULL, 
	requester_id INTEGER NOT NULL, 
	title VARCHAR(120) NOT NULL, 
	notes VARCHAR(2000) NOT NULL, 
	quantity INTEGER NOT NULL, 
	needed_by DATE, 
	priority VARCHAR(7) NOT NULL, 
	link VARCHAR(2000), 
	status VARCHAR(19) NOT NULL, 
	file_stored_name VARCHAR(64), 
	file_name VARCHAR(255), 
	file_size INTEGER, 
	file_sha256 VARCHAR(64), 
	file_kind VARCHAR(3), 
	created_at DATETIME NOT NULL, 
	updated_at DATETIME NOT NULL, 
	model_details JSON, 
	job_count INTEGER DEFAULT '1' NOT NULL, 
	collection_id INTEGER, 
	collection_put_in_at DATETIME, 
	CONSTRAINT pk_print_request PRIMARY KEY (id), 
	CONSTRAINT ck_print_request_request_priority CHECK (priority IN ('urgent', 'normal', 'no_rush')), 
	CONSTRAINT ck_print_request_model_file_kind CHECK (file_kind IN ('3mf', 'stl')), 
	CONSTRAINT fk_print_request_requester_id_user FOREIGN KEY(requester_id) REFERENCES user (id), 
	CONSTRAINT ck_print_request_request_status CHECK (status IN ('submitted', 'approved', 'waiting_on_filament', 'queued', 'printing', 'done', 'picked_up', 'rejected', 'cancelled', 'failed')), 
	CONSTRAINT fk_print_request_collection_id_collection FOREIGN KEY(collection_id) REFERENCES collection (id) ON DELETE SET NULL
);

CREATE INDEX ix_print_request_requester_id ON print_request (requester_id);

CREATE INDEX ix_print_request_collection_id ON print_request (collection_id);

CREATE TABLE "request_history" (
	id INTEGER NOT NULL, 
	request_id INTEGER NOT NULL, 
	kind VARCHAR(18) NOT NULL, 
	user_id INTEGER, 
	at DATETIME NOT NULL, 
	fields JSON, 
	from_value VARCHAR(32), 
	to_value VARCHAR(32), 
	note VARCHAR(500), 
	automatic BOOLEAN DEFAULT 0 NOT NULL, 
	printer_name VARCHAR(100), 
	machine_token_id INTEGER, 
	from_collection VARCHAR(100), 
	to_collection VARCHAR(100), 
	CONSTRAINT pk_request_history PRIMARY KEY (id), 
	CONSTRAINT fk_request_history_request_id_print_request FOREIGN KEY(request_id) REFERENCES print_request (id), 
	CONSTRAINT fk_request_history_user_id_user FOREIGN KEY(user_id) REFERENCES user (id), 
	CONSTRAINT fk_request_history_machine_token_id_machine_token FOREIGN KEY(machine_token_id) REFERENCES machine_token (id), 
	CONSTRAINT ck_request_history_request_history_kind CHECK (kind IN ('submitted', 'edited', 'priority_changed', 'status_changed', 'photo_added', 'photo_removed', 'holds_changed', 'next_to_print', 'unmarked', 'job_count_changed', 'job_linked', 'job_unlinked', 'result_corrected', 'collection_added', 'collection_moved', 'collection_removed'))
);

CREATE INDEX ix_request_history_request_id ON request_history (request_id);

-- Kept so that 1.4.0 still opens the database, for going back to it.
INSERT INTO alembic_version (version_num) VALUES ('3a7e1c5d9b42');
