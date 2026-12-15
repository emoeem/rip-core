//! Model expenses in integer micro-CNY. Each request owns a durable reservation.
//! Periods use the UTC date of dispatch, including when usage arrives later.

use database::rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::Mutex, time::Duration};

/// One model's tariff and the limits shared with other models in this project.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    /// Project to charge in the current workspace.
    pub project: String,
    /// Exact provider model ID.
    pub model: String,
    /// Rate card revision, retained alongside the original numeric rates.
    pub price_version: String,
    /// Micro-CNY for a million input tokens, assuming a cache miss.
    pub input_micros_per_million: u64,
    /// Micro-CNY for a million generated tokens.
    pub output_micros_per_million: u64,
    /// Lifetime project-task limit.
    pub task_micros: u64,
    /// Daily project limit.
    pub day_micros: u64,
    /// Monthly workspace limit across projects.
    pub month_micros: u64,
}

/// Identifiers from the caller. An unbound run uses its run ID as task ID.
#[derive(Debug, Clone, Copy)]
pub struct Scope<'a> {
    /// Owning workspace.
    pub workspace: &'a str,
    /// Logical task, stable across retries.
    pub task: &'a str,
    /// Individual run.
    pub run: &'a str,
}

/// Token counts for one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Usage {
    /// Input tokens.
    pub input: u64,
    /// Maximum generation at preflight, actual generation at settlement.
    pub output: u64,
}

impl Usage {
    fn charge(self, input_rate: u64, output_rate: u64) -> Result<u64, String> {
        // Two products of nonnegative SQLite integers fit in u128. Round once per call.
        if [self.input, self.output, input_rate, output_rate]
            .iter()
            .any(|v| *v > i64::MAX as u64)
        {
            return Err("token count or unit price out of range".into());
        }
        let total = u128::from(self.input) * u128::from(input_rate)
            + u128::from(self.output) * u128::from(output_rate);
        i64::try_from(total.div_ceil(1_000_000))
            .map(|n| n as u64)
            .map_err(|_| "charge exceeds ledger range".into())
    }
}

/// Project totals over the lifetime of the ledger, in one workspace.
#[derive(Debug, Serialize)]
pub struct Report {
    /// Pending calls including those with unknown usage.
    pub reserved_micros: u64,
    /// Settled cost at the recorded rates.
    pub settled_micros: u64,
}

/// Totals and outstanding receipts from the same read snapshot.
#[derive(Debug, Serialize)]
pub struct Statement {
    /// Project selected by the budget file.
    pub project: String,
    /// Workspace selected by the operator.
    pub workspace: String,
    /// Lifetime totals, including receipts outside the displayed window.
    #[serde(flatten)]
    pub totals: Report,
    /// The oldest 100 outstanding attempts.
    pub pending: Vec<Pending>,
}

/// Receipt for an attempt awaiting a provider usage record.
#[derive(Debug, Serialize)]
pub struct Pending {
    /// Local attempt identifier for reconciliation.
    pub id: String,
    /// UTC reservation timestamp.
    pub created_at: String,
    /// Logical task identifier.
    pub task: String,
    /// Executing run.
    pub run: String,
    /// Model and tariff used at reservation time.
    pub model: String,
    /// Original rate card revision.
    pub price_version: String,
    /// Outstanding amount in micro-CNY.
    pub reserved_micros: u64,
}

/// Dedicated file shared by all processes participating in a spending limit.
pub struct Meter {
    db: Mutex<Connection>,
    budget: Budget,
}

fn db_error(err: database::rusqlite::Error) -> String {
    format!("LLM expense ledger: {err}")
}

impl Meter {
    /// Both paths must be present or both absent. Absolute paths keep workers with
    /// different working directories on the same ledger.
    pub fn configured(
        config: Option<&Path>,
        ledger: Option<&Path>,
    ) -> Result<Option<Self>, String> {
        Self::configured_with_flags(
            config,
            ledger,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        )
    }

    fn configured_with_flags(
        config: Option<&Path>,
        ledger: Option<&Path>,
        flags: OpenFlags,
    ) -> Result<Option<Self>, String> {
        let (config, ledger) =
            match (config, ledger) {
                (None, None) => return Ok(None),
                (Some(c), Some(l)) if c.is_absolute() && l.is_absolute() && c != l => (c, l),
                _ => return Err(
                    "set both RIP_LLM_BUDGET_FILE and RIP_LLM_LEDGER_DB to distinct absolute paths"
                        .into(),
                ),
            };
        let file = std::fs::File::open(config).map_err(|e| format!("open LLM budget file: {e}"))?;
        let budget = serde_json::from_reader(std::io::BufReader::new(file))
            .map_err(|e| format!("invalid LLM budget file: {e}"))?;
        Self::connect(ledger, budget, flags).map(Some)
    }

