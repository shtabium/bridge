//! Bridge-owned metadata only. Never open native Codex databases. Provider-private continuation fields live
//! in a separate protected sidecar table, never general metadata or renderer snapshots.
pub mod securefs;
use bridge_core::{seams::*, *};
use fs2::FileExt;
use rusqlite::{Connection, OptionalExtension, backup::Progress, params};
use std::{fs, path::Path, time::Duration};
fn error(code: ErrorCode) -> SafeError {
    SafeError {
        code,
        message: "Local metadata operation requires review".into(),
        retryable: false,
        recovery: vec![Recovery::ReconcileOperation],
    }
}
fn storage_error(_: impl std::fmt::Display) -> SafeError {
    error(ErrorCode::OperationIndeterminate)
}
fn json(value: &impl serde::Serialize) -> Result<String, SafeError> {
    serde_json::to_string(value).map_err(storage_error)
}
fn key(context: &Context) -> String {
    format!(
        "{}:{}:{}",
        context.installation_id.0,
        context.host_id.0,
        context.thread_id.as_ref().map_or("", |id| id.0.as_str())
    )
}
fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[allow(
    clippy::large_enum_variant,
    reason = "Short-lived serialized metadata envelopes retain a flat public API; boxing only the largest variant would add allocation to each persisted attempt"
)]
pub enum MetadataRecord {
    ManagedRequest {
        request: RequestId,
        context: Context,
        access_id: String,
        customer_id: String,
        server_request_id: Option<String>,
        usage: Usage,
        receipt_revision: u64,
        terminal: bool,
    },
    Installation {
        process_generation: u32,
    },
    ProviderReference {
        reference: CredentialRef,
    },
    Catalog {
        entries: Vec<CatalogEntry>,
    },
    ContinuationLink {
        source: Context,
        destination: Context,
    },
    ForkCleanup {
        source: Context,
        destination: Context,
        cleanup: ForkCleanup,
    },
    RouteBinding {
        context: Context,
        destination: Destination,
        native_model: Option<String>,
        #[serde(default)]
        provider_id: Option<String>,
        #[serde(default)]
        developer_credential_ref: Option<CredentialRef>,
    },
    RouteEvent {
        context: Context,
        route: Route,
    },
    Attempt {
        request: RequestId,
        attempt: AttemptId,
        context: Context,
        turn: Option<TurnId>,
        model: Option<ModelId>,
        route: Route,
        route_revision: u32,
        policy: Option<PolicyId>,
        rates: Option<Rates>,
        lifecycle: String,
        upstream: Option<UpstreamRequestId>,
        counters: Option<Usage>,
    },
    ChargeCache {
        charge: ChargeId,
        usage: Usage,
    },
    Ownership {
        reference: String,
        stage: RecoveryStage,
    },
    ByokConnectionStatus {
        provider_id: String,
        config_hash: String,
        credential_current: bool,
        test: ByokConnectionTest,
    },
    ByokModelConnectionStatus {
        provider_id: String,
        model_id: String,
        config_hash: String,
        test: ByokModelTest,
    },
    ByokProfile {
        profile: String,
        revision: u32,
        config_hash: String,
    },
    ByokProvider {
        provider_id: String,
        protocol: String,
        config_hash: String,
        enabled: bool,
    },
    ByokModel {
        provider_id: String,
        model_id: String,
        catalog_revision: String,
        validation_state: String,
        price_snapshot: Option<Rates>,
    },
    ByokCredential {
        provider_id: String,
        credential_ref: CredentialRef,
        status: String,
    },
    ByokConfigJournal {
        journal_id: String,
        preimage_hash: String,
        written_fields: Vec<String>,
        current_hash: String,
        restore_state: String,
    },
    ByokValidation {
        provider_id: String,
        model_id: Option<String>,
        state: String,
        safe_error: Option<String>,
        checked_at: i64,
    },
    ByokThreadBinding {
        context: Context,
        provider_id: String,
        model_id: String,
        protocol: String,
        config_revision: u32,
        credential_ref: CredentialRef,
    },
    ByokAttempt {
        request: RequestId,
        attempt: AttemptId,
        provider_id: String,
        model_id: String,
        protocol: String,
        lifecycle: String,
        usage: Option<Usage>,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryStage {
    Prepared,
    Draining,
    Disposing,
    Restoring,
    Verifying,
    Completed,
}
pub const TEMPORARY_CONTENT_MAX_SECONDS: u32 = 24 * 3600;
pub const ABANDONED_SUMMARY_MAX_SECONDS: u32 = 24 * 3600;
pub struct Store {
    db: Connection,
    _writer: fs::File,
}
impl Store {
    pub fn open(path: &Path) -> Result<Self, SafeError> {
        if !path
            .file_name()
            .is_some_and(|name| name == "bridge.db" || name == "bridge.sqlite3")
        {
            return Err(error(ErrorCode::InvalidRequest));
        }
        let parent = path
            .parent()
            .ok_or_else(|| error(ErrorCode::InvalidRequest))?;
        securefs::protected_dir(parent).map_err(storage_error)?;
        let writer_path = path.with_extension("writer-lock");
        let writer = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&writer_path)
            .map_err(storage_error)?;
        securefs::protect(&writer_path).map_err(storage_error)?;
        writer
            .try_lock_exclusive()
            .map_err(|_| error(ErrorCode::TurnBusy))?;
        let db = Connection::open(path).map_err(storage_error)?;
        securefs::protect(path).map_err(storage_error)?;
        db.busy_timeout(Duration::from_secs(2))
            .map_err(storage_error)?;
        let integrity: String = db
            .query_row("PRAGMA quick_check", [], |r| r.get(0))
            .map_err(storage_error)?;
        if integrity != "ok" {
            return Err(error(ErrorCode::ConfigConflict));
        }
        let version: u32 = db
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(storage_error)?;
        if version > 5 {
            return Err(error(ErrorCode::UnsupportedBuild));
        }
        if version == 0 {
            // Existing legacy SQLite stores get a consistent backup before schema changes.
            let count: u32 = db
                .query_row(
                    "SELECT count(*) FROM sqlite_master WHERE type='table'",
                    [],
                    |r| r.get(0),
                )
                .map_err(storage_error)?;
            if count > 0 {
                let backup_path = path.with_extension(format!("migration-{}.backup", now()));
                securefs::create_protected(&backup_path, b"").map_err(storage_error)?;
                db.backup(rusqlite::MAIN_DB, &backup_path, None::<fn(Progress)>)
                    .map_err(storage_error)?;
            }
            db.execute_batch("BEGIN IMMEDIATE;
              CREATE TABLE IF NOT EXISTS operations(id TEXT PRIMARY KEY, fingerprint TEXT NOT NULL, request TEXT NOT NULL, result TEXT NOT NULL, state TEXT NOT NULL, updated INTEGER NOT NULL);
              CREATE TABLE IF NOT EXISTS bindings(identity TEXT PRIMARY KEY, revision INTEGER NOT NULL, generation INTEGER NOT NULL, snapshot TEXT NOT NULL);
              CREATE TABLE IF NOT EXISTS metadata(kind TEXT NOT NULL, id TEXT NOT NULL, value TEXT NOT NULL, updated INTEGER NOT NULL, PRIMARY KEY(kind,id));
              CREATE TABLE IF NOT EXISTS usage(id TEXT PRIMARY KEY, identity TEXT NOT NULL, value TEXT NOT NULL, updated INTEGER NOT NULL);
              CREATE TABLE IF NOT EXISTS daily_usage(day INTEGER NOT NULL, id TEXT NOT NULL, identity TEXT NOT NULL, value TEXT NOT NULL, UNIQUE(id), PRIMARY KEY(day,id));
              CREATE TABLE IF NOT EXISTS diagnostics(id INTEGER PRIMARY KEY, event TEXT NOT NULL, code TEXT NOT NULL, updated INTEGER NOT NULL);
              PRAGMA user_version=1; COMMIT;").map_err(storage_error)?;
        }
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;")
            .map_err(storage_error)?;
        for suffix in ["-wal", "-shm"] {
            let mut name = path.as_os_str().to_owned();
            name.push(suffix);
            let sidecar = std::path::PathBuf::from(name);
            if sidecar.exists() {
                securefs::protect(&sidecar).map_err(storage_error)?;
            }
        }
        if version < 2 {
            let backup_path = path.with_extension(format!("migration-2-{}.backup", now()));
            securefs::create_protected(&backup_path, b"").map_err(storage_error)?;
            db.backup(rusqlite::MAIN_DB, &backup_path, None::<fn(Progress)>)
                .map_err(storage_error)?;
            db.execute_batch("BEGIN IMMEDIATE;
                CREATE TABLE IF NOT EXISTS developer_expenses(id TEXT PRIMARY KEY, identity TEXT NOT NULL, usage TEXT NOT NULL, cost TEXT NOT NULL);
                CREATE TABLE IF NOT EXISTS developer_wallet(id INTEGER PRIMARY KEY CHECK(id=1), balance TEXT NOT NULL);
                INSERT OR IGNORE INTO developer_wallet VALUES(1,'5.00');
                PRAGMA user_version=2; COMMIT;").map_err(storage_error)?;
        }
        if version < 3 {
            let backup_path = path.with_extension(format!("migration-3-{}.backup", now()));
            securefs::create_protected(&backup_path, b"").map_err(storage_error)?;
            db.backup(rusqlite::MAIN_DB, &backup_path, None::<fn(Progress)>)
                .map_err(storage_error)?;
            // Lifetime counters and fork attribution survive detail retention.
            // Only numeric usage, costs and opaque identities are retained here.
            db.execute_batch("BEGIN IMMEDIATE;
                CREATE TABLE token_ledger(id TEXT PRIMARY KEY, identity TEXT NOT NULL, value TEXT NOT NULL);
                CREATE TABLE inherited_usage(identity TEXT NOT NULL, request_id TEXT NOT NULL, PRIMARY KEY(identity,request_id));
                INSERT OR IGNORE INTO token_ledger SELECT id,identity,usage FROM developer_expenses;
                INSERT OR IGNORE INTO token_ledger SELECT id,identity,value FROM usage;
                PRAGMA user_version=3; COMMIT;").map_err(storage_error)?;
        }
        if version < 4 {
            let backup_path = path.with_extension(format!("migration-4-{}.backup", now()));
            securefs::create_protected(&backup_path, b"").map_err(storage_error)?;
            db.backup(rusqlite::MAIN_DB, &backup_path, None::<fn(Progress)>)
                .map_err(storage_error)?;
            db.execute_batch("BEGIN IMMEDIATE;
                CREATE TABLE IF NOT EXISTS byok_profile(id INTEGER PRIMARY KEY CHECK(id=1), value TEXT NOT NULL, revision INTEGER NOT NULL, updated INTEGER NOT NULL);
                CREATE TABLE IF NOT EXISTS byok_provider(id TEXT PRIMARY KEY, value TEXT NOT NULL, config_hash TEXT NOT NULL, enabled INTEGER NOT NULL, updated INTEGER NOT NULL);
                CREATE TABLE IF NOT EXISTS byok_model(provider_id TEXT NOT NULL, model_id TEXT NOT NULL, value TEXT NOT NULL, validation_state TEXT NOT NULL, updated INTEGER NOT NULL, PRIMARY KEY(provider_id,model_id));
                CREATE TABLE IF NOT EXISTS byok_credential(provider_id TEXT PRIMARY KEY, credential_ref TEXT NOT NULL, status TEXT NOT NULL, updated INTEGER NOT NULL);
                CREATE TABLE IF NOT EXISTS byok_config_journal(id TEXT PRIMARY KEY, preimage_hash TEXT NOT NULL, written_fields TEXT NOT NULL, current_hash TEXT NOT NULL, restore_state TEXT NOT NULL, updated INTEGER NOT NULL);
                CREATE TABLE IF NOT EXISTS byok_validation(id TEXT PRIMARY KEY, provider_id TEXT NOT NULL, model_id TEXT, state TEXT NOT NULL, safe_error TEXT, checked_at INTEGER NOT NULL);
                CREATE TABLE IF NOT EXISTS byok_thread_binding(identity TEXT PRIMARY KEY, value TEXT NOT NULL, revision INTEGER NOT NULL, generation INTEGER NOT NULL, updated INTEGER NOT NULL);
                CREATE TABLE IF NOT EXISTS byok_attempt(id TEXT PRIMARY KEY, request TEXT NOT NULL, provider_id TEXT NOT NULL, model_id TEXT NOT NULL, protocol TEXT NOT NULL, lifecycle TEXT NOT NULL, usage TEXT, updated INTEGER NOT NULL);
                PRAGMA user_version=4; COMMIT;").map_err(storage_error)?;
        }
        if version < 5 {
            db.execute_batch("BEGIN IMMEDIATE;
                CREATE TABLE provider_continuation(identity TEXT NOT NULL, origin TEXT NOT NULL, item_id TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY(identity,origin,item_id));
                PRAGMA user_version=5; COMMIT;").map_err(storage_error)?;
        }
        // Older hosted snapshots accidentally cached support bodies. Remove only
        // that projection, preserving operations, money evidence and other fields.
        db.execute_batch("BEGIN IMMEDIATE;
            UPDATE bindings SET snapshot=json_remove(snapshot,'$.hosted_support')
              WHERE json_valid(snapshot) AND json_type(snapshot,'$.hosted_support') IS NOT NULL;
            UPDATE operations SET result=json_remove(result,'$.snapshot.hosted_support')
              WHERE json_valid(result) AND json_type(result,'$.snapshot.hosted_support') IS NOT NULL;
            COMMIT;").map_err(storage_error)?;
        // Repair an interrupted or older v2 initialization without resetting
        // an existing local balance. The UI should never lose the developer
        // wallet merely because its row was absent after a partial migration.
        db.execute(
            "INSERT OR IGNORE INTO developer_wallet(id,balance) VALUES(1,'5.00')",
            [],
        )
        .map_err(storage_error)?;
        Ok(Self {
            db,
            _writer: writer,
        })
    }
    /// Explicit corruption recovery preserves independent journals/backups.
    pub fn isolate_corrupt(path: &Path) -> Result<std::path::PathBuf, SafeError> {
        if !path
            .file_name()
            .is_some_and(|name| name == "bridge.db" || name == "bridge.sqlite3")
        {
            return Err(error(ErrorCode::InvalidRequest));
        }
        let writer = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path.with_extension("writer-lock"))
            .map_err(storage_error)?;
        writer
            .try_lock_exclusive()
            .map_err(|_| error(ErrorCode::TurnBusy))?;
        let healthy = Connection::open(path)
            .and_then(|db| db.query_row("PRAGMA quick_check", [], |row| row.get::<_, String>(0)))
            .is_ok_and(|value| value == "ok");
        if healthy {
            return Err(error(ErrorCode::ConfigConflict));
        }
        let isolated = path.with_extension(format!(
            "corrupt-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::rename(path, &isolated).map_err(storage_error)?;
        for suffix in ["-wal", "-shm"] {
            let mut source = path.as_os_str().to_owned();
            source.push(suffix);
            let side = std::path::PathBuf::from(source);
            if side.exists() {
                let mut destination = isolated.as_os_str().to_owned();
                destination.push(suffix);
                fs::rename(&side, std::path::PathBuf::from(destination)).map_err(storage_error)?;
            }
        }
        Ok(isolated)
    }
    fn validate_generation(&self, context: &Context) -> Result<(), SafeError> {
        if let Some(value) = self.metadata("installation", &context.installation_id.0)?
            && value["process_generation"]
                .as_u64()
                .is_some_and(|generation| generation != u64::from(context.process_generation))
        {
            return Err(error(ErrorCode::ContextChanged));
        }

        Ok(())
    }
    /// Read original captured intent when reconciling prepared actions; never infer action from preview alone.
    pub fn operation_request(
        &self,
        id: &OperationId,
    ) -> Result<Option<MutationEnvelope>, SafeError> {
        let request: Option<String> = self
            .db
            .query_row(
                "SELECT request FROM operations WHERE id=?1",
                [&id.0],
                |row| row.get(0),
            )
            .optional()
            .map_err(storage_error)?;
        request
            .map(|raw| serde_json::from_str(&raw).map_err(storage_error))
            .transpose()
    }
    /// Generation changes retain accepted intents but invalidate loaded-engine assumptions.
    pub fn mark_restarted(
        &mut self,
        installation: &InstallationId,
        generation: u32,
    ) -> Result<(), SafeError> {
        self.put_metadata(
            "installation",
            &installation.0,
            &serde_json::json!({"process_generation": generation}),
        )
    }
    /// Local developer estimates only. This wallet never grants hosted entitlements.
    pub fn developer_balance(&self) -> Result<Balance, SafeError> {
        let decimal: String = self
            .db
            .query_row(
                "SELECT balance FROM developer_wallet WHERE id=1",
                [],
                |row| row.get(0),
            )
            .map_err(storage_error)?;
        Ok(Balance {
            amount: Some(Money {
                decimal,
                currency: "USD".into(),
                scale: 12,
                rounding: Rounding::HalfEven,
            }),
            observed_at: Some(now().to_string()),
            stale: false,
            authority: Authority::DirectEstimate,
        })
    }
    /// Cost insertion and balance change are one transaction. A duplicate final
    /// event cannot debit again; conflicting duplicates fail closed.
    pub fn record_developer_expense(
        &mut self,
        id: &RequestId,
        context: &Context,
        usage: &Usage,
    ) -> Result<(), SafeError> {
        use rust_decimal::Decimal;
        use std::str::FromStr;
        let money = usage
            .cost
            .as_ref()
            .ok_or_else(|| error(ErrorCode::InvalidRequest))?;
        if usage.authority != Authority::DirectEstimate
            || usage.state != CostState::Estimated
            || money.currency != "USD"
            || context.thread_id.is_none()
            || validate_money(money).is_err()
        {
            return Err(error(ErrorCode::InvalidRequest));
        }
        let identity = key(context);
        let encoded = json(usage)?;
        let tx = self.db.transaction().map_err(storage_error)?;
        let existing: Option<(String, String)> = tx
            .query_row(
                "SELECT identity,usage FROM developer_expenses WHERE id=?1",
                [&id.0],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(storage_error)?;
        if let Some(existing) = existing {
            return if existing == (identity, encoded) {
                Ok(())
            } else {
                Err(error(ErrorCode::OperationConflict))
            };
        }
        let balance: String = tx
            .query_row("SELECT balance FROM developer_wallet WHERE id=1", [], |r| {
                r.get(0)
            })
            .map_err(storage_error)?;
        let remaining = Decimal::from_str(&balance)
            .map_err(storage_error)?
            .checked_sub(Decimal::from_str(&money.decimal).map_err(storage_error)?)
            .ok_or_else(|| error(ErrorCode::InvalidRequest))?;
        tx.execute(
            "INSERT INTO developer_expenses VALUES(?1,?2,?3,?4)",
            params![id.0, identity, encoded, money.decimal],
        )
        .map_err(storage_error)?;
        tx.execute(
            "UPDATE developer_wallet SET balance=?1 WHERE id=1",
            [remaining.to_string()],
        )
        .map_err(storage_error)?;
        tx.commit().map_err(storage_error)
    }
    pub fn developer_thread_expenses(&self, context: &Context) -> Result<Vec<Usage>, SafeError> {
        let mut statement = self
            .db
            .prepare("SELECT usage FROM developer_expenses WHERE identity=?1")
            .map_err(storage_error)?;
        let rows = statement
            .query_map([key(context)], |r| r.get::<_, String>(0))
            .map_err(storage_error)?;
        rows.map(|r| serde_json::from_str(&r.map_err(storage_error)?).map_err(storage_error))
            .collect()
    }
    /// Private provider protocol fields, isolated from ordinary metadata, UI,
    /// numerical ledgers and diagnostics. The origin includes an account-key hash.
    pub fn put_provider_continuation(
        &mut self,
        context: &Context,
        origin: &str,
        item_id: &str,
        value: &serde_json::Value,
    ) -> Result<(), SafeError> {
        let serialized = json(value)?;
        if context.thread_id.is_none()
            || origin.len() != 64
            || !origin.bytes().all(|b| b.is_ascii_hexdigit())
            || item_id.is_empty()
            || item_id.len() > 512
            || serialized.len() > 2 * 1024 * 1024
            || !value.as_object().is_some_and(|v| {
                !v.is_empty()
                    && v.keys().all(|k| {
                        matches!(
                            k.as_str(),
                            "encrypted_content" | "encrypted_function_args" | "content"
                        )
                    })
            })
        {
            return Err(error(ErrorCode::InvalidRequest));
        }
        self.db.execute("INSERT INTO provider_continuation VALUES(?1,?2,?3,?4) ON CONFLICT(identity,origin,item_id) DO UPDATE SET value=json_patch(provider_continuation.value,excluded.value)", params![key(context),origin,item_id,serialized]).map_err(storage_error)?;
        Ok(())
    }
    pub fn provider_continuation(
        &self,
        context: &Context,
        origin: &str,
        item_id: &str,
    ) -> Result<Option<serde_json::Value>, SafeError> {
        let value: Option<String> = self.db.query_row("SELECT value FROM provider_continuation WHERE identity=?1 AND origin=?2 AND item_id=?3", params![key(context),origin,item_id], |r| r.get(0)).optional().map_err(storage_error)?;
        value
            .map(|s| serde_json::from_str(&s).map_err(storage_error))
            .transpose()
    }
    /// Freeze inherited attribution at fork time: later source activity must
    /// not change a child's totals, and another fork must not multiply usage.
    pub fn inherit_usage(
        &mut self,
        source: &Context,
        destination: &Context,
    ) -> Result<(), SafeError> {
        if source.thread_id.is_none()
            || destination.thread_id.is_none()
            || source.installation_id != destination.installation_id
            || source.host_id != destination.host_id
            || key(source) == key(destination)
        {
            return Err(error(ErrorCode::InvalidRequest));
        }
        if let Some(existing) = self.metadata("continuation_link", &key(destination))? {
            let record: MetadataRecord = serde_json::from_value(existing).map_err(storage_error)?;
            // Attribution is frozen once, including on reconciliation/retry.
            return match record {
                MetadataRecord::ContinuationLink {
                    source: recorded, ..
                } if key(&recorded) == key(source) => Ok(()),
                _ => Err(error(ErrorCode::ContextChanged)),
            };
        }
        let tx = self.db.transaction().map_err(storage_error)?;
        tx.execute("INSERT OR IGNORE INTO provider_continuation SELECT ?1,origin,item_id,value FROM provider_continuation WHERE identity=?2",params![key(destination),key(source)]).map_err(storage_error)?;
        tx.execute("INSERT OR IGNORE INTO inherited_usage SELECT ?1,id FROM token_ledger WHERE identity=?2",params![key(destination),key(source)]).map_err(storage_error)?;
        tx.execute("INSERT OR IGNORE INTO inherited_usage SELECT ?1,request_id FROM inherited_usage WHERE identity=?2",params![key(destination),key(source)]).map_err(storage_error)?;
        let record = MetadataRecord::ContinuationLink {
            source: source.clone(),
            destination: destination.clone(),
        };
        tx.execute(
            "INSERT OR IGNORE INTO metadata VALUES('continuation_link',?1,?2,?3)",
            params![key(destination), json(&record)?, now()],
        )
        .map_err(storage_error)?;
        tx.commit().map_err(storage_error)
    }
    /// Repair a recognized historic BYOK pricing bug, preserving the original
    /// numerical record in the same transaction. Hosted/other-host/running
    /// records are outside this migration.
    pub fn repair_byok_tariffs(
        &mut self,
        context: &Context,
        mut repair: impl FnMut(&Usage, &mut Rates) -> Option<Money>,
    ) -> Result<u32, SafeError> {
        let prefix = format!("{}:{}:", context.installation_id.0, context.host_id.0);
        let candidates = {
            let mut statement = self.db.prepare("SELECT t.id,t.value,m.value FROM token_ledger t JOIN metadata m ON m.id=t.id AND m.kind='attempt' WHERE substr(t.identity,1,length(?1))=?1 AND json_extract(m.value,'$.route')='byok' AND json_extract(m.value,'$.lifecycle') IN ('CompletionObserved','connection_test_success') AND json_extract(t.value,'$.authority')='direct_estimate' AND json_extract(t.value,'$.state') IN ('estimated','unavailable')").map_err(storage_error)?;
            statement
                .query_map([prefix], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })
                .map_err(storage_error)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(storage_error)?
        };
        let tx = self.db.transaction().map_err(storage_error)?;
        let mut repaired = 0;
        for (id, raw_usage, raw_metadata) in candidates {
            let mut usage: Usage = serde_json::from_str(&raw_usage).map_err(storage_error)?;
            let mut metadata: MetadataRecord =
                serde_json::from_str(&raw_metadata).map_err(storage_error)?;
            let MetadataRecord::Attempt {
                rates: Some(rates),
                counters,
                ..
            } = &mut metadata
            else {
                continue;
            };
            let Some(cost) = repair(&usage, rates) else {
                continue;
            };
            validate_money(&cost).map_err(|_| error(ErrorCode::InvalidRequest))?;
            usage.cost = Some(cost);
            usage.state = CostState::Estimated;
            *counters = Some(usage.clone());
            let before = serde_json::json!({"version":1,"usage":serde_json::from_str::<serde_json::Value>(&raw_usage).map_err(storage_error)?,"attempt":serde_json::from_str::<serde_json::Value>(&raw_metadata).map_err(storage_error)?});
            tx.execute(
                "INSERT OR IGNORE INTO metadata VALUES('byok_tariff_repair_v1',?1,?2,?3)",
                params![id, json(&before)?, now()],
            )
            .map_err(storage_error)?;
            tx.execute(
                "UPDATE token_ledger SET value=?1 WHERE id=?2",
                params![json(&usage)?, id],
            )
            .map_err(storage_error)?;
            tx.execute(
                "UPDATE metadata SET value=?1,updated=?2 WHERE kind='attempt' AND id=?3",
                params![json(&metadata)?, now(), id],
            )
            .map_err(storage_error)?;
            repaired += 1;
        }
        tx.commit().map_err(storage_error)?;
        Ok(repaired)
    }
    /// Upgrade unavailable local BYOK estimates only. Hosted receipts, known
    /// amounts, failed/running requests and other hosts are never repriced.
    pub fn reconcile_byok_estimates(
        &mut self,
        context: &Context,
        mut estimate: impl FnMut(&Usage, &Rates) -> Option<Money>,
    ) -> Result<u32, SafeError> {
        let prefix = format!("{}:{}:", context.installation_id.0, context.host_id.0);
        let candidates = {
            let mut statement = self.db.prepare("SELECT t.id,t.identity,t.value,m.value FROM token_ledger t JOIN metadata m ON m.id=t.id AND m.kind='attempt' WHERE substr(t.identity,1,length(?1))=?1 AND json_extract(m.value,'$.route')='byok' AND json_extract(m.value,'$.lifecycle') IN ('CompletionObserved','connection_test_success') AND json_extract(t.value,'$.authority')='direct_estimate' AND json_extract(t.value,'$.state')='unavailable' AND json_extract(t.value,'$.cost') IS NULL").map_err(storage_error)?;
            statement
                .query_map([prefix], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })
                .map_err(storage_error)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(storage_error)?
        };
        let tx = self.db.transaction().map_err(storage_error)?;
        let mut repaired = 0u32;
        for (id, identity, raw_usage, raw_metadata) in candidates {
            let mut usage: Usage = serde_json::from_str(&raw_usage).map_err(storage_error)?;
            let mut metadata: MetadataRecord =
                serde_json::from_str(&raw_metadata).map_err(storage_error)?;
            let MetadataRecord::Attempt {
                rates: Some(rates),
                counters,
                ..
            } = &mut metadata
            else {
                continue;
            };
            let Some(cost) = estimate(&usage, rates) else {
                continue;
            };
            validate_money(&cost).map_err(|_| error(ErrorCode::InvalidRequest))?;
            usage.cost = Some(cost);
            usage.state = CostState::Estimated;
            *counters = Some(usage.clone());
            tx.execute(
                "UPDATE token_ledger SET value=?1 WHERE id=?2 AND identity=?3",
                params![json(&usage)?, id, identity],
            )
            .map_err(storage_error)?;
            tx.execute(
                "UPDATE metadata SET value=?1,updated=?2 WHERE kind='attempt' AND id=?3",
                params![json(&metadata)?, now(), id],
            )
            .map_err(storage_error)?;
            repaired = repaired.saturating_add(1);
        }
        tx.commit().map_err(storage_error)?;
        Ok(repaired)
    }
    pub fn usage_totals(&self, context: &Context) -> Result<(Usage, UsageMetrics), SafeError> {
        use rust_decimal::Decimal;
        use std::str::FromStr;
        let mut statement=self.db.prepare("SELECT t.value FROM token_ledger t WHERE (t.identity=?1 OR t.id IN (SELECT request_id FROM inherited_usage WHERE identity=?1)) AND NOT EXISTS (SELECT 1 FROM metadata m WHERE m.id=t.id AND m.kind='attempt' AND json_extract(m.value,'$.lifecycle')='connection_test_success')").map_err(storage_error)?;
        let rows = statement
            .query_map([key(context)], |r| r.get::<_, String>(0))
            .map_err(storage_error)?;
        let mut tokens = Some(0u64);
        let mut cost = Some(Decimal::ZERO);
        let mut chat_known_tokens = Some(0u64);
        let mut chat_known_cost = Some(Decimal::ZERO);
        let mut chat_known_cost_records = 0u32;
        let mut chat_known_cost_scale = 0u8;
        let mut chat_unknown_requests = 0u32;
        let mut chat_unknown_cost_requests = 0u32;
        let mut records = 0u32;
        let mut authoritative = true;
        let mut final_costs = true;
        let mut pending_costs = false;
        for row in rows {
            let usage: Usage =
                serde_json::from_str(&row.map_err(storage_error)?).map_err(storage_error)?;
            records = records.saturating_add(1);
            authoritative &= usage.authority == Authority::ServerAuthoritative;
            final_costs &= matches!(usage.state, CostState::Settled | CostState::Reversed);
            pending_costs |= usage.state == CostState::Pending;
            chat_known_tokens = chat_known_tokens.and_then(|sum| {
                sum.checked_add(
                    u64::from(usage.input_tokens.unwrap_or(0))
                        + u64::from(usage.output_tokens.unwrap_or(0)),
                )
            });
            if usage.input_tokens.is_none() || usage.output_tokens.is_none() {
                chat_unknown_requests = chat_unknown_requests.saturating_add(1);
            }
            let recorded_cost = usage.cost.as_ref().and_then(|money| {
                (money.currency == "USD")
                    .then(|| Decimal::from_str(&money.decimal).ok())
                    .flatten()
            });
            if let Some(value) = recorded_cost {
                chat_known_cost_records = chat_known_cost_records.saturating_add(1);
                chat_known_cost_scale =
                    chat_known_cost_scale.max(usage.cost.as_ref().map_or(0, |money| money.scale));
                chat_known_cost = chat_known_cost.and_then(|sum| sum.checked_add(value));
            } else {
                chat_unknown_cost_requests = chat_unknown_cost_requests.saturating_add(1);
            }
            tokens = tokens
                .zip(usage.input_tokens.zip(usage.output_tokens))
                .and_then(|(sum, (input, output))| {
                    sum.checked_add(u64::from(input) + u64::from(output))
                });
            cost = cost.zip(usage.cost).and_then(|(sum, m)| {
                if m.currency != "USD" {
                    return None;
                }
                Decimal::from_str(&m.decimal)
                    .ok()
                    .and_then(|value| sum.checked_add(value))
            });
        }
        let mut lifetime = Some(0u64);
        let mut known_tokens = Some(0u64);
        let mut unknown_requests = 0u32;
        let mut statement = self
            .db
            .prepare("SELECT value FROM token_ledger WHERE substr(identity,1,length(?1))=?1")
            .map_err(storage_error)?;
        let prefix = format!("{}:{}:", context.installation_id.0, context.host_id.0);
        for row in statement
            .query_map([prefix], |r| r.get::<_, String>(0))
            .map_err(storage_error)?
        {
            let usage: Usage =
                serde_json::from_str(&row.map_err(storage_error)?).map_err(storage_error)?;
            known_tokens = known_tokens.and_then(|sum| {
                sum.checked_add(
                    u64::from(usage.input_tokens.unwrap_or(0))
                        + u64::from(usage.output_tokens.unwrap_or(0)),
                )
            });
            if usage.input_tokens.is_none() || usage.output_tokens.is_none() {
                unknown_requests = unknown_requests.saturating_add(1);
            }
            lifetime = lifetime
                .zip(usage.input_tokens.zip(usage.output_tokens))
                .and_then(|(sum, (i, o))| sum.checked_add(u64::from(i) + u64::from(o)));
        }
        // Attempt metadata owns route attribution. Inherited usage never creates a second charge.
        let mut byok_total = Some(Decimal::ZERO);
        let mut byok_known_cost_records = 0u32;
        let mut byok_unknown = 0u32;
        let mut byok_statement = self.db.prepare("SELECT t.value FROM token_ledger t JOIN metadata m ON m.id=t.id AND m.kind='attempt' WHERE substr(t.identity,1,length(?1))=?1 AND json_extract(m.value,'$.route')='byok'").map_err(storage_error)?;
        let prefix = format!("{}:{}:", context.installation_id.0, context.host_id.0);
        for row in byok_statement
            .query_map([prefix], |r| r.get::<_, String>(0))
            .map_err(storage_error)?
        {
            let usage: Usage =
                serde_json::from_str(&row.map_err(storage_error)?).map_err(storage_error)?;
            let amount = usage
                .cost
                .as_ref()
                .filter(|m| m.currency == "USD")
                .and_then(|m| Decimal::from_str(&m.decimal).ok());
            if let Some(amount) = amount {
                byok_known_cost_records = byok_known_cost_records.saturating_add(1);
                byok_total = byok_total.and_then(|sum| sum.checked_add(amount));
            } else {
                byok_unknown = byok_unknown.saturating_add(1);
            }
        }
        let byok_total_spent = byok_total
            .filter(|_| byok_known_cost_records > 0)
            .map(|amount| Money {
                decimal: amount.to_string(),
                currency: "USD".into(),
                scale: amount.scale() as u8,
                rounding: Rounding::HalfEven,
            });
        let inherited = self.metadata("continuation_link", &key(context))?.is_some();
        Ok((
            Usage {
                byok_details: None,
                input_tokens: None,
                cached_input_tokens: None,
                output_tokens: None,
                reasoning_tokens: None,
                state: if authoritative && records > 0 && final_costs && cost.is_some() {
                    CostState::Settled
                } else if pending_costs {
                    CostState::Pending
                } else if cost.is_some() {
                    CostState::Estimated
                } else {
                    CostState::Unavailable
                },
                authority: if authoritative && records > 0 {
                    Authority::ServerAuthoritative
                } else {
                    Authority::DirectEstimate
                },
                cost: cost.map(|c| Money {
                    decimal: c.to_string(),
                    currency: "USD".into(),
                    scale: c.scale() as u8,
                    rounding: Rounding::HalfEven,
                }),
            },
            UsageMetrics {
                byok_total_spent,
                byok_unknown_cost_requests: Some(byok_unknown),
                chat_known_tokens,
                chat_unknown_requests: Some(chat_unknown_requests),
                chat_known_cost: chat_known_cost
                    .filter(|_| records == 0 || chat_known_cost_records > 0)
                    .map(|value| Money {
                        decimal: value.to_string(),
                        currency: "USD".into(),
                        scale: chat_known_cost_scale,
                        rounding: Rounding::HalfEven,
                    }),
                chat_unknown_cost_requests: Some(chat_unknown_cost_requests),
                lifetime_known_tokens: known_tokens,
                lifetime_unknown_requests: Some(unknown_requests),
                lifetime_tokens: lifetime,
                chat_tokens: tokens,
                inherited,
            },
        ))
    }
    pub fn put_record(&mut self, id: &str, record: &MetadataRecord) -> Result<(), SafeError> {
        let value = serde_json::to_value(record).map_err(storage_error)?;
        let kind = value["kind"]
            .as_str()
            .ok_or_else(|| error(ErrorCode::InvalidRequest))?;
        self.put_metadata(kind, id, &value)
    }
    /// Atomically commit one provider's aggregate and individual test attestations.
    pub fn put_byok_tests(
        &mut self,
        records: &[(String, MetadataRecord)],
    ) -> Result<(), SafeError> {
        let mut values = Vec::with_capacity(records.len());
        for (id, record) in records {
            if !matches!(
                record,
                MetadataRecord::ByokConnectionStatus { .. }
                    | MetadataRecord::ByokModelConnectionStatus { .. }
            ) || id.len() > 128
            {
                return Err(error(ErrorCode::InvalidRequest));
            }
            let value = serde_json::to_value(record).map_err(storage_error)?;
            let serialized = json(&value)?;
            if serialized.len() > 65536 || forbidden_keys(&value) {
                return Err(error(ErrorCode::InvalidRequest));
            }
            values.push((id, value["kind"].as_str().unwrap().to_owned(), serialized));
        }
        let tx = self.db.transaction().map_err(storage_error)?;
        for (id, kind, value) in values {
            tx.execute("INSERT INTO metadata VALUES(?1,?2,?3,?4) ON CONFLICT(kind,id) DO UPDATE SET value=excluded.value,updated=excluded.updated", params![kind,id,value,now()]).map_err(storage_error)?;
        }
        tx.commit().map_err(storage_error)?;
        Ok(())
    }
    /// Persist an authenticated declarative capability plan without storing
    /// executable renderer code or user/conversation content. The caller must
    /// verify the signature before saving; load is still treated as untrusted
    /// input and must be re-verified before use.
    pub fn put_capability_plan(
        &mut self,
        runtime_fingerprint: &str,
        plan_id: &str,
        payload_digest: &str,
        signature: &str,
        plan: &serde_json::Value,
    ) -> Result<(), SafeError> {
        if runtime_fingerprint.is_empty()
            || runtime_fingerprint.len() > 128
            || plan_id.is_empty()
            || plan_id.len() > 128
            || payload_digest.is_empty()
            || payload_digest.len() > 256
            || signature.is_empty()
            || signature.len() > 4096
        {
            return Err(error(ErrorCode::InvalidRequest));
        }
        let value = serde_json::json!({
            "plan_id": plan_id,
            "runtime_fingerprint": runtime_fingerprint,
            "payload_digest": payload_digest,
            "signature": signature,
            "plan": plan,
        });
        self.put_metadata("capability_plan", runtime_fingerprint, &value)
    }
    pub fn capability_plan(
        &self,
        runtime_fingerprint: &str,
    ) -> Result<Option<serde_json::Value>, SafeError> {
        if runtime_fingerprint.is_empty() || runtime_fingerprint.len() > 128 {
            return Err(error(ErrorCode::InvalidRequest));
        }
        self.metadata("capability_plan", runtime_fingerprint)
    }
    /// Store only a redacted compatibility incident fingerprint. The input is
    /// copied through an allowlist so arbitrary stack traces or user content
    /// cannot enter the protected metadata database.
    pub fn put_compatibility_incident(
        &mut self,
        correlation_id: &str,
        incident: &serde_json::Value,
    ) -> Result<(), SafeError> {
        fn text(value: &serde_json::Value, key: &str, max: usize) -> Result<String, SafeError> {
            let value = value[key]
                .as_str()
                .filter(|value| !value.is_empty() && value.len() <= max)
                .ok_or_else(|| error(ErrorCode::InvalidRequest))?;
            Ok(value.to_owned())
        }
        if correlation_id.is_empty() || correlation_id.len() > 128 {
            return Err(error(ErrorCode::InvalidRequest));
        }
        let value = serde_json::json!({
            "os_arch": text(incident, "os_arch", 64)?,
            "desktop_identity": text(incident, "desktop_identity", 256)?,
            "bridge_version": text(incident, "bridge_version", 64)?,
            "runtime_fingerprint": text(incident, "runtime_fingerprint", 256)?,
            "renderer_generation": text(incident, "renderer_generation", 256)?,
            "capability_stage": text(incident, "capability_stage", 64)?,
            "error_class": text(incident, "error_class", 128)?,
            "resource_count": incident["resource_count"].as_u64().unwrap_or(0).min(1_000_000),
            "observed_at": incident["observed_at"].as_i64().unwrap_or_else(now),
            "correlation_id": correlation_id,
        });
        self.put_metadata("compatibility_incident", correlation_id, &value)
    }
    pub fn compatibility_incident(
        &self,
        correlation_id: &str,
    ) -> Result<Option<serde_json::Value>, SafeError> {
        if correlation_id.is_empty() || correlation_id.len() > 128 {
            return Err(error(ErrorCode::InvalidRequest));
        }
        self.metadata("compatibility_incident", correlation_id)
    }
    /// Metadata is typed by caller; payload is checked against an allowlist to exclude secrets/content.
    fn put_metadata(
        &mut self,
        kind: &str,
        id: &str,
        value: &serde_json::Value,
    ) -> Result<(), SafeError> {
        if ![
            "installation",
            "byok_connection_status",
            "provider_reference",
            "catalog",
            "continuation_link",
            "route_event",
            "route_binding",
            "fork_cleanup",
            "fork_creation",
            "thread_switch",
            "thread_switch_lookup",
            "attempt",
            "managed_request",
            "charge_cache",
            "ownership",
            "capability_plan",
            "byok_model_connection_status",
            "compatibility_incident",
            "checkout_journal",
        ]
        .contains(&kind)
            || id.len() > 128
        {
            return Err(error(ErrorCode::InvalidRequest));
        }
        let serialized = json(value)?;
        if serialized.len() > 65536 || forbidden_keys(value) {
            return Err(error(ErrorCode::InvalidRequest));
        }
        self.db.execute("INSERT INTO metadata VALUES(?1,?2,?3,?4) ON CONFLICT(kind,id) DO UPDATE SET value=excluded.value,updated=excluded.updated", params![kind,id,serialized,now()]).map_err(storage_error)?;
        Ok(())
    }
    /// Bridge-owned metadata-only creation journal. Never stores transcript/draft content.
    pub fn put_fork_creation(
        &mut self,
        id: &OperationId,
        value: &serde_json::Value,
    ) -> Result<(), SafeError> {
        self.put_metadata("fork_creation", &id.0, value)
    }
    pub fn put_thread_switch(
        &mut self,
        id: &OperationId,
        value: &serde_json::Value,
    ) -> Result<(), SafeError> {
        self.put_metadata("thread_switch", &id.0, value)
    }
    pub fn put_thread_switch_lookup(
        &mut self,
        id: &OperationId,
        original: &OperationId,
    ) -> Result<(), SafeError> {
        self.put_metadata("thread_switch_lookup", &id.0, &serde_json::json!(original))
    }
    pub fn metadata(&self, kind: &str, id: &str) -> Result<Option<serde_json::Value>, SafeError> {
        let value: Option<String> = self
            .db
            .query_row(
                "SELECT value FROM metadata WHERE kind=?1 AND id=?2",
                params![kind, id],
                |r| r.get(0),
            )
            .optional()
            .map_err(storage_error)?;
        value
            .map(|s| serde_json::from_str(&s).map_err(storage_error))
            .transpose()
    }
    pub fn checkout_journal(&self, id: &str) -> Result<Option<serde_json::Value>, SafeError> {
        self.metadata("checkout_journal", id)
    }
    pub fn put_checkout_journal(
        &mut self,
        id: &str,
        value: &serde_json::Value,
    ) -> Result<(), SafeError> {
        self.put_metadata("checkout_journal", id, value)
    }
    pub fn remove_metadata(&mut self, kind: &str, id: &str) -> Result<(), SafeError> {
        if id.len() > 128
            || !["byok_model_connection_status", "byok_connection_status"].contains(&kind)
        {
            return Err(error(ErrorCode::InvalidRequest));
        }
        self.db
            .execute(
                "DELETE FROM metadata WHERE kind=?1 AND id=?2",
                params![kind, id],
            )
            .map_err(storage_error)?;
        Ok(())
    }
    pub fn pending_managed_requests(
        &self,
        customer_id: &str,
    ) -> Result<Vec<MetadataRecord>, SafeError> {
        self.pending_managed_requests_after(customer_id, None)
    }
    /// Rotate a bounded scan, including requests whose receipt remains unknown.
    pub fn pending_managed_requests_after(
        &self,
        customer_id: &str,
        after: Option<&str>,
    ) -> Result<Vec<MetadataRecord>, SafeError> {
        let mut statement = self.db.prepare("SELECT value FROM metadata WHERE kind='managed_request' AND json_extract(value,'$.customer_id')=?1 AND json_extract(value,'$.terminal')=0 AND json_extract(value,'$.server_request_id') IS NOT NULL ORDER BY CASE WHEN id>?2 THEN 0 ELSE 1 END,id LIMIT 8").map_err(storage_error)?;
        statement
            .query_map(params![customer_id, after.unwrap_or("")], |row| {
                row.get::<_, String>(0)
            })
            .map_err(storage_error)?
            .map(|row| serde_json::from_str(&row.map_err(storage_error)?).map_err(storage_error))
            .collect()
    }
    /// Bridge-owned route metadata only; never queries native conversation databases.
    pub fn saved_routes(&self) -> Result<Vec<MetadataRecord>, SafeError> {
        let mut statement = self
            .db
            .prepare("SELECT value FROM metadata WHERE kind='route_binding'")
            .map_err(storage_error)?;
        statement
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(storage_error)?
            .map(|r| serde_json::from_str(&r.map_err(storage_error)?).map_err(storage_error))
            .collect()
    }
    pub fn reconcile_pending(&self) -> Result<Vec<OperationResult>, SafeError> {
        let mut statement = self.db.prepare("SELECT result FROM operations WHERE state NOT IN ('committed','failed','cancelled')").map_err(storage_error)?;
        statement
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(storage_error)?
            .map(|row| serde_json::from_str(&row.map_err(storage_error)?).map_err(storage_error))
            .collect()
    }
    /// Diagnostics are allowlisted event/code metadata. Free text, content and backups never enter exports.
    pub fn diagnostic(&mut self, event: &str, code: &str, timestamp: i64) -> Result<(), SafeError> {
        if serde_json::from_value::<ErrorCode>(serde_json::Value::String(code.into())).is_err()
            && ![
                "AVAILABLE",
                "UNAVAILABLE",
                "STARTED",
                "COMPLETED",
                "CANCELLED",
            ]
            .contains(&code)
        {
            return Err(error(ErrorCode::InvalidRequest));
        }
        if ![
            "attach",
            "route_attach",
            "route_connection",
            "route_discovery",
            "route_selection",
            "detach",
            "restore",
            "migration",
            "gateway",
            "operation",
            "vault",
        ]
        .contains(&event)
            || !code.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')
            || code.len() > 64
        {
            return Err(error(ErrorCode::InvalidRequest));
        }
        self.db
            .execute(
                "INSERT INTO diagnostics(event,code,updated) VALUES(?1,?2,?3)",
                params![event, code, timestamp],
            )
            .map_err(storage_error)?;
        Ok(())
    }
    pub fn diagnostics_preview(&self) -> Result<serde_json::Value, SafeError> {
        let mut stmt = self
            .db
            .prepare("SELECT event,code,updated FROM diagnostics ORDER BY id DESC LIMIT 200")
            .map_err(storage_error)?;
        let rows = stmt.query_map([], |r| Ok(serde_json::json!({"event":r.get::<_,String>(0)?,"code":r.get::<_,String>(1)?,"timestamp":r.get::<_,i64>(2)?}))).map_err(storage_error)?.collect::<Result<Vec<_>,_>>().map_err(storage_error)?;
        Ok(serde_json::json!({"format":1,"content_included":false,"records":rows}))
    }
    pub fn retain(&mut self, timestamp: i64) -> Result<(), SafeError> {
        let tx = self.db.transaction().map_err(storage_error)?;
        tx.execute(
            "DELETE FROM diagnostics WHERE updated < ?1",
            [timestamp - 14 * 86400],
        )
        .map_err(storage_error)?;
        tx.execute(
            "DELETE FROM usage WHERE updated < ?1",
            [timestamp - 90 * 86400],
        )
        .map_err(storage_error)?;
        tx.execute("DELETE FROM operations WHERE state IN ('committed','failed','cancelled') AND updated < ?1", [timestamp - 90*86400]).map_err(storage_error)?;
        tx.execute(
            "DELETE FROM daily_usage WHERE day < ?1",
            [timestamp / 86400 - 365],
        )
        .map_err(storage_error)?;
        // Ownership and unresolved operations are never blindly expired.
        tx.commit().map_err(storage_error)
    }
}
fn forbidden_keys(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(object) => object.iter().any(|(key, value)| {
            [
                "secret",
                "api_key",
                "access_token",
                "refresh_token",
                "oauth",
                "prompt",
                "response",
                "tool_arguments",
                "content",
                "summary",
                "hosted_support",
            ]
            .contains(&key.to_lowercase().as_str())
                || forbidden_keys(value)
        }),
        serde_json::Value::Array(values) => values.iter().any(forbidden_keys),
        _ => false,
    }
}
impl BindingRepository for Store {
    fn get(&self, context: &Context) -> Result<Option<Snapshot>, SafeError> {
        self.validate_generation(context)?;
        let value: Option<String> = self
            .db
            .query_row(
                "SELECT snapshot FROM bindings WHERE identity=?1",
                [key(context)],
                |r| r.get(0),
            )
            .optional()
            .map_err(storage_error)?;
        value
            .map(|raw| {
                let snapshot: Snapshot = serde_json::from_str(&raw).map_err(storage_error)?;
                if snapshot.context.process_generation != context.process_generation {
                    return Err(error(ErrorCode::ContextChanged));
                }
                Ok(snapshot)
            })
            .transpose()
    }
    fn compare_and_set(
        &mut self,
        context: &Context,
        expected_revision: u32,
        snapshot: &Snapshot,
    ) -> Result<(), SafeError> {
        self.validate_generation(context)?;
        if &snapshot.context != context
            || Some(snapshot.revision) != expected_revision.checked_add(1)
        {
            return Err(error(ErrorCode::ContextChanged));
        }
        let tx = self.db.transaction().map_err(storage_error)?;
        let current: Option<(u32, u32)> = tx
            .query_row(
                "SELECT revision,generation FROM bindings WHERE identity=?1",
                [key(context)],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(storage_error)?;
        match current {
            Some((_, generation)) if generation != context.process_generation => {
                return Err(error(ErrorCode::ContextChanged));
            }
            Some((revision, _)) if revision != expected_revision => {
                return Err(error(ErrorCode::RevisionConflict));
            }
            None if expected_revision != 0 => return Err(error(ErrorCode::RevisionConflict)),
            _ => (),
        }
        tx.execute("INSERT INTO bindings VALUES(?1,?2,?3,?4) ON CONFLICT(identity) DO UPDATE SET revision=excluded.revision,generation=excluded.generation,snapshot=excluded.snapshot", params![key(context),snapshot.revision,context.process_generation,json(snapshot)?]).map_err(storage_error)?;
        tx.commit().map_err(storage_error)
    }
}
impl Store {
    /// Reserve an absent operation ID with a terminal outcome, without
    /// changing the status of an operation that was already admitted.
    pub fn record_unaccepted(
        &mut self,
        lookup: &MutationEnvelope,
        result: &OperationResult,
    ) -> Result<bool, SafeError> {
        self.validate_generation(&lookup.context)?;
        let mut fence = lookup.clone();
        fence.operation_id = result.operation_id.clone();
        let raw = json(&fence)?;
        self.db
            .execute(
                "INSERT INTO operations VALUES(?1,?2,?3,?4,'failed',?5) ON CONFLICT(id) DO NOTHING",
                params![
                    result.operation_id.0,
                    securefs::hash(raw.as_bytes()),
                    raw,
                    json(result)?,
                    now()
                ],
            )
            .map(|inserted| inserted == 1)
            .map_err(storage_error)
    }
}
impl OperationRepository for Store {
    fn request(&self, id: &OperationId) -> Result<Option<MutationEnvelope>, SafeError> {
        self.operation_request(id)
    }
    fn accept(&mut self, request: &MutationEnvelope) -> Result<OperationResult, SafeError> {
        self.validate_generation(&request.context)?;
        let raw = json(request)?;
        let fingerprint = securefs::hash(raw.as_bytes());
        let tx = self.db.transaction().map_err(storage_error)?;
        let prior: Option<(String, String)> = tx
            .query_row(
                "SELECT fingerprint,result FROM operations WHERE id=?1",
                [&request.operation_id.0],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(storage_error)?;
        if let Some((previous, result)) = prior {
            if previous != fingerprint {
                return Err(error(ErrorCode::OperationConflict));
            }
            return serde_json::from_str(&result).map_err(storage_error);
        }
        let result = OperationResult {
            api_version: 1,
            operation_id: request.operation_id.clone(),
            context: request.context.clone(),
            revision: request.expected_revision,
            state: OperationState::Preparing,
            error: None,
            snapshot: None,
            preview: None,
            checkout_id: None,
            payment: None,
        };
        tx.execute(
            "INSERT INTO operations VALUES(?1,?2,?3,?4,'preparing',?5)",
            params![
                request.operation_id.0,
                fingerprint,
                raw,
                json(&result)?,
                now()
            ],
        )
        .map_err(storage_error)?;
        tx.commit().map_err(storage_error)?;
        Ok(result)
    }
    fn get(&self, id: &OperationId) -> Result<Option<OperationResult>, SafeError> {
        let result: Option<String> = self
            .db
            .query_row("SELECT result FROM operations WHERE id=?1", [&id.0], |r| {
                r.get(0)
            })
            .optional()
            .map_err(storage_error)?;
        result
            .map(|s| serde_json::from_str(&s).map_err(storage_error))
            .transpose()
    }
    fn store(&mut self, result: &OperationResult) -> Result<(), SafeError> {
        let current = OperationRepository::get(self, &result.operation_id)?
            .ok_or_else(|| error(ErrorCode::InvalidRequest))?;
        if current.context != result.context || current.revision > result.revision {
            return Err(error(ErrorCode::ContextChanged));
        }
        if matches!(
            current.state,
            OperationState::Committed | OperationState::Failed | OperationState::Cancelled
        ) && &current != result
        {
            return Err(error(ErrorCode::OperationConflict));
        }
        let state = serde_json::to_value(&result.state).map_err(storage_error)?;
        self.db
            .execute(
                "UPDATE operations SET result=?1,state=?2,updated=?3 WHERE id=?4",
                params![json(result)?, state.as_str(), now(), result.operation_id.0],
            )
            .map_err(storage_error)?;
        Ok(())
    }
}
impl RequestMetadataRepository for Store {
    fn record(
        &mut self,
        request: &RequestId,
        context: &Context,
        usage: &Usage,
    ) -> Result<(), SafeError> {
        let tx = self.db.transaction().map_err(storage_error)?;
        let identity: Option<String> = tx
            .query_row(
                "SELECT identity FROM token_ledger WHERE id=?1",
                [&request.0],
                |r| r.get(0),
            )
            .optional()
            .map_err(storage_error)?;
        if identity.is_some_and(|existing| existing != key(context)) {
            return Err(error(ErrorCode::ContextChanged));
        }
        tx.execute("INSERT INTO usage VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET value=excluded.value,updated=excluded.updated",params![request.0,key(context),json(usage)?,now()]).map_err(storage_error)?;
        tx.execute("INSERT INTO token_ledger VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET value=excluded.value",params![request.0,key(context),json(usage)?]).map_err(storage_error)?;
        tx.execute("INSERT INTO daily_usage VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET value=excluded.value",params![now()/86400,request.0,key(context),json(usage)?]).map_err(storage_error)?;
        tx.commit().map_err(storage_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request() -> MutationEnvelope {
        serde_json::from_str(include_str!(
            "../../../packages/bridge-contracts/src/request-fixture.json"
        ))
        .unwrap()
    }
    #[test]
    fn private_continuation_survives_restart_and_fork_without_cross_scope_leak() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("bridge.db");
        let mut store = Store::open(&path).unwrap();
        let source = request().context;
        let mut child = source.clone();
        child.thread_id = Some(ThreadId("child".into()));
        let origin = "a".repeat(64);
        let value = serde_json::json!({"encrypted_content":"private-signature"});
        store
            .put_provider_continuation(&source, &origin, "r", &value)
            .unwrap();
        assert!(
            store
                .provider_continuation(&child, &origin, "r")
                .unwrap()
                .is_none()
        );
        assert!(
            store
                .provider_continuation(&source, &"b".repeat(64), "r")
                .unwrap()
                .is_none()
        );
        store.inherit_usage(&source, &child).unwrap();
        store
            .put_provider_continuation(&source, &origin, "later", &value)
            .unwrap();
        assert!(
            store
                .provider_continuation(&child, &origin, "later")
                .unwrap()
                .is_none()
        );
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.provider_continuation(&child, &origin, "r").unwrap(),
            Some(value)
        );
        assert!(
            store
                .metadata("provider_continuation", "r")
                .unwrap()
                .is_none()
        );
    }
    #[test]
    fn capability_plan_metadata_is_scoped_and_content_free() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("bridge.db");
        let mut store = Store::open(&path).unwrap();
        let plan = serde_json::json!({"required":["find_visible_composer"],"schema":1});
        store
            .put_capability_plan(
                "installation:i:host:h:process:1:target:t:generation:2",
                "plan-1",
                "digest",
                "signature",
                &plan,
            )
            .unwrap();
        let saved = store
            .capability_plan("installation:i:host:h:process:1:target:t:generation:2")
            .unwrap()
            .unwrap();
        assert_eq!(saved["plan_id"], "plan-1");
        assert!(
            store
                .put_capability_plan(
                    "runtime",
                    "plan-2",
                    "digest",
                    "signature",
                    &serde_json::json!({"prompt":"blocked"})
                )
                .is_err()
        );
    }
    fn measured(input: Option<u32>, output: Option<u32>) -> Usage {
        Usage {
            byok_details: None,
            input_tokens: input,
            output_tokens: output,
            cached_input_tokens: Some(40),
            reasoning_tokens: Some(20),
            cost: Some(Money {
                decimal: "0.25".into(),
                currency: "USD".into(),
                scale: 6,
                rounding: Rounding::HalfEven,
            }),
            state: CostState::Estimated,
            authority: Authority::DirectEstimate,
        }
    }
    #[test]
    fn cleanup_intent_survives_reopen_without_conversation_content() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("bridge.db");
        let source = request().context;
        let mut destination = source.clone();
        destination.thread_id = Some(ThreadId("child".into()));
        let mut store = Store::open(&path).unwrap();
        store
            .put_record(
                "cleanup-operation",
                &MetadataRecord::ForkCleanup {
                    source: source.clone(),
                    destination: destination.clone(),
                    cleanup: ForkCleanup::Delete,
                },
            )
            .unwrap();
        drop(store);
        let store = Store::open(&path).unwrap();
        let value = store
            .metadata("fork_cleanup", "cleanup-operation")
            .unwrap()
            .unwrap();
        let MetadataRecord::ForkCleanup {
            source: saved_source,
            destination: saved_child,
            cleanup,
        } = serde_json::from_value(value).unwrap()
        else {
            panic!("wrong metadata");
        };
        assert_eq!(saved_source, source);
        assert_eq!(saved_child, destination);
        assert_eq!(cleanup, ForkCleanup::Delete);
    }
    #[test]
    fn fork_usage_is_frozen_deduplicated_and_survives_retention_and_restart() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("bridge.db");
        let mut store = Store::open(&path).unwrap();
        let source = request().context;
        let mut child = source.clone();
        child.thread_id = Some(ThreadId("native-child".into()));
        let mut grandchild = source.clone();
        grandchild.thread_id = Some(ThreadId("grandchild".into()));
        let first = RequestId("first".into());
        store
            .record(&first, &source, &measured(Some(100), Some(50)))
            .unwrap();
        store
            .record(&first, &source, &measured(Some(100), Some(50)))
            .unwrap();
        store.inherit_usage(&source, &child).unwrap();
        store
            .record(
                &RequestId("later".into()),
                &source,
                &measured(Some(200), Some(100)),
            )
            .unwrap();
        store.inherit_usage(&source, &child).unwrap();
        store
            .record(
                &RequestId("child".into()),
                &child,
                &measured(Some(40), Some(10)),
            )
            .unwrap();
        store.inherit_usage(&child, &grandchild).unwrap();
        let (spend, metrics) = store.usage_totals(&grandchild).unwrap();
        assert_eq!(metrics.chat_tokens, Some(200));
        assert_eq!(metrics.lifetime_tokens, Some(500));
        assert!(metrics.inherited);
        assert_eq!(spend.cost.unwrap().decimal, "0.50");
        store.retain(now() + 400 * 86400).unwrap();
        assert_eq!(
            store
                .record(&first, &child, &measured(Some(1), Some(1)))
                .unwrap_err()
                .code,
            ErrorCode::ContextChanged
        );
        drop(store);
        grandchild.process_generation += 1;
        let reopened = Store::open(&path).unwrap();
        assert_eq!(reopened.usage_totals(&grandchild).unwrap().1, metrics);
        let mut unrelated = source;
        unrelated.thread_id = Some(ThreadId("unrelated".into()));
        assert_eq!(
            reopened.usage_totals(&unrelated).unwrap().1.chat_tokens,
            Some(0)
        );
    }
    #[test]
    fn partial_chat_usage_preserves_recorded_subtotals_and_reconciles_after_restart() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("bridge.db");
        let mut store = Store::open(&path).unwrap();
        let source = request().context;
        let mut child = source.clone();
        child.thread_id = Some(ThreadId("partial-child".into()));
        store
            .record(
                &RequestId("known".into()),
                &source,
                &measured(Some(100), Some(20)),
            )
            .unwrap();
        let mut unknown = measured(None, None);
        unknown.cost = None;
        unknown.state = CostState::Unavailable;
        store
            .record(&RequestId("unknown".into()), &source, &unknown)
            .unwrap();
        store.inherit_usage(&source, &child).unwrap();
        // The child's inherited and own requests share one deduplicated subtotal.
        store
            .record(
                &RequestId("child-known".into()),
                &child,
                &measured(Some(50), Some(10)),
            )
            .unwrap();
        drop(store);
        let mut store = Store::open(&path).unwrap();
        let (usage, metrics) = store.usage_totals(&child).unwrap();
        assert_eq!(usage.cost, None);
        assert_eq!(usage.state, CostState::Unavailable);
        assert_eq!(metrics.chat_tokens, None);
        assert_eq!(metrics.chat_known_tokens, Some(180));
        assert_eq!(metrics.chat_unknown_requests, Some(1));
        assert_eq!(metrics.chat_known_cost.unwrap().decimal, "0.50");
        assert_eq!(metrics.chat_unknown_cost_requests, Some(1));
        assert!(metrics.inherited);
        // Reconciliation replaces the same request; it does not append a charge.
        store
            .record(
                &RequestId("unknown".into()),
                &source,
                &measured(Some(5), Some(5)),
            )
            .unwrap();
        let (usage, metrics) = store.usage_totals(&child).unwrap();
        assert_eq!(usage.cost.unwrap().decimal, "0.75");
        assert_eq!(metrics.chat_tokens, Some(190));
        assert_eq!(metrics.chat_unknown_requests, Some(0));
        assert_eq!(metrics.chat_unknown_cost_requests, Some(0));
        let mut unrelated = source;
        unrelated.thread_id = Some(ThreadId("unrelated-partial".into()));
        let (_, metrics) = store.usage_totals(&unrelated).unwrap();
        assert_eq!(metrics.chat_known_tokens, Some(0));
        assert_eq!(metrics.chat_known_cost.unwrap().decimal, "0");
    }
    #[test]
    fn byok_spend_preserves_known_subtotals_zero_and_reconciliation() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("bridge.db");
        let mut store = Store::open(&path).unwrap();
        let source = request().context;
        let record = |store: &mut Store, id: &str, context: &Context, route, usage: &Usage| {
            let request = RequestId(id.into());
            store
                .put_record(
                    id,
                    &MetadataRecord::Attempt {
                        request: request.clone(),
                        attempt: AttemptId(id.into()),
                        context: context.clone(),
                        turn: None,
                        model: None,
                        route,
                        route_revision: 1,
                        policy: None,
                        rates: None,
                        lifecycle: "CompletionObserved".into(),
                        upstream: None,
                        counters: Some(usage.clone()),
                    },
                )
                .unwrap();
            store.record(&request, context, usage).unwrap();
        };
        assert!(
            store
                .usage_totals(&source)
                .unwrap()
                .1
                .byok_total_spent
                .is_none()
        );
        let mut unknown = measured(None, None);
        unknown.cost = None;
        unknown.state = CostState::Unavailable;
        record(&mut store, "unknown", &source, Route::Byok, &unknown);
        let (usage, metrics) = store.usage_totals(&source).unwrap();
        assert!(usage.cost.is_none());
        assert!(metrics.byok_total_spent.is_none());
        assert!(metrics.chat_known_cost.is_none());
        assert_eq!(metrics.byok_unknown_cost_requests, Some(1));

        let mut zero = measured(Some(0), Some(0));
        zero.cost.as_mut().unwrap().decimal = "0".into();
        record(&mut store, "zero", &source, Route::Byok, &zero);
        let (_, metrics) = store.usage_totals(&source).unwrap();
        assert_eq!(metrics.byok_total_spent.unwrap().decimal, "0");
        assert_eq!(metrics.chat_known_cost.unwrap().decimal, "0");
        assert_eq!(metrics.chat_unknown_cost_requests, Some(1));

        let mut child = source.clone();
        child.thread_id = Some(ThreadId("byok-child".into()));
        store.inherit_usage(&source, &child).unwrap();
        let mut tiny = measured(Some(1), Some(1));
        tiny.cost.as_mut().unwrap().decimal = "0.000001".into();
        record(&mut store, "tiny", &child, Route::Byok, &tiny);
        record(
            &mut store,
            "other-route",
            &source,
            Route::Shtabium,
            &measured(Some(100), Some(20)),
        );
        let mut other_host = source.clone();
        other_host.host_id = HostId("other-host".into());
        record(
            &mut store,
            "other-host",
            &other_host,
            Route::Byok,
            &measured(Some(100), Some(20)),
        );
        drop(store);
        let mut store = Store::open(&path).unwrap();
        let (_, metrics) = store.usage_totals(&child).unwrap();
        assert_eq!(metrics.byok_total_spent.unwrap().decimal, "0.000001");
        assert_eq!(metrics.byok_unknown_cost_requests, Some(1));
        assert_eq!(metrics.chat_known_cost.unwrap().decimal, "0.000001");
        assert_eq!(metrics.chat_unknown_cost_requests, Some(1));

        // Completing the same request replaces its unknown cost, without double charging.
        record(&mut store, "unknown", &source, Route::Byok, &tiny);
        let (usage, metrics) = store.usage_totals(&child).unwrap();
        assert_eq!(metrics.byok_total_spent.unwrap().decimal, "0.000002");
        assert_eq!(metrics.byok_unknown_cost_requests, Some(0));
        assert_eq!(usage.cost.unwrap().decimal, "0.000002");
        assert_eq!(metrics.chat_unknown_cost_requests, Some(0));
        let mut overflow = zero;
        overflow.cost.as_mut().unwrap().decimal = rust_decimal::Decimal::MAX.to_string();
        record(&mut store, "overflow", &child, Route::Byok, &overflow);
        record(&mut store, "overflow-again", &child, Route::Byok, &overflow);
        let (usage, metrics) = store.usage_totals(&child).unwrap();
        assert!(usage.cost.is_none());
        assert!(metrics.chat_known_cost.is_none());
        assert!(metrics.byok_total_spent.is_none());
    }
    #[test]
    fn missing_token_counters_propagate_unknown_without_erasing_confirmed_zero() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(&root.path().join("bridge.db")).unwrap();
        let context = request().context;
        assert_eq!(store.usage_totals(&context).unwrap().1.chat_tokens, Some(0));
        store
            .record(
                &RequestId("zero".into()),
                &context,
                &measured(Some(0), Some(0)),
            )
            .unwrap();
        assert_eq!(store.usage_totals(&context).unwrap().1.chat_tokens, Some(0));
        store
            .record(
                &RequestId("unknown".into()),
                &context,
                &measured(None, Some(10)),
            )
            .unwrap();
        let metrics = store.usage_totals(&context).unwrap().1;
        assert_eq!(metrics.chat_tokens, None);
        assert_eq!(metrics.lifetime_tokens, None);
        assert_eq!(metrics.lifetime_known_tokens, Some(10));
        assert_eq!(metrics.lifetime_unknown_requests, Some(1));
    }
    #[test]
    fn operation_intent_survives_reopen_and_deduplicates() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("bridge.db");
        let request = request();
        {
            let mut store = Store::open(&path).unwrap();
            let result = store.accept(&request).unwrap();
            assert_eq!(result.state, OperationState::Preparing);
            assert_eq!(store.accept(&request).unwrap(), result);
            let mut different = request.clone();
            different.command = Command::ReturnNative;
            assert_eq!(
                store.accept(&different).unwrap_err().code,
                ErrorCode::OperationConflict
            );
            assert!(Store::open(&path).is_err());
        }
        let mut reopened = Store::open(&path).unwrap();
        assert_eq!(reopened.reconcile_pending().unwrap().len(), 1);
        let mut result = OperationRepository::get(&reopened, &request.operation_id)
            .unwrap()
            .unwrap();
        result.state = OperationState::Committed;
        reopened.store(&result).unwrap();
        assert!(reopened.reconcile_pending().unwrap().is_empty());
    }
    #[test]
    fn legacy_support_cache_is_removed_without_changing_operation_evidence() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("bridge.db");
        let store = Store::open(&path).unwrap();
        let snapshot = serde_json::json!({"revision":9,"hosted_support":{"tickets":[{"messages":[{"text":"private-body"}]}]},"balance":{"amount":"20"}});
        let result = serde_json::json!({"operation_id":"retained-operation","state":"indeterminate","snapshot":snapshot});
        store
            .db
            .execute(
                "INSERT INTO bindings VALUES('legacy',9,1,?1)",
                [snapshot.to_string()],
            )
            .unwrap();
        store
            .db
            .execute(
                "INSERT INTO operations VALUES('legacy','fingerprint','{}',?1,'indeterminate',1)",
                [result.to_string()],
            )
            .unwrap();
        drop(store);
        let reopened = Store::open(&path).unwrap();
        let raw: String = reopened
            .db
            .query_row(
                "SELECT snapshot FROM bindings WHERE identity='legacy'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let cleaned: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert!(cleaned.get("hosted_support").is_none());
        assert_eq!(cleaned["balance"]["amount"], "20");
        let raw: String = reopened
            .db
            .query_row("SELECT result FROM operations WHERE id='legacy'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(!raw.contains("private-body"));
        let cleaned: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(cleaned["operation_id"], "retained-operation");
        assert_eq!(cleaned["state"], "indeterminate");
    }
    #[test]
    fn retention_preserves_unresolved_and_excludes_content() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(&root.path().join("bridge.db")).unwrap();
        let request = request();
        store.accept(&request).unwrap();
        store.diagnostic("vault", "UNAVAILABLE", 0).unwrap();
        store
            .diagnostic("operation", "CONTEXT_CHANGED", 100 * 86400)
            .unwrap();
        assert!(store.diagnostic("prompt", "SECRET", 0).is_err());
        assert!(
            store
                .put_metadata(
                    "provider_reference",
                    "key",
                    &serde_json::json!({"api_key":"synthetic-secret"})
                )
                .is_err()
        );
        store
            .put_metadata(
                "ownership",
                "operation",
                &serde_json::json!({"reference":"protected-journal"}),
            )
            .unwrap();
        store.retain(100 * 86400).unwrap();
        assert_eq!(store.reconcile_pending().unwrap().len(), 1);
        assert!(store.metadata("ownership", "operation").unwrap().is_some());
        let exported = store.diagnostics_preview().unwrap().to_string();
        assert!(!exported.contains("synthetic-secret"));
        assert!(!exported.contains("UNAVAILABLE"));
        assert!(exported.contains("CONTEXT_CHANGED"));
    }
    #[test]
    fn migration_backs_up_existing_sqlite_and_unknown_versions_fail_closed() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("bridge.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE legacy(reference TEXT);")
            .unwrap();
        drop(db);
        drop(Store::open(&path).unwrap());
        assert!(fs::read_dir(root.path()).unwrap().any(|entry| {
            entry
                .unwrap()
                .path()
                .extension()
                .is_some_and(|v| v == "backup")
        }));
        let db = Connection::open(&path).unwrap();
        db.pragma_update(None, "user_version", 99).unwrap();
        drop(db);
        assert!(matches!(
            Store::open(&path),
            Err(SafeError {
                code: ErrorCode::UnsupportedBuild,
                ..
            })
        ));
    }
    #[test]
    fn corrupt_store_isolated_and_recovery_journal_retained() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("bridge.db");
        fs::write(&path, b"not sqlite").unwrap();
        fs::write(root.path().join("protected-recovery-journal"), b"fixture").unwrap();
        assert!(Store::open(&path).is_err());
        let quarantine = Store::isolate_corrupt(&path).unwrap();
        assert!(quarantine.exists());
        assert!(root.path().join("protected-recovery-journal").exists());
        assert!(Store::open(&path).is_ok());
    }
    #[test]
    fn binding_revision_and_generation_guard_each_thread() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(&root.path().join("bridge.db")).unwrap();
        let context = request().context;
        let destination = serde_json::json!({"route":"native","model":null,"policy":null});
        let mut snapshot:Snapshot=serde_json::from_value(serde_json::json!({"context":context,"revision":1,"development_mode":true,"capabilities":{"verified_build":false,"same_thread":false,"fork":false,"history":false,"new_chat":false,"draft_insert":false,"quota_anchor":false,"route_marker":false},"boundary":{"active_turn":false,"unresolved_approval":false,"executing_tool":false,"inflight_request":false},"desired":destination,"selected":destination,"engine_acknowledged":false,"observed_route":null,"actual_channel":null,"account":"signed_out","balance":{"amount":null,"observed_at":null,"stale":true,"authority":"development_mock"},"usage":{"input_tokens":null,"cached_input_tokens":null,"output_tokens":null,"reasoning_tokens":null,"cost":null,"state":"unavailable","authority":"development_mock"},"catalog":[]})).unwrap();
        store.compare_and_set(&context, 0, &snapshot).unwrap();
        assert_eq!(
            BindingRepository::get(&store, &context).unwrap(),
            Some(snapshot.clone())
        );
        snapshot.revision = 2;
        assert_eq!(
            store
                .compare_and_set(&context, 0, &snapshot)
                .unwrap_err()
                .code,
            ErrorCode::ContextChanged
        );
        let mut changed = context.clone();
        changed.process_generation += 1;
        assert_eq!(
            BindingRepository::get(&store, &changed).unwrap_err().code,
            ErrorCode::ContextChanged
        );
    }
    #[test]
    fn restart_generation_rejects_stale_context_but_keeps_intent() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(&root.path().join("bridge.db")).unwrap();
        let request = request();
        store.accept(&request).unwrap();
        store
            .mark_restarted(&request.context.installation_id, 2)
            .unwrap();
        assert_eq!(
            store.accept(&request).unwrap_err().code,
            ErrorCode::ContextChanged
        );
        assert_eq!(store.reconcile_pending().unwrap().len(), 1);
    }
}

