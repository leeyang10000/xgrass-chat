//! Class blueprints, sub-agent instances and dispatched tasks.
//!
//! Classes are snapshots of the worker toolset (prompt, MCP servers, tools and
//! skills). A sub-agent is one long-lived instance of a class; each dispatch
//! creates a task row and, when capacity allows, a fresh child session.
//! SQLite is the source of truth so the UI can reopen a task after restart.

use std::sync::Arc;

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::Db;

/// One skill copied into a class blueprint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassSkill {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub content: String,
}

/// One class blueprint row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassRecord {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub system_prompt: String,
    pub mcp: Vec<String>,
    pub tools: Vec<String>,
    pub skills: Vec<ClassSkill>,
    pub created_at: String,
    pub updated_at: String,
}

/// One append-only class change journal row. `sub_agent_id == 0` is the lead.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassUpdateLog {
    pub id: i64,
    pub class_id: i64,
    pub sub_agent_id: i64,
    pub update_content: String,
    pub created_at: String,
    pub updated_at: String,
}

/// One instance of a class.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubAgentRecord {
    pub id: i64,
    pub class_id: i64,
    pub name: String,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
}

/// One dispatched task. `session_id` is set when the child session is created.
/// `provider`/`model` pin the worker route chosen at dispatch; a resumed task
/// keeps the same route. `title` is the short card label from `dispatch_task`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRecord {
    pub id: i64,
    pub class_id: i64,
    pub sub_agent_id: i64,
    pub task: String,
    #[serde(default)]
    pub title: String,
    pub status: String,
    pub session_id: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl TaskRecord {
    /// A blank task the user created and has not sent a first message to.
    pub fn is_draft(&self) -> bool {
        self.status == TASK_STATUS_DRAFT
    }
}

/// Status of a blank, user-created task. No worker, queue or crash recovery
/// touches a row in this state; only the user's first message starts it.
pub const TASK_STATUS_DRAFT: &str = "draft";

/// Base name of the dedicated instance each draft gets.
const DRAFT_AGENT_BASE: &str = "task";

/// Fields written when the first user message claims a draft.
pub struct DraftClaim<'a> {
    pub sub_agent_id: i64,
    pub task: &'a str,
    pub title: &'a str,
    pub session_id: &'a str,
    pub model: Option<(&'a str, &'a str)>,
}

/// Fields a class update may change. `None` keeps the current value.
#[derive(Debug, Clone, Default)]
pub struct ClassPatch {
    pub name: Option<String>,
    pub description: Option<String>,
    pub system_prompt: Option<String>,
    pub mcp: Option<Vec<String>>,
    pub tools: Option<Vec<String>>,
    pub skills: Option<Vec<ClassSkill>>,
}

/// Optional filters for task reads.
#[derive(Debug, Clone, Default)]
pub struct TaskFilter {
    pub sub_agent_id: Option<i64>,
    pub status: Option<String>,
    pub limit: Option<usize>,
}

/// Newest-first page size for the task sidebar. Independent of history paging.
pub const TASK_LIST_PAGE: usize = 20;

const TASK_SELECT: &str = "SELECT id, class_id, sub_agent_id, task, title, status, session_id, provider, model, created_at, updated_at FROM tasks";

/// One sidebar page: newest rows first, plus a cursor for the next fetch.
#[derive(Debug, Clone)]
pub struct TaskListPage {
    pub tasks: Vec<TaskRecord>,
    pub has_more: bool,
    pub before_id: Option<i64>,
    pub total: i64,
}

/// SQLite-backed store for the four orchestration tables.
#[derive(Clone)]
pub struct ClassStore {
    db: Db,
}

impl ClassStore {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub fn db(&self) -> &Db {
        &self.db
    }

    // --------------------------------------------------------------- classes

    pub fn list_classes(&self) -> Result<Vec<ClassRecord>, String> {
        let conn = self.db.connection();
        let mut statement = conn
            .prepare("SELECT id, name, description, system_prompt, mcp, tools, skills, created_at, updated_at FROM classes ORDER BY id")
            .map_err(|e| format!("prepare classes read: {e}"))?;
        let rows = statement
            .query_map([], class_from_row)
            .map_err(|e| format!("read classes: {e}"))?;
        let mut records = Vec::new();
        for row in rows {
            records.push(row.map_err(|e| format!("read class row: {e}"))?);
        }
        Ok(records)
    }

