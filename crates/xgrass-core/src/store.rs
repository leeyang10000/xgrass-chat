//! Transcript persistence. The single conversation lives in `xgrass.db` and is
//! restored into the agent on process start, so both shells resume the same
//! history.

use rpi_agent::AgentMessage;

use crate::db::Db;

pub fn load_messages(db: &Db) -> Vec<AgentMessage> {
    db.load_messages()
}

pub fn save_messages(db: &Db, messages: &[AgentMessage]) -> Result<(), String> {
    db.save_messages(messages)
}
