//! The SQLite database: one file, opened for a small server that runs for years.
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};
use std::{str::FromStr, time::Duration};

/// Connections kept. SQLite has one writer at a time (see [`write`]), so a few readers
/// are all a small machine can use; more would only queue on the same disk.
const CONNECTIONS: u32 = 8;
/// How long a statement waits for the writer before it fails.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a request waits for a free connection before it fails.
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(10);

/// Opens (creating if need be) and migrates the database at `url`.
///
/// - `WAL`, so readers never wait for the writer, with `synchronous=FULL`: a
///   commit is on disk before it is answered, so a power cut cannot lose a payment whose
///   webhook was acknowledged. The log is held to 64 MiB after a checkpoint.
/// - Foreign keys on, `busy_timeout` set, and the planner's statistics refreshed when a
///   connection closes (`PRAGMA optimize`), so plans follow the data as it grows.
pub async fn connect(url: &str) -> anyhow::Result<SqlitePool> {
    let opts = SqliteConnectOptions::from_str(url)?
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Full)
        .busy_timeout(BUSY_TIMEOUT)
        .pragma("journal_size_limit", "67108864")
        .pragma("cache_size", "-16384")
        .optimize_on_close(true, None);
    let pool = SqlitePoolOptions::new()
        .max_connections(CONNECTIONS)
        .acquire_timeout(ACQUIRE_TIMEOUT)
        .connect_with(opts)
        .await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
}

/// Reserve the SQLite writer before reading. SQLx rolls back on drop.
pub async fn write(pool: &SqlitePool) -> Result<sqlx::Transaction<'_, sqlx::Sqlite>, sqlx::Error> {
    pool.begin_with("BEGIN IMMEDIATE").await
}