    pub fn get_class(&self, id: i64) -> Result<ClassRecord, String> {
        let conn = self.db.connection();
        conn.query_row(
            "SELECT id, name, description, system_prompt, mcp, tools, skills, created_at, updated_at FROM classes WHERE id = ?1",
            params![id],
            class_from_row,
        )
        .optional()
        .map_err(|e| format!("read class {id}: {e}"))?
        .ok_or_else(|| format!("class {id} does not exist"))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_class(
        &self,
        name: &str,
        description: &str,
        system_prompt: &str,
        mcp: Vec<String>,
        tools: Vec<String>,
        skills: Vec<ClassSkill>,
    ) -> Result<ClassRecord, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("class name must not be empty".into());
        }
        let now = now();
        let conn = self.db.connection();
        conn.execute(
            "INSERT INTO classes (name, description, system_prompt, mcp, tools, skills, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                name,
                description,
                system_prompt,
                json_list(&mcp)?,
                json_list(&tools)?,
                json_skills(&skills)?,
                now,
                now,
            ],
        )
        .map_err(|e| format!("create class {name:?}: {e}"))?;
        let id = conn.last_insert_rowid();
        drop(conn);
        self.get_class(id)
    }

    pub fn update_class(&self, id: i64, patch: ClassPatch) -> Result<ClassRecord, String> {
        let current = self.get_class(id)?;
        let name = patch.name.unwrap_or(current.name);
        if name.trim().is_empty() {
            return Err("class name must not be empty".into());
        }
        let description = patch.description.unwrap_or(current.description);
        let system_prompt = patch.system_prompt.unwrap_or(current.system_prompt);
        let mcp = patch.mcp.unwrap_or(current.mcp);
        let tools = patch.tools.unwrap_or(current.tools);
        let skills = patch.skills.unwrap_or(current.skills);
        let now = now();
        let conn = self.db.connection();
        conn.execute(
            "UPDATE classes SET name = ?1, description = ?2, system_prompt = ?3, mcp = ?4, tools = ?5, skills = ?6, updated_at = ?7 WHERE id = ?8",
            params![
                name,
                description,
                system_prompt,
                json_list(&mcp)?,
                json_list(&tools)?,
                json_skills(&skills)?,
                now,
                id,
            ],
        )
        .map_err(|e| format!("update class {id}: {e}"))?;
        drop(conn);
        self.get_class(id)
    }

    /// Delete a class only when no instance references it.
    pub fn delete_class(&self, id: i64) -> Result<(), String> {
        let count: i64 = {
            let conn = self.db.connection();
            conn.query_row(
                "SELECT COUNT(*) FROM sub_agents WHERE class_id = ?1",
                params![id],
                |row| row.get(0),
            )
            .map_err(|e| format!("count class instances: {e}"))?
        };
        if count > 0 {
            return Err(format!(
                "class {id} still has {count} sub-agent instance(s); delete them first"
            ));
        }
        let conn = self.db.connection();
        conn.execute("DELETE FROM classes WHERE id = ?1", params![id])
            .map_err(|e| format!("delete class {id}: {e}"))?;
        Ok(())
    }

    pub fn log_class_update(
        &self,
        class_id: i64,
        sub_agent_id: i64,
        update_content: &str,
    ) -> Result<ClassUpdateLog, String> {
        let now = now();
        let conn = self.db.connection();
        conn.execute(
            "INSERT INTO class_update_log (class_id, sub_agent_id, update_content, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![class_id, sub_agent_id, update_content, now, now],
        )
        .map_err(|e| format!("log class {class_id} update: {e}"))?;
        let id = conn.last_insert_rowid();
        drop(conn);
        self.get_class_update(id)
    }

    pub fn get_class_update(&self, id: i64) -> Result<ClassUpdateLog, String> {
        let conn = self.db.connection();
        conn.query_row(
            "SELECT id, class_id, sub_agent_id, update_content, created_at, updated_at FROM class_update_log WHERE id = ?1",
            params![id],
            |row| {
                Ok(ClassUpdateLog {
                    id: row.get(0)?,
                    class_id: row.get(1)?,
                    sub_agent_id: row.get(2)?,
                    update_content: row.get(3)?,
                    created_at: row.get(4)?,
                    updated_at: row.get(5)?,
                })
            },
        )
        .optional()
        .map_err(|e| format!("read class update {id}: {e}"))?
        .ok_or_else(|| format!("class update {id} does not exist"))
    }

    pub fn list_class_updates(&self, class_id: i64) -> Result<Vec<ClassUpdateLog>, String> {
        let conn = self.db.connection();
        let mut statement = conn
            .prepare(
                "SELECT id, class_id, sub_agent_id, update_content, created_at, updated_at FROM class_update_log WHERE class_id = ?1 ORDER BY id",
            )
            .map_err(|e| format!("prepare class updates read: {e}"))?;
        let rows = statement
            .query_map(params![class_id], |row| {
                Ok(ClassUpdateLog {
                    id: row.get(0)?,
                    class_id: row.get(1)?,
                    sub_agent_id: row.get(2)?,
                    update_content: row.get(3)?,
                    created_at: row.get(4)?,
                    updated_at: row.get(5)?,
                })
            })
            .map_err(|e| format!("read class updates: {e}"))?;
        let mut records = Vec::new();
        for row in rows {
            records.push(row.map_err(|e| format!("read class update row: {e}"))?);
        }
        Ok(records)
    }

    /// Insert the default worker class only when the table is empty.
    pub fn seed_default_class_if_empty(
        &self,
        name: &str,
        description: &str,
        system_prompt: &str,
        tools: Vec<String>,
        mcp: Vec<String>,
        skills: Vec<ClassSkill>,
    ) -> Result<Option<ClassRecord>, String> {
        let count: i64 = {
            let conn = self.db.connection();
            conn.query_row("SELECT COUNT(*) FROM classes", [], |row| row.get(0))
                .map_err(|e| format!("count classes: {e}"))?
        };
        if count > 0 {
            return Ok(None);
        }
        self.create_class(name, description, system_prompt, mcp, tools, skills)
            .map(Some)
    }

    // ------------------------------------------------------------- sub-agents

    pub fn list_sub_agents(&self) -> Result<Vec<SubAgentRecord>, String> {
        let conn = self.db.connection();
        let mut statement = conn
            .prepare("SELECT id, class_id, name, status, created_at, updated_at FROM sub_agents ORDER BY id")
            .map_err(|e| format!("prepare sub-agents read: {e}"))?;
        let rows = statement
            .query_map([], sub_agent_from_row)
            .map_err(|e| format!("read sub-agents: {e}"))?;
        let mut records = Vec::new();
        for row in rows {
            records.push(row.map_err(|e| format!("read sub-agent row: {e}"))?);
        }
        Ok(records)
    }

    pub fn get_sub_agent(&self, id: i64) -> Result<SubAgentRecord, String> {
        let conn = self.db.connection();
        conn.query_row(
            "SELECT id, class_id, name, status, created_at, updated_at FROM sub_agents WHERE id = ?1",
            params![id],
            sub_agent_from_row,
        )
        .optional()
        .map_err(|e| format!("read sub-agent {id}: {e}"))?
        .ok_or_else(|| format!("sub-agent {id} does not exist"))
    }

    pub fn get_sub_agent_by_name(&self, name: &str) -> Result<Option<SubAgentRecord>, String> {
        let conn = self.db.connection();
        conn.query_row(
            "SELECT id, class_id, name, status, created_at, updated_at FROM sub_agents WHERE name = ?1",
            params![name],
            sub_agent_from_row,
        )
        .optional()
        .map_err(|e| format!("read sub-agent {name:?}: {e}"))
    }

    pub fn create_sub_agent(&self, class_id: i64, name: &str) -> Result<SubAgentRecord, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("sub-agent name must not be empty".into());
        }
        if name == "lead" {
            return Err("sub-agent name \"lead\" is reserved for the main agent".into());
        }
        // Fail early with a readable message instead of a raw UNIQUE error.
        if self.get_sub_agent_by_name(name)?.is_some() {
            return Err(format!("sub-agent name {name:?} is already taken"));
        }
        let _ = self.get_class(class_id)?;
        let now = now();
        let conn = self.db.connection();
        conn.execute(
            "INSERT INTO sub_agents (class_id, name, status, created_at, updated_at) VALUES (?1, ?2, 'sleeping', ?3, ?4)",
            params![class_id, name, now, now],
        )
        .map_err(|e| format!("create sub-agent {name:?}: {e}"))?;
        let id = conn.last_insert_rowid();
        drop(conn);
        self.get_sub_agent(id)
    }

    pub fn update_sub_agent_name(&self, id: i64, name: &str) -> Result<SubAgentRecord, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("sub-agent name must not be empty".into());
        }
        if name == "lead" {
            return Err("sub-agent name \"lead\" is reserved for the main agent".into());
        }
        if let Some(existing) = self.get_sub_agent_by_name(name)? {
            if existing.id != id {
                return Err(format!("sub-agent name {name:?} is already taken"));
            }
        }
        let conn = self.db.connection();
        conn.execute(
            "UPDATE sub_agents SET name = ?1, updated_at = ?2 WHERE id = ?3",
            params![name, now(), id],
        )
        .map_err(|e| format!("rename sub-agent {id}: {e}"))?;
        drop(conn);
        self.get_sub_agent(id)
    }

    pub fn set_sub_agent_status(&self, id: i64, status: &str) -> Result<(), String> {
        let conn = self.db.connection();
        conn.execute(
            "UPDATE sub_agents SET status = ?1, updated_at = ?2 WHERE id = ?3",
            params![status, now(), id],
        )
        .map_err(|e| format!("set sub-agent {id} status: {e}"))?;
        Ok(())
    }

    /// Remove one instance. Task history is deliberately kept.
    pub fn delete_sub_agent(&self, id: i64) -> Result<SubAgentRecord, String> {
        let record = self.get_sub_agent(id)?;
        let conn = self.db.connection();
        conn.execute("DELETE FROM sub_agents WHERE id = ?1", params![id])
            .map_err(|e| format!("delete sub-agent {id}: {e}"))?;
        Ok(record)
    }

    pub fn count_sub_agents_for_class(&self, class_id: i64) -> Result<i64, String> {
        let conn = self.db.connection();
        conn.query_row(
            "SELECT COUNT(*) FROM sub_agents WHERE class_id = ?1",
            params![class_id],
            |row| row.get(0),
        )
        .map_err(|e| format!("count class instances: {e}"))
    }

    // ------------------------------------------------------------------ tasks

    pub fn create_task(
        &self,
        class_id: i64,
        sub_agent_id: i64,
        task: &str,
        model: Option<(&str, &str)>,
    ) -> Result<TaskRecord, String> {
        self.create_task_with_handoff(class_id, sub_agent_id, task, model, None, "")
    }

    /// Create a task and, when supplied, its handoff snapshot in one SQLite
    /// transaction. Handoff rows are optional and absent for plain dispatch.
    pub fn create_task_with_handoff(
        &self,
        class_id: i64,
        sub_agent_id: i64,
        task: &str,
        model: Option<(&str, &str)>,
        handoff: Option<(&str, &Value)>,
        title: &str,
    ) -> Result<TaskRecord, String> {
        let task = task.trim();
        if task.is_empty() {
            return Err("task text must not be empty".into());
        }
        let title = title.trim();
        let now = now();
        let (provider, model) = match model {
            Some((provider, model)) => (Some(provider.trim()), Some(model.trim())),
            None => (None, None),
        };
        let mut conn = self.db.connection();
        let tx = conn
            .transaction()
            .map_err(|e| format!("begin task transaction: {e}"))?;
        tx.execute(
            "INSERT INTO tasks (class_id, sub_agent_id, task, title, status, session_id, provider, model, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'pending', NULL, ?5, ?6, ?7, ?8)",
            params![class_id, sub_agent_id, task, title, provider, model, now, now],
        )
        .map_err(|e| format!("create task: {e}"))?;
        let id = tx.last_insert_rowid();
        if let Some((source_session_id, payload)) = handoff {
            let payload = serde_json::to_string(payload)
                .map_err(|e| format!("serialize task handoff: {e}"))?;
            tx.execute(
                "INSERT OR REPLACE INTO task_handoffs (task_id, source_session_id, payload, created_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![id, source_session_id, payload, now],
            )
            .map_err(|e| format!("store task handoff: {e}"))?;
        }
        tx.commit()
            .map_err(|e| format!("commit task transaction: {e}"))?;
        drop(conn);
        self.get_task(id)
    }

    /// Optional bounded handoff snapshot attached to a new task.
    pub fn get_handoff(&self, task_id: i64) -> Result<Option<Value>, String> {
        let conn = self.db.connection();
        let raw: Option<String> = conn
            .query_row(
                "SELECT payload FROM task_handoffs WHERE task_id = ?1",
                params![task_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("read task handoff {task_id}: {e}"))?;
        match raw {
            Some(raw) => serde_json::from_str(&raw)
                .map(Some)
                .map_err(|e| format!("parse task handoff {task_id}: {e}")),
            None => Ok(None),
        }
    }

    /// Update the instruction of a still-pending task atomically. Returns
    /// `false` when the task already started or settled.
    pub fn update_pending_task(&self, id: i64, task: &str) -> Result<bool, String> {
        let task = task.trim();
        if task.is_empty() {
            return Err("task text must not be empty".into());
        }
        let conn = self.db.connection();
        let changed = conn
            .execute(
                "UPDATE tasks SET task = ?1, updated_at = ?2 WHERE id = ?3 AND status = 'pending'",
                params![task, now(), id],
            )
            .map_err(|e| format!("update pending task {id}: {e}"))?;
        Ok(changed == 1)
    }

    pub fn get_task(&self, id: i64) -> Result<TaskRecord, String> {
        let conn = self.db.connection();
        conn.query_row(
            "SELECT id, class_id, sub_agent_id, task, title, status, session_id, provider, model, created_at, updated_at FROM tasks WHERE id = ?1",
            params![id],
            task_from_row,
        )
        .optional()
        .map_err(|e| format!("read task {id}: {e}"))?
        .ok_or_else(|| format!("task {id} does not exist"))
    }

    pub fn task_exists(&self, id: i64) -> Result<bool, String> {
        let conn = self.db.connection();
        let found: Option<i64> = conn
            .query_row("SELECT id FROM tasks WHERE id = ?1", params![id], |row| {
                row.get(0)
            })
            .optional()
            .map_err(|e| format!("read task {id}: {e}"))?;
        Ok(found.is_some())
    }

    pub fn list_tasks(&self, filter: TaskFilter) -> Result<Vec<TaskRecord>, String> {
        let mut sql = format!("{TASK_SELECT} WHERE 1 = 1");
        let mut values: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
        if let Some(sub_agent_id) = filter.sub_agent_id {
            values.push(Box::new(sub_agent_id));
            sql.push_str(&format!(" AND sub_agent_id = ?{}", values.len()));
        }
        if let Some(status) = filter.status.as_deref() {
            values.push(Box::new(status.to_string()));
            sql.push_str(&format!(" AND status = ?{}", values.len()));
        }
        sql.push_str(" ORDER BY id");
        if let Some(limit) = filter.limit {
            values.push(Box::new(limit as i64));
            sql.push_str(&format!(" LIMIT ?{}", values.len()));
        }
        let conn = self.db.connection();
        let mut statement = conn
            .prepare(&sql)
            .map_err(|e| format!("prepare tasks read: {e}"))?;
        let params: Vec<&dyn rusqlite::ToSql> = values.iter().map(|value| value.as_ref()).collect();
        let rows = statement
            .query_map(params.as_slice(), task_from_row)
            .map_err(|e| format!("read tasks: {e}"))?;
        let mut records = Vec::new();
        for row in rows {
            records.push(row.map_err(|e| format!("read task row: {e}"))?);
        }
        Ok(records)
    }

    /// Newest tasks first. `before_id` is the oldest id already loaded.
    pub fn list_task_page(
        &self,
        before_id: Option<i64>,
        limit: usize,
    ) -> Result<TaskListPage, String> {
        let limit = limit.max(1);
        let fetch = (limit as i64).saturating_add(1);
        let conn = self.db.connection();
        let mut records = Vec::new();
        if let Some(before) = before_id {
            let mut statement = conn
                .prepare(&format!(
                    "{TASK_SELECT} WHERE id < ?1 ORDER BY id DESC LIMIT ?2"
                ))
                .map_err(|e| format!("prepare task page: {e}"))?;
            let rows = statement
                .query_map(params![before, fetch], task_from_row)
                .map_err(|e| format!("read task page: {e}"))?;
            for row in rows {
                records.push(row.map_err(|e| format!("read task row: {e}"))?);
            }
        } else {
            let mut statement = conn
                .prepare(&format!("{TASK_SELECT} ORDER BY id DESC LIMIT ?1"))
                .map_err(|e| format!("prepare task page: {e}"))?;
            let rows = statement
                .query_map(params![fetch], task_from_row)
                .map_err(|e| format!("read task page: {e}"))?;
            for row in rows {
                records.push(row.map_err(|e| format!("read task row: {e}"))?);
            }
        }
        let has_more = records.len() > limit;
        if has_more {
            records.truncate(limit);
        }
        let before_id = records.last().map(|task| task.id);
        let total: i64 = conn
            .query_row("SELECT COUNT(*) FROM tasks", [], |row| row.get(0))
            .map_err(|e| format!("count tasks: {e}"))?;
        Ok(TaskListPage {
            tasks: records,
            has_more,
            before_id,
            total,
        })
    }

    pub fn latest_task_for_sub_agent(
        &self,
        sub_agent_id: i64,
    ) -> Result<Option<TaskRecord>, String> {
        let conn = self.db.connection();
        conn.query_row(
            "SELECT id, class_id, sub_agent_id, task, title, status, session_id, provider, model, created_at, updated_at FROM tasks WHERE sub_agent_id = ?1 ORDER BY id DESC LIMIT 1",
            params![sub_agent_id],
            task_from_row,
        )
        .optional()
        .map_err(|e| format!("read latest task: {e}"))
    }

    pub fn set_task_status(&self, id: i64, status: &str) -> Result<(), String> {
        let conn = self.db.connection();
        conn.execute(
            "UPDATE tasks SET status = ?1, updated_at = ?2 WHERE id = ?3",
            params![status, now(), id],
        )
        .map_err(|e| format!("set task {id} status: {e}"))?;
        Ok(())
    }

    pub fn set_task_session(&self, id: i64, session_id: &str) -> Result<(), String> {
        let conn = self.db.connection();
        conn.execute(
            "UPDATE tasks SET session_id = ?1, updated_at = ?2 WHERE id = ?3",
            params![session_id, now(), id],
        )
        .map_err(|e| format!("set task {id} session: {e}"))?;
        Ok(())
    }

    // ----------------------------------------------------------------- drafts

    /// Return the untouched draft, or create one on its own idle instance.
    /// The lookup and both inserts share one write transaction, so concurrent
    /// callers end up with the same draft. The flag is `true` when reused.
    pub fn ensure_draft_task(
        &self,
        class_id: i64,
        title: &str,
    ) -> Result<(TaskRecord, bool), String> {
        let now = now();
        let mut conn = self.db.connection();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| format!("begin draft transaction: {e}"))?;
        let existing = tx
            .query_row(
                &format!("{TASK_SELECT} WHERE status = ?1 ORDER BY id DESC LIMIT 1"),
                params![TASK_STATUS_DRAFT],
                task_from_row,
            )
            .optional()
            .map_err(|e| format!("read draft task: {e}"))?;
        let (id, reused) = match existing {
            Some(draft) => {
                // The lead may have deleted or occupied the reserved instance.
                if !draft_instance_is_free(&tx, &draft)? {
                    tx.execute(
                        "UPDATE tasks SET class_id = ?1, sub_agent_id = ?2, updated_at = ?3 WHERE id = ?4",
                        params![class_id, insert_draft_instance(&tx, class_id, &now)?, now, draft.id],
                    )
                    .map_err(|e| format!("move draft task {}: {e}", draft.id))?;
                }
                (draft.id, true)
            }
            None => {
                let sub_agent_id = insert_draft_instance(&tx, class_id, &now)?;
                tx.execute(
                    "INSERT INTO tasks (class_id, sub_agent_id, task, title, status, session_id, provider, model, created_at, updated_at)
                     VALUES (?1, ?2, '', ?3, ?4, NULL, NULL, NULL, ?5, ?6)",
                    params![class_id, sub_agent_id, title.trim(), TASK_STATUS_DRAFT, now, now],
                )
                .map_err(|e| format!("create draft task: {e}"))?;
                (tx.last_insert_rowid(), false)
            }
        };
        let task = tx
            .query_row(
                &format!("{TASK_SELECT} WHERE id = ?1"),
                params![id],
                task_from_row,
            )
            .map_err(|e| format!("read draft task {id}: {e}"))?;
        tx.commit()
            .map_err(|e| format!("commit draft transaction: {e}"))?;
        Ok((task, reused))
    }

    /// The instance a draft starts on. A deleted or occupied instance is
    /// replaced by a fresh one so the draft never waits behind other work.
    pub fn draft_instance(&self, task: &TaskRecord, force_new: bool) -> Result<i64, String> {
        let mut conn = self.db.connection();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| format!("begin draft transaction: {e}"))?;
        if !force_new && draft_instance_is_free(&tx, task)? {
            return Ok(task.sub_agent_id);
        }
        let now = now();
        let id = insert_draft_instance(&tx, task.class_id, &now)?;
        tx.execute(
            "UPDATE tasks SET sub_agent_id = ?1, updated_at = ?2 WHERE id = ?3 AND status = ?4",
            params![id, now, task.id, TASK_STATUS_DRAFT],
        )
        .map_err(|e| format!("move draft task {}: {e}", task.id))?;
        tx.commit()
            .map_err(|e| format!("commit draft transaction: {e}"))?;
        Ok(id)
    }

    /// Whether the user created this task by hand (it began as a draft).
    pub fn is_manual_task(&self, id: i64) -> Result<bool, String> {
        self.db
            .connection()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM manual_tasks WHERE task_id = ?1)",
                params![id],
                |row| row.get(0),
            )
            .map_err(|e| format!("read task {id} origin: {e}"))
    }

    /// Whether any task of this instance was created by hand.
    pub fn has_manual_task(&self, sub_agent_id: i64) -> Result<bool, String> {
        self.db
            .connection()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM manual_tasks m JOIN tasks t ON t.id = m.task_id
                 WHERE t.sub_agent_id = ?1)",
                params![sub_agent_id],
                |row| row.get(0),
            )
            .map_err(|e| format!("read sub-agent {sub_agent_id} task origins: {e}"))
    }

    /// Atomically turn a draft into a running task and remember that the user
    /// created it. The row skips `pending`, so the dispatch queue never starts
    /// it with plain text. Returns `false` when another caller already claimed
    /// it.
    pub fn claim_draft_task(&self, id: i64, claim: &DraftClaim<'_>) -> Result<bool, String> {
        let task = claim.task.trim();
        if task.is_empty() {
            return Err("task text must not be empty".into());
        }
        let (provider, model) = match claim.model {
            Some((provider, model)) => (Some(provider.trim()), Some(model.trim())),
            None => (None, None),
        };
        let mut conn = self.db.connection();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| format!("begin draft transaction: {e}"))?;
        let changed = tx
            .execute(
                "UPDATE tasks SET sub_agent_id = ?1, task = ?2, title = ?3, status = 'running', session_id = ?4, provider = ?5, model = ?6, updated_at = ?7
                 WHERE id = ?8 AND status = ?9",
                params![
                    claim.sub_agent_id,
                    task,
                    claim.title.trim(),
                    claim.session_id,
                    provider,
                    model,
                    now(),
                    id,
                    TASK_STATUS_DRAFT
                ],
            )
            .map_err(|e| format!("claim draft task {id}: {e}"))?;
        if changed == 1 {
            tx.execute(
                "INSERT OR IGNORE INTO manual_tasks (task_id) VALUES (?1)",
                params![id],
            )
            .map_err(|e| format!("mark task {id} manual: {e}"))?;
        }
        tx.commit()
            .map_err(|e| format!("commit draft transaction: {e}"))?;
        Ok(changed == 1)
    }

    /// Undo [`Self::claim_draft_task`] after the worker failed to start.
    pub fn restore_draft_task(
        &self,
        draft: &TaskRecord,
        claimed_session: &str,
    ) -> Result<(), String> {
        let conn = self.db.connection();
        conn.execute(
            "UPDATE tasks SET task = '', title = ?1, status = ?2, session_id = NULL, provider = NULL, model = NULL, updated_at = ?3
             WHERE id = ?4 AND session_id = ?5",
            params![draft.title, TASK_STATUS_DRAFT, now(), draft.id, claimed_session],
        )
        .map_err(|e| format!("restore draft task {}: {e}", draft.id))?;
        Ok(())
    }
}