    /// Read the optional spending policy without reading provider credentials.
    pub fn from_env() -> Result<Option<Self>, String> {
        Self::env_with_flags(OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE)
    }

    fn env_with_flags(flags: OpenFlags) -> Result<Option<Self>, String> {
        let config = std::env::var_os("RIP_LLM_BUDGET_FILE");
        let ledger = std::env::var_os("RIP_LLM_LEDGER_DB");
        Self::configured_with_flags(
            config.as_deref().map(Path::new),
            ledger.as_deref().map(Path::new),
            flags,
        )
    }

    /// Inspect or reconcile an existing accounting file without running schema DDL.
    pub fn existing_from_env(read_only: bool) -> Result<Self, String> {
        let flags = if read_only {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        } else {
            OpenFlags::SQLITE_OPEN_READ_WRITE
        };
        Self::env_with_flags(flags)?.ok_or_else(|| {
            "set RIP_LLM_BUDGET_FILE and RIP_LLM_LEDGER_DB to open an existing ledger".into()
        })
    }

    /// Open a persistent ledger. Empty or in-memory paths would lose reservations.
    pub fn open(path: &Path, budget: Budget) -> Result<Self, String> {
        Self::connect(
            path,
            budget,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        )
    }

    fn connect(path: &Path, budget: Budget, flags: OpenFlags) -> Result<Self, String> {
        if path.as_os_str().is_empty()
            || path == Path::new(":memory:")
            || [&budget.project, &budget.model, &budget.price_version]
                .iter()
                .any(|s| s.trim().is_empty())
            || [
                budget.input_micros_per_million,
                budget.output_micros_per_million,
            ]
            .contains(&0)
            || [
                budget.task_micros,
                budget.day_micros,
                budget.month_micros,
                budget.input_micros_per_million,
                budget.output_micros_per_million,
            ]
            .iter()
            .any(|n| *n > i64::MAX as u64)
        {
            return Err("invalid LLM ledger path, rate card or budget".into());
        }
        let db = Connection::open_with_flags(path, flags).map_err(db_error)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(db_error)?;
        if flags.contains(OpenFlags::SQLITE_OPEN_CREATE) {
            db.execute_batch(include_str!("spend.sql"))
                .map_err(db_error)?;
        }
        Ok(Self {
            db: Mutex::new(db),
            budget,
        })
    }