#[cfg(test)]
mod developer_expense_tests {
    use super::*;
    #[test]
    fn debit_is_exact_durable_idempotent_and_scoped() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("bridge.db");
        let context = serde_json::from_str::<MutationEnvelope>(include_str!(
            "../../../packages/bridge-contracts/src/request-fixture.json"
        ))
        .unwrap()
        .context;
        let usage = Usage {
            byok_details: None,
            input_tokens: Some(1000),
            cached_input_tokens: Some(400),
            output_tokens: Some(1000),
            reasoning_tokens: Some(0),
            cost: Some(Money {
                decimal: "0.001686".into(),
                currency: "USD".into(),
                scale: 6,
                rounding: Rounding::HalfEven,
            }),
            state: CostState::Estimated,
            authority: Authority::DirectEstimate,
        };
        let id = RequestId("completed-response".into());
        let mut store = Store::open(&path).unwrap();
        assert_eq!(
            store.developer_balance().unwrap().amount.unwrap().decimal,
            "5.00"
        );
        store
            .record_developer_expense(&id, &context, &usage)
            .unwrap();
        store
            .record_developer_expense(&id, &context, &usage)
            .unwrap();
        assert_eq!(
            store.developer_balance().unwrap().amount.unwrap().decimal,
            "4.998314"
        );
        assert_eq!(
            store.developer_thread_expenses(&context).unwrap(),
            vec![usage.clone()]
        );
        let mut other = context.clone();
        other.thread_id = Some(ThreadId("other".into()));
        assert!(store.developer_thread_expenses(&other).unwrap().is_empty());
        assert!(store.record_developer_expense(&id, &other, &usage).is_err());
        let unknown = Usage {
            cost: None,
            ..usage.clone()
        };
        assert!(
            store
                .record_developer_expense(&RequestId("missing".into()), &context, &unknown)
                .is_err()
        );
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.developer_balance().unwrap().amount.unwrap().decimal,
            "4.998314"
        );
    }
}