/// Insert an idle instance named `task`, `task-2`, `task-3`, ...
fn insert_draft_instance(conn: &Connection, class_id: i64, now: &str) -> Result<i64, String> {
    let mut suffix = 1u64;
    loop {
        let name = if suffix == 1 {
            DRAFT_AGENT_BASE.to_string()
        } else {
            format!("{DRAFT_AGENT_BASE}-{suffix}")
        };
        let inserted = conn
            .execute(
                "INSERT OR IGNORE INTO sub_agents (class_id, name, status, created_at, updated_at) VALUES (?1, ?2, 'sleeping', ?3, ?4)",
                params![class_id, name, now, now],
            )
            .map_err(|e| format!("create sub-agent {name:?}: {e}"))?;
        if inserted == 1 {
            return Ok(conn.last_insert_rowid());
        }
        suffix += 1;
    }
}

/// Whether a draft's reserved instance still exists and holds no other work.
fn draft_instance_is_free(conn: &Connection, draft: &TaskRecord) -> Result<bool, String> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sub_agents WHERE id = ?1 AND class_id = ?2 AND status != 'working')
            AND EXISTS(SELECT 1 FROM classes WHERE id = ?2)
            AND NOT EXISTS(SELECT 1 FROM tasks WHERE sub_agent_id = ?1 AND id != ?3
                AND status IN ('pending', 'running', 'waiting_user'))",
        params![draft.sub_agent_id, draft.class_id, draft.id],
        |row| row.get(0),
    )
    .map_err(|e| format!("check draft task {} instance: {e}", draft.id))
}