    fn connection(&self) -> Result<std::sync::MutexGuard<'_, Connection>, String> {
        self.db
            .lock()
            .map_err(|_| "LLM expense ledger unavailable".into())
    }

    /// Atomically check all limits and commit the reservation before network I/O.
    /// The returned ID identifies one billable attempt, including retries.
    pub fn reserve(&self, scope: Scope<'_>, model: &str, usage: Usage) -> Result<String, String> {
        let b = &self.budget;
        if model != b.model
            || [scope.workspace, scope.task, scope.run]
                .iter()
                .any(|s| s.trim().is_empty())
        {
            return Err("missing billing scope or no matching model price".into());
        }
        let price = usage.charge(b.input_micros_per_million, b.output_micros_per_million)?;
        if price == 0 {
            return Err("empty LLM reservation".into());
        }
        let mut db = self.connection()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_error)?;
        // Capture a single UTC day after acquiring the writer lock, even at midnight.
        let day: String = tx
            .query_row("SELECT date('now')", [], |r| r.get(0))
            .map_err(db_error)?;
        let (task, daily, monthly): (u64, u64, u64) = tx.query_row(
            "SELECT
             (SELECT coalesce(sum(coalesce(actual, reserved)),0) FROM llm_spend WHERE workspace=?1 AND project=?2 AND task=?3),
             (SELECT coalesce(sum(coalesce(actual, reserved)),0) FROM llm_spend WHERE workspace=?1 AND project=?2 AND day=?4),
             (SELECT coalesce(sum(coalesce(actual, reserved)),0) FROM llm_spend WHERE workspace=?1 AND day >= date(?4,'start of month') AND day < date(?4,'start of month','+1 month'))",
            params![scope.workspace, b.project, scope.task, day],
            |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
        ).map_err(db_error)?;
        for (period, used, limit) in [
            ("task", task, b.task_micros),
            ("project/day", daily, b.day_micros),
            ("workspace/month", monthly, b.month_micros),
        ] {
            if price > limit.saturating_sub(used) {
                return Err(format!(
                    "LLM {period} budget exceeded: {used} + {price} > {limit} micro-CNY"
                ));
            }
        }
        let id = crate::new_id("charge");
        tx.execute("INSERT INTO llm_spend(id,workspace,project,task,run,day,model,price_version,input_rate,output_rate,estimated_input,max_output,reserved)
                    VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
            params![id, scope.workspace,b.project,scope.task,scope.run,day,model,b.price_version,b.input_micros_per_million,b.output_micros_per_million,usage.input,usage.output,price]).map_err(db_error)?;
        tx.commit().map_err(db_error)?;
        Ok(id)
    }

    /// List the oldest 100 unsettled attempts in this workspace and project.
    pub fn pending(&self, workspace: &str) -> Result<Vec<Pending>, String> {
        let db = self.connection()?;
        self.pending_on(&db, workspace)
    }

    fn pending_on(&self, db: &Connection, workspace: &str) -> Result<Vec<Pending>, String> {
        let mut query = db
            .prepare(
                "SELECT id,created_at,task,run,model,price_version,reserved FROM llm_spend
             WHERE workspace=?1 AND project=?2 AND actual IS NULL ORDER BY created_at,id LIMIT 100",
            )
            .map_err(db_error)?;
        let rows = query
            .query_map(params![workspace, self.budget.project], |row| {
                Ok(Pending {
                    id: row.get(0)?,
                    created_at: row.get(1)?,
                    task: row.get(2)?,
                    run: row.get(3)?,
                    model: row.get(4)?,
                    price_version: row.get(5)?,
                    reserved_micros: row.get(6)?,
                })
            })
            .map_err(db_error)?;
        rows.collect::<Result<_, _>>().map_err(db_error)
    }

    /// Apply confirmed usage using the frozen prices. A retry must match both counts.
    /// Record the full bill even when actual usage exceeds the reservation.
    pub fn settle(&self, workspace: &str, id: &str, usage: Usage) -> Result<u64, String> {
        let mut db = self.connection()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_error)?;
        let key = params![workspace, self.budget.project, id];
        let (input_rate, output_rate, previous): (u64, u64, Option<Usage>) = tx
            .query_row(
                "SELECT input_rate,output_rate,actual_input,actual_output FROM llm_spend
             WHERE workspace=?1 AND project=?2 AND id=?3",
                key,
                |row| {
                    let previous = match row.get::<_, Option<u64>>(2)? {
                        Some(input) => Some(Usage {
                            input,
                            output: row.get(3)?,
                        }),
                        None => None,
                    };
                    Ok((row.get(0)?, row.get(1)?, previous))
                },
            )
            .optional()
            .map_err(db_error)?
            .ok_or("unknown LLM reservation")?;
        let cost = usage.charge(input_rate, output_rate)?;
        match previous {
            Some(old) if old != usage => {
                return Err("conflicting LLM usage for a settled reservation".into())
            }
            Some(_) => (),
            None => {
                let updated = tx.execute(
                    "UPDATE llm_spend SET actual_input=?4, actual_output=?5, actual=?6, settled_at=CURRENT_TIMESTAMP
                     WHERE workspace=?1 AND project=?2 AND id=?3 AND actual IS NULL",
                    params![workspace, self.budget.project, id, usage.input, usage.output, cost],
                ).map_err(db_error)?;
                if updated != 1 {
                    return Err("LLM reservation was not settled".into());
                }
            }
        }
        tx.commit().map_err(db_error)?;
        Ok(cost)
    }

    /// Read lifetime pending and settled totals for this project in one workspace.
    pub fn report(&self, workspace: &str) -> Result<Report, String> {
        let db = self.connection()?;
        self.report_on(&db, workspace)
    }

    fn report_on(&self, db: &Connection, workspace: &str) -> Result<Report, String> {
        db.query_row(
            "SELECT coalesce(sum(reserved) FILTER (WHERE actual IS NULL),0),coalesce(sum(actual),0)
             FROM llm_spend WHERE workspace=?1 AND project=?2",
            params![workspace, self.budget.project],
            |r| {
                Ok(Report {
                    reserved_micros: r.get(0)?,
                    settled_micros: r.get(1)?,
                })
            },
        )
        .map_err(db_error)
    }

    /// Both queries see the same data even when another process settles a receipt.
    pub fn statement(&self, workspace: &str) -> Result<Statement, String> {
        let mut db = self.connection()?;
        let tx = db.transaction().map_err(db_error)?;
        let statement = Statement {
            project: self.budget.project.clone(),
            workspace: workspace.to_owned(),
            totals: self.report_on(&tx, workspace)?,
            pending: self.pending_on(&tx, workspace)?,
        };
        tx.commit().map_err(db_error)?;
        Ok(statement)
    }
}
