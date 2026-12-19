//! Shared isolated MySQL test support. Only real-db tests marked ignored use
//! this module. The admin URL is read exclusively from
//! `XGRASS_TEST_MYSQL_ADMIN_URL` and is never used by production code.

use std::future::Future;
use std::sync::{Arc, OnceLock};

use sqlx::mysql::{MySqlConnectOptions, MySqlPoolOptions};
use sqlx::MySqlPool;
use tokio::sync::Semaphore;
use url::Url;

const ADMIN_URL_VAR: &str = "XGRASS_TEST_MYSQL_ADMIN_URL";
const DB_PREFIX: &str = "xgrass_t_";

fn semaphore() -> &'static Arc<Semaphore> {
    static SEMAPHORE: OnceLock<Arc<Semaphore>> = OnceLock::new();
    SEMAPHORE.get_or_init(|| Arc::new(Semaphore::new(2)))
}

#[derive(Clone)]
pub struct TestDatabase {
    inner: Arc<TestDatabaseInner>,
}

struct TestDatabaseInner {
    admin_url: String,
    db_name: String,
    db_url: String,
}

#[allow(dead_code)]
impl TestDatabase {
    pub fn url(&self) -> &str {
        &self.inner.db_url
    }

    pub fn name(&self) -> &str {
        &self.inner.db_name
    }

    pub async fn admin_pool(&self) -> Result<MySqlPool, String> {
        connect_admin(&self.inner.admin_url).await
    }
}

fn validate_test_db_name(name: &str) -> Result<(), String> {
    let Some(suffix) = name.strip_prefix(DB_PREFIX) else {
        return Err("test database name must start with xgrass_t_".into());
    };
    if suffix.len() != 32
        || !suffix
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
    {
        return Err("test database name must be xgrass_t_ plus 32 lowercase hex chars".into());
    }
    Ok(())
}

fn parse_mysql_url(raw: &str) -> Result<(Url, MySqlConnectOptions), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("MySQL URL is empty".into());
    }
    let url = Url::parse(trimmed).map_err(|_| "MySQL URL is not a valid URL".to_string())?;
    if url.scheme() != "mysql" {
        return Err("MySQL URL must use mysql://".into());
    }
    if url.host_str().map(str::is_empty).unwrap_or(true) {
        return Err("MySQL URL must include a host".into());
    }
    let options = trimmed
        .parse::<MySqlConnectOptions>()
        .map_err(|_| "MySQL URL cannot be parsed as MySqlConnectOptions".to_string())?;
    Ok((url, options))
}

async fn connect_admin(admin_url: &str) -> Result<MySqlPool, String> {
    let (_, options) = parse_mysql_url(admin_url)?;
    MySqlPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(std::time::Duration::from_secs(10))
        .connect_with(options)
        .await
        .map_err(|_| "connect to test MySQL admin URL failed".to_string())
}

async fn create_test_database() -> TestDatabase {
    let admin_url = std::env::var(ADMIN_URL_VAR)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| {
            panic!(
                "{ADMIN_URL_VAR} is required for ignored MySQL tests; start a dedicated disposable MySQL 8.4 instance and set this variable"
            )
        });
    let (mut admin_parts, _) =
        parse_mysql_url(&admin_url).unwrap_or_else(|error| panic!("{ADMIN_URL_VAR}: {error}"));
    let db_name = format!("{DB_PREFIX}{}", uuid::Uuid::new_v4().simple());
    validate_test_db_name(&db_name).expect("generated test database name is valid");

    let admin_pool = connect_admin(&admin_url)
        .await
        .unwrap_or_else(|error| panic!("{ADMIN_URL_VAR}: {error}"));
    let create_sql =
        format!("CREATE DATABASE `{db_name}` CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin");
    if let Err(error) = sqlx::query(&create_sql).execute(&admin_pool).await {
        let _ = admin_pool.close().await;
        panic!(
            "create isolated test database failed (code={:?}): {error}",
            error.as_database_error().and_then(|db| db.code())
        );
    }
    admin_pool.close().await;

    admin_parts.set_path(&format!("/{db_name}"));
    let db_url = admin_parts.to_string();
    parse_mysql_url(&db_url).expect("derived test database URL is valid");
    TestDatabase {
        inner: Arc::new(TestDatabaseInner {
            admin_url,
            db_name,
            db_url,
        }),
    }
}

async fn drop_test_database(db: &TestDatabase) -> Result<(), String> {
    validate_test_db_name(&db.inner.db_name)?;
    let admin_pool = connect_admin(&db.inner.admin_url).await?;
    let drop_sql = format!("DROP DATABASE `{}`", db.inner.db_name);
    let result = sqlx::query(&drop_sql).execute(&admin_pool).await;
    let _ = admin_pool.close().await;
    result
        .map(|_| ())
        .map_err(|error| format!("drop isolated test database failed: {error}"))
}

/// Async fixture that owns a fresh `xgrass_t_<32 hex>` database, limits test
/// concurrency, runs the body, and always attempts cleanup (including after a
/// panic) before re-raising the failure.
pub async fn with_mysql_database<F, Fut>(body: F)
where
    F: FnOnce(TestDatabase) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let permit = semaphore()
        .clone()
        .acquire_owned()
        .await
        .expect("test database semaphore closed");
    let db = create_test_database().await;
    let cleanup = db.clone();
    let task = tokio::spawn(async move {
        body(db).await;
    });
    let outcome = task.await;
    let cleanup_result = drop_test_database(&cleanup).await;
    drop(permit);

    match (outcome, cleanup_result) {
        (Ok(()), Ok(())) => {}
        (Ok(()), Err(error)) => panic!("test database cleanup failed: {error}"),
        (Err(join_error), Ok(())) => {
            if join_error.is_panic() {
                std::panic::resume_unwind(join_error.into_panic());
            }
            panic!("test task failed: {join_error}");
        }
        (Err(join_error), Err(cleanup_error)) => {
            eprintln!("test database cleanup also failed: {cleanup_error}");
            if join_error.is_panic() {
                std::panic::resume_unwind(join_error.into_panic());
            }
            panic!("test task failed and cleanup failed: {join_error}");
        }
    }
}