fn class_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ClassRecord> {
    Ok(ClassRecord {
        id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        system_prompt: row.get(3)?,
        mcp: parse_list(row.get::<_, String>(4)?),
        tools: parse_list(row.get::<_, String>(5)?),
        skills: parse_skills(row.get::<_, String>(6)?),
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
    })
}

fn sub_agent_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SubAgentRecord> {
    Ok(SubAgentRecord {
        id: row.get(0)?,
        class_id: row.get(1)?,
        name: row.get(2)?,
        status: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
    })
}

fn task_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TaskRecord> {
    Ok(TaskRecord {
        id: row.get(0)?,
        class_id: row.get(1)?,
        sub_agent_id: row.get(2)?,
        task: row.get(3)?,
        title: row.get(4)?,
        status: row.get(5)?,
        session_id: row.get(6)?,
        provider: row.get(7)?,
        model: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

fn parse_list(raw: String) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(&raw).unwrap_or_default()
}

fn parse_skills(raw: String) -> Vec<ClassSkill> {
    serde_json::from_str::<Vec<ClassSkill>>(&raw).unwrap_or_default()
}

fn json_list(list: &[String]) -> Result<String, String> {
    serde_json::to_string(list).map_err(|e| format!("serialize name list: {e}"))
}

fn json_skills(skills: &[ClassSkill]) -> Result<String, String> {
    serde_json::to_string(skills).map_err(|e| format!("serialize class skills: {e}"))
}

fn now() -> String {
    Utc::now().to_rfc3339()
}

/// Shared store handle used by the service, the orchestrator tools and the
/// worker runtime.
pub type SharedClassStore = Arc<ClassStore>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use uuid::Uuid;

    fn temp_dir() -> PathBuf {
        std::env::temp_dir().join(format!("xgrass-class-{}", Uuid::new_v4()))
    }

    fn store() -> (ClassStore, PathBuf) {
        let dir = temp_dir();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        (ClassStore::new(db), dir)
    }

    #[test]
    fn tables_exist_and_seed_runs_once() {
        let (store, dir) = store();
        let seeded = store
            .seed_default_class_if_empty(
                "worker",
                "general",
                "prompt",
                vec!["read".into()],
                vec!["fs".into()],
                vec![ClassSkill {
                    name: "review".into(),
                    description: "Review code".into(),
                    content: "body".into(),
                }],
            )
            .unwrap()
            .expect("seeded");
        assert_eq!(seeded.name, "worker");
        assert_eq!(seeded.tools, vec!["read".to_string()]);
        assert_eq!(seeded.skills[0].name, "review");
        assert!(store
            .seed_default_class_if_empty("worker", "", "", Vec::new(), Vec::new(), Vec::new())
            .unwrap()
            .is_none());
        assert_eq!(store.list_classes().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn class_crud_logs_updates_and_blocks_delete_with_instances() {
        let (store, dir) = store();
        let class = store
            .create_class(
                "worker",
                "general",
                "prompt",
                Vec::new(),
                Vec::new(),
                Vec::new(),
            )
            .unwrap();
        let updated = store
            .update_class(
                class.id,
                ClassPatch {
                    description: Some("changed".into()),
                    tools: Some(vec!["read".into()]),
                    ..ClassPatch::default()
                },
            )
            .unwrap();
        assert_eq!(updated.description, "changed");
        let log = store
            .log_class_update(class.id, 0, "lead edited tools")
            .unwrap();
        assert_eq!(log.sub_agent_id, 0);
        assert_eq!(store.list_class_updates(class.id).unwrap().len(), 1);

        let instance = store.create_sub_agent(class.id, "agent-1").unwrap();
        assert_eq!(instance.status, "sleeping");
        assert_eq!(store.count_sub_agents_for_class(class.id).unwrap(), 1);
        assert!(store.delete_class(class.id).is_err());
        store.delete_sub_agent(instance.id).unwrap();
        store.delete_class(class.id).unwrap();
        assert!(store.list_classes().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sub_agent_names_and_tasks_round_trip() {
        let (store, dir) = store();
        let class = store
            .create_class("worker", "", "", Vec::new(), Vec::new(), Vec::new())
            .unwrap();
        let instance = store.create_sub_agent(class.id, "agent-1").unwrap();
        assert!(store.create_sub_agent(class.id, "lead").is_err());
        assert!(store.create_sub_agent(class.id, "agent-1").is_err());
        let renamed = store.update_sub_agent_name(instance.id, "writer").unwrap();
        assert_eq!(renamed.name, "writer");

        let task = store
            .create_task(
                class.id,
                instance.id,
                "write the report",
                Some(("test", "good-model")),
            )
            .unwrap();
        assert_eq!(task.status, "pending");
        assert!(task.session_id.is_none());
        assert_eq!(task.title, "");
        assert_eq!(task.provider.as_deref(), Some("test"));
        assert_eq!(task.model.as_deref(), Some("good-model"));
        store.set_task_session(task.id, "session-1").unwrap();
        store.set_task_status(task.id, "running").unwrap();
        let latest = store
            .latest_task_for_sub_agent(instance.id)
            .unwrap()
            .unwrap();
        assert_eq!(latest.status, "running");
        assert_eq!(latest.session_id.as_deref(), Some("session-1"));
        let pending = store
            .list_tasks(TaskFilter {
                sub_agent_id: Some(instance.id),
                status: Some("pending".into()),
                limit: None,
            })
            .unwrap();
        assert!(pending.is_empty());
        let titled = store
            .create_task_with_handoff(
                class.id,
                instance.id,
                "in snake.html 原地修改",
                None,
                None,
                "修改贪吃蛇",
            )
            .unwrap();
        assert_eq!(titled.title, "修改贪吃蛇");
        assert_eq!(store.get_task(titled.id).unwrap().title, "修改贪吃蛇");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_draft_is_claimed_once_and_can_be_restored() {
        let (store, dir) = store();
        let class = store
            .create_class("worker", "", "", Vec::new(), Vec::new(), Vec::new())
            .unwrap();
        let (draft, reused) = store.ensure_draft_task(class.id, "新任务").unwrap();
        assert!(!reused && draft.is_draft());
        assert!(!store.update_pending_task(draft.id, "x").unwrap());
        let claim = DraftClaim {
            sub_agent_id: draft.sub_agent_id,
            task: "write",
            title: "Write",
            session_id: "s1",
            model: Some(("p", "m")),
        };
        assert!(store.claim_draft_task(draft.id, &claim).unwrap());
        assert!(!store.claim_draft_task(draft.id, &claim).unwrap());
        let claimed = store.get_task(draft.id).unwrap();
        assert_eq!(claimed.status, "running");
        assert_eq!(claimed.model.as_deref(), Some("m"));
        assert!(store.is_manual_task(draft.id).unwrap());
        assert!(store.has_manual_task(draft.sub_agent_id).unwrap());

        store.restore_draft_task(&draft, "s1").unwrap();
        let restored = store.get_task(draft.id).unwrap();
        assert!(restored.is_draft());
        assert_eq!(restored.title, "新任务");
        assert_eq!(restored.task, "");
        assert!(restored.session_id.is_none() && restored.model.is_none());

        // An occupied instance is replaced when the draft is reused.
        let other = store
            .create_task(class.id, draft.sub_agent_id, "other", None)
            .unwrap();
        assert!(!store.is_manual_task(other.id).unwrap());

        // Databases from before the marker recover it once.
        store
            .db
            .connection()
            .execute_batch("DROP TABLE manual_tasks")
            .unwrap();
        let reopened = ClassStore::new(Db::open(&dir.join("xgrass.db")).unwrap());
        assert!(reopened.is_manual_task(draft.id).unwrap());
        assert!(!reopened.is_manual_task(other.id).unwrap());
        let (moved, reused) = store.ensure_draft_task(class.id, "x").unwrap();
        assert!(reused);
        assert_eq!(moved.id, draft.id);
        assert_eq!(
            store.get_sub_agent(moved.sub_agent_id).unwrap().name,
            "task-2"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn task_page_is_newest_first_and_cursors_older_rows() {
        let (store, dir) = store();
        let class = store
            .create_class("worker", "", "", Vec::new(), Vec::new(), Vec::new())
            .unwrap();
        let instance = store.create_sub_agent(class.id, "agent-1").unwrap();
        let mut ids = Vec::new();
        for index in 1..=5 {
            let task = store
                .create_task(class.id, instance.id, &format!("task {index}"), None)
                .unwrap();
            ids.push(task.id);
        }
        let first = store.list_task_page(None, 2).unwrap();
        assert_eq!(
            first.tasks.iter().map(|task| task.id).collect::<Vec<_>>(),
            vec![ids[4], ids[3]]
        );
        assert!(first.has_more);
        assert_eq!(first.before_id, Some(ids[3]));
        assert_eq!(first.total, 5);

        let second = store.list_task_page(first.before_id, 2).unwrap();
        assert_eq!(
            second.tasks.iter().map(|task| task.id).collect::<Vec<_>>(),
            vec![ids[2], ids[1]]
        );
        assert!(second.has_more);
        assert_eq!(second.before_id, Some(ids[1]));

        let last = store.list_task_page(second.before_id, 2).unwrap();
        assert_eq!(
            last.tasks.iter().map(|task| task.id).collect::<Vec<_>>(),
            vec![ids[0]]
        );
        assert!(!last.has_more);
        assert_eq!(last.before_id, Some(ids[0]));
        assert_eq!(last.total, 5);

        let empty = store.list_task_page(last.before_id, 2).unwrap();
        assert!(empty.tasks.is_empty());
        assert!(!empty.has_more);
        assert_eq!(empty.before_id, None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
