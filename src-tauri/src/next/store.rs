//! Local persistence of Boofer Next: `<app data>/boofer-next.sqlite`.
//! Objects are stored as their contract JSON, with the columns needed to filter and sort.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::path::Path;
use std::sync::Mutex;

use super::error::NextResult;
use super::types::*;
use super::util::{clip, now_ms};

pub struct Store {
    conn: Mutex<Connection>,
}

const SCHEMA: &str = "
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS conversations (
  id TEXT PRIMARY KEY, kind TEXT NOT NULL, title TEXT NOT NULL, archived INTEGER NOT NULL,
  pinned INTEGER NOT NULL, connectors TEXT NOT NULL, external_key TEXT, run_id TEXT,
  updated_at INTEGER NOT NULL, data TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS conversations_updated ON conversations (pinned DESC, updated_at DESC);
CREATE UNIQUE INDEX IF NOT EXISTS conversations_external ON conversations (external_key) WHERE external_key IS NOT NULL;
CREATE TABLE IF NOT EXISTS messages (
  id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL, status TEXT NOT NULL, text TEXT NOT NULL, created_at INTEGER NOT NULL, data TEXT NOT NULL);
CREATE UNIQUE INDEX IF NOT EXISTS messages_seq ON messages (conversation_id, seq);
CREATE TABLE IF NOT EXISTS runs (
  id TEXT PRIMARY KEY, status TEXT NOT NULL, created_at INTEGER NOT NULL, data TEXT NOT NULL, internal TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS missions (
  id TEXT PRIMARY KEY, run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
  ord INTEGER NOT NULL, data TEXT NOT NULL, internal TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS missions_run ON missions (run_id, ord);
CREATE TABLE IF NOT EXISTS bus (
  id TEXT PRIMARY KEY, run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE, at INTEGER NOT NULL, data TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS bus_run ON bus (run_id, at);
CREATE TABLE IF NOT EXISTS approvals (
  id TEXT PRIMARY KEY, status TEXT NOT NULL, run_id TEXT, created_at INTEGER NOT NULL, data TEXT NOT NULL);
";

fn json<T: Serialize>(value: &T) -> NextResult<String> {
    Ok(serde_json::to_string(value)?)
}

fn parse<T: DeserializeOwned>(text: &str) -> NextResult<T> {
    Ok(serde_json::from_str(text)?)
}

fn enum_str<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
}

/// `%` and `_` typed by the user are searched for as themselves.
fn like_pattern(query: &str) -> String {
    let escaped = query.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    format!("%{escaped}%")
}

impl Store {
    pub fn open(path: &Path) -> NextResult<Store> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        Store::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> NextResult<Store> {
        Store::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> NextResult<Store> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(SCHEMA)?;
        Ok(Store { conn: Mutex::new(conn) })
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Connection> {
        // A panic while holding the lock leaves a usable connection: SQLite rolled back.
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ---------- key / value ----------

    pub fn kv_get<T: DeserializeOwned>(&self, key: &str) -> NextResult<Option<T>> {
        let text: Option<String> =
            self.db().query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get(0)).optional()?;
        text.map(|t| parse(&t)).transpose()
    }

    pub fn kv_set<T: Serialize>(&self, key: &str, value: &T) -> NextResult<()> {
        self.db().execute(
            "INSERT INTO kv (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, json(value)?],
        )?;
        Ok(())
    }

    // ---------- conversations ----------

    /// Saves the conversation; `busy`, `messageCount` and `lastMessagePreview` are computed on read.
    pub fn put_conversation(&self, c: &Conversation) -> NextResult<()> {
        let connectors: Vec<&str> = c.participants.iter().map(|p| p.connector_id.as_str()).collect();
        let external_key = c.source.as_ref().map(|s| format!("{}:{}", s.connector_id.as_str(), s.external_id));
        self.db().execute(
            "INSERT INTO conversations (id, kind, title, archived, pinned, connectors, external_key, run_id, updated_at, data)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(id) DO UPDATE SET kind = excluded.kind, title = excluded.title, archived = excluded.archived,
               pinned = excluded.pinned, connectors = excluded.connectors, external_key = excluded.external_key,
               run_id = excluded.run_id, updated_at = excluded.updated_at, data = excluded.data",
            params![
                c.id,
                enum_str(&c.kind),
                c.title,
                c.archived,
                c.pinned,
                format!(",{},", connectors.join(",")),
                external_key,
                c.run_id,
                c.updated_at,
                json(c)?
            ],
        )?;
        Ok(())
    }

    fn fill_counts(&self, db: &Connection, mut c: Conversation) -> NextResult<Conversation> {
        let (count, preview): (u32, Option<String>) = db.query_row(
            "SELECT (SELECT COUNT(*) FROM messages WHERE conversation_id = ?1),
                    (SELECT text FROM messages WHERE conversation_id = ?1 AND text <> '' ORDER BY seq DESC LIMIT 1)",
            [&c.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        c.message_count = count;
        c.last_message_preview = preview.map(|p| clip(&p, 140));
        c.busy = false;
        Ok(c)
    }

    pub fn get_conversation(&self, id: &str) -> NextResult<Option<Conversation>> {
        let db = self.db();
        let data: Option<String> =
            db.query_row("SELECT data FROM conversations WHERE id = ?1", [id], |r| r.get(0)).optional()?;
        match data {
            Some(text) => Ok(Some(self.fill_counts(&db, parse(&text)?)?)),
            None => Ok(None),
        }
    }

    pub fn conversation_by_external(&self, connector: ConnectorId, external_id: &str) -> NextResult<Option<String>> {
        Ok(self
            .db()
            .query_row(
                "SELECT id FROM conversations WHERE external_key = ?1",
                [format!("{}:{external_id}", connector.as_str())],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn list_conversations(&self, f: &ConversationFilter) -> NextResult<ConversationPage> {
        let limit = f.limit.unwrap_or(50).clamp(1, 200) as i64;
        let offset: i64 = f.cursor.as_deref().and_then(|c| c.parse().ok()).unwrap_or(0);
        let mut sql = String::from("SELECT data FROM conversations c WHERE 1 = 1");
        let mut args: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
        if let Some(kinds) = &f.kinds {
            let list: Vec<String> = kinds.iter().map(|k| format!("'{}'", enum_str(k))).collect();
            sql += &format!(" AND kind IN ({})", if list.is_empty() { "''".into() } else { list.join(",") });
        }
        if let Some(archived) = f.archived {
            sql += " AND archived = ?";
            args.push(Box::new(archived));
        }
        if let Some(connector) = f.connector_id {
            sql += " AND connectors LIKE ?";
            args.push(Box::new(format!("%,{},%", connector.as_str())));
        }
        if let Some(query) = f.query.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
            sql += " AND (title LIKE ? ESCAPE '\\' OR EXISTS (SELECT 1 FROM messages m WHERE m.conversation_id = c.id AND m.text LIKE ? ESCAPE '\\'))";
            args.push(Box::new(like_pattern(query)));
            args.push(Box::new(like_pattern(query)));
        }
        sql += " ORDER BY pinned DESC, updated_at DESC, id DESC LIMIT ? OFFSET ?";
        args.push(Box::new(limit + 1));
        args.push(Box::new(offset));
        let db = self.db();
        let mut stmt = db.prepare(&sql)?;
        let rows: Vec<String> = stmt
            .query_map(rusqlite::params_from_iter(args.iter().map(|a| a.as_ref())), |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        let more = rows.len() as i64 > limit;
        let mut items = Vec::new();
        for text in rows.into_iter().take(limit as usize) {
            items.push(self.fill_counts(&db, parse(&text)?)?);
        }
        Ok(ConversationPage { items, next_cursor: more.then(|| (offset + limit).to_string()) })
    }

    pub fn delete_conversation(&self, id: &str) -> NextResult<bool> {
        Ok(self.db().execute("DELETE FROM conversations WHERE id = ?1", [id])? > 0)
    }

    // ---------- messages ----------

    pub fn next_seq(&self, conversation_id: &str) -> NextResult<u32> {
        Ok(self.db().query_row(
            "SELECT COALESCE(MAX(seq), 0) + 1 FROM messages WHERE conversation_id = ?1",
            [conversation_id],
            |r| r.get(0),
        )?)
    }

    pub fn put_message(&self, m: &Message) -> NextResult<()> {
        self.db().execute(
            "INSERT INTO messages (id, conversation_id, seq, status, text, created_at, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET status = excluded.status, text = excluded.text, data = excluded.data",
            params![m.id, m.conversation_id, m.seq, enum_str(&m.status), m.text, m.created_at, json(m)?],
        )?;
        Ok(())
    }

    /// Appends a message with the next `seq`, in one step (two writers never get the same).
    pub fn append_message(&self, mut m: Message) -> NextResult<Message> {
        let db = self.db();
        m.seq = db.query_row(
            "SELECT COALESCE(MAX(seq), 0) + 1 FROM messages WHERE conversation_id = ?1",
            [&m.conversation_id],
            |r| r.get(0),
        )?;
        db.execute(
            "INSERT INTO messages (id, conversation_id, seq, status, text, created_at, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![m.id, m.conversation_id, m.seq, enum_str(&m.status), m.text, m.created_at, json(&m)?],
        )?;
        db.execute("UPDATE conversations SET updated_at = ?2 WHERE id = ?1", params![m.conversation_id, m.created_at])?;
        Ok(m)
    }

    pub fn get_message(&self, id: &str) -> NextResult<Option<Message>> {
        let text: Option<String> =
            self.db().query_row("SELECT data FROM messages WHERE id = ?1", [id], |r| r.get(0)).optional()?;
        text.map(|t| parse(&t)).transpose()
    }

    /// The last `limit` messages before `before` (a seq), oldest first, and whether older ones exist.
    pub fn list_messages(&self, conversation_id: &str, before: Option<u32>, limit: u32) -> NextResult<(Vec<Message>, bool)> {
        let limit = limit.clamp(1, 1000);
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT data FROM messages WHERE conversation_id = ?1 AND seq < ?2 ORDER BY seq DESC LIMIT ?3",
        )?;
        let rows: Vec<String> = stmt
            .query_map(params![conversation_id, before.unwrap_or(u32::MAX), limit + 1], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        let more = rows.len() as u32 > limit;
        let mut messages: Vec<Message> =
            rows.into_iter().take(limit as usize).map(|t| parse(&t)).collect::<NextResult<_>>()?;
        messages.reverse();
        Ok((messages, more))
    }

    pub fn messages_after(&self, conversation_id: &str, seq: u32) -> NextResult<Vec<Message>> {
        let db = self.db();
        let mut stmt = db.prepare("SELECT data FROM messages WHERE conversation_id = ?1 AND seq > ?2 ORDER BY seq")?;
        let rows: Vec<String> =
            stmt.query_map(params![conversation_id, seq], |r| r.get(0))?.collect::<Result<_, _>>()?;
        rows.iter().map(|t| parse(t)).collect()
    }

    pub fn search(&self, query: &str, limit: u32) -> NextResult<Vec<SearchHit>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let pattern = like_pattern(query);
        let limit = limit.clamp(1, 200);
        let db = self.db();
        let mut hits = Vec::new();
        {
            let mut stmt = db.prepare(
                "SELECT id, title, updated_at FROM conversations WHERE title LIKE ?1 ESCAPE '\\' ORDER BY updated_at DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![pattern, limit], |r| {
                Ok(SearchHit { conversation_id: r.get(0)?, message_id: None, title: r.get(1)?, snippet: r.get(1)?, at: r.get(2)? })
            })?;
            for row in rows {
                hits.push(row?);
            }
        }
        let mut stmt = db.prepare(
            "SELECT m.conversation_id, m.id, c.title, m.text, m.created_at FROM messages m JOIN conversations c ON c.id = m.conversation_id
             WHERE m.text LIKE ?1 ESCAPE '\\' ORDER BY m.created_at DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![pattern, limit], |r| {
            let text: String = r.get(3)?;
            Ok(SearchHit {
                conversation_id: r.get(0)?,
                message_id: Some(r.get(1)?),
                title: r.get(2)?,
                snippet: snippet(&text, query),
                at: r.get(4)?,
            })
        })?;
        for row in rows {
            hits.push(row?);
        }
        hits.sort_by(|a, b| b.at.cmp(&a.at));
        hits.truncate(limit as usize);
        Ok(hits)
    }

    // ---------- runs, missions, bus ----------

    pub fn put_run(&self, run: &Run, internal: &Value) -> NextResult<()> {
        self.db().execute(
            "INSERT INTO runs (id, status, created_at, data, internal) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET status = excluded.status, data = excluded.data, internal = excluded.internal",
            params![run.id, enum_str(&run.status), run.created_at, json(run)?, json(internal)?],
        )?;
        Ok(())
    }

    pub fn get_run(&self, id: &str) -> NextResult<Option<(Run, Value)>> {
        let row: Option<(String, String)> = self
            .db()
            .query_row("SELECT data, internal FROM runs WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        row.map(|(d, i)| Ok((parse(&d)?, parse(&i)?))).transpose()
    }

    pub fn list_runs(&self, filter: &RunFilter) -> NextResult<Vec<Run>> {
        let limit = filter.limit.unwrap_or(50).clamp(1, 500);
        let db = self.db();
        let mut stmt = db.prepare("SELECT data FROM runs ORDER BY created_at DESC, id DESC")?;
        let rows: Vec<String> = stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        let mut runs = Vec::new();
        for text in rows {
            let run: Run = parse(&text)?;
            if filter.status.as_ref().is_none_or(|s| s.contains(&run.status)) {
                runs.push(run);
                if runs.len() as u32 >= limit {
                    break;
                }
            }
        }
        Ok(runs)
    }

    pub fn delete_run(&self, id: &str) -> NextResult<bool> {
        Ok(self.db().execute("DELETE FROM runs WHERE id = ?1", [id])? > 0)
    }

    pub fn put_mission(&self, mission: &Mission, ord: i64, internal: &Value) -> NextResult<()> {
        self.db().execute(
            "INSERT INTO missions (id, run_id, ord, data, internal) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET data = excluded.data, internal = excluded.internal",
            params![mission.id, mission.run_id, ord, json(mission)?, json(internal)?],
        )?;
        Ok(())
    }

    pub fn list_missions(&self, run_id: &str) -> NextResult<Vec<(Mission, i64, Value)>> {
        let db = self.db();
        let mut stmt = db.prepare("SELECT data, ord, internal FROM missions WHERE run_id = ?1 ORDER BY ord, id")?;
        let rows: Vec<(String, i64, String)> =
            stmt.query_map([run_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
        rows.into_iter().map(|(d, o, i)| Ok((parse(&d)?, o, parse(&i)?))).collect()
    }

    pub fn put_bus(&self, message: &BusMessage) -> NextResult<()> {
        self.db().execute(
            "INSERT OR REPLACE INTO bus (id, run_id, at, data) VALUES (?1, ?2, ?3, ?4)",
            params![message.id, message.run_id, message.at, json(message)?],
        )?;
        Ok(())
    }

    pub fn list_bus(&self, run_id: &str, limit: u32) -> NextResult<Vec<BusMessage>> {
        let db = self.db();
        let mut stmt = db.prepare("SELECT data FROM bus WHERE run_id = ?1 ORDER BY at DESC, id DESC LIMIT ?2")?;
        let rows: Vec<String> = stmt.query_map(params![run_id, limit], |r| r.get(0))?.collect::<Result<_, _>>()?;
        let mut list: Vec<BusMessage> = rows.iter().map(|t| parse(t)).collect::<NextResult<_>>()?;
        list.reverse();
        Ok(list)
    }

    // ---------- approvals ----------

    pub fn put_approval(&self, a: &Approval) -> NextResult<()> {
        self.db().execute(
            "INSERT INTO approvals (id, status, run_id, created_at, data) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET status = excluded.status, data = excluded.data",
            params![a.id, enum_str(&a.status), a.run_id, a.created_at, json(a)?],
        )?;
        Ok(())
    }

    pub fn get_approval(&self, id: &str) -> NextResult<Option<Approval>> {
        let text: Option<String> =
            self.db().query_row("SELECT data FROM approvals WHERE id = ?1", [id], |r| r.get(0)).optional()?;
        text.map(|t| parse(&t)).transpose()
    }

    pub fn pending_approvals(&self, run_id: Option<&str>) -> NextResult<Vec<Approval>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT data FROM approvals WHERE status = 'pending' AND (?1 IS NULL OR run_id = ?1) ORDER BY created_at",
        )?;
        let rows: Vec<String> = stmt.query_map([run_id], |r| r.get(0))?.collect::<Result<_, _>>()?;
        rows.iter().map(|t| parse(t)).collect()
    }

    // ---------- start-up ----------

    /// Boofer closed while working: what was running is `interrupted`, messages that were
    /// being written are `cancelled`, approvals that waited are `expired`. Returns the run ids.
    pub fn mark_interrupted(&self) -> NextResult<Vec<String>> {
        let now = now_ms();
        let mut interrupted = Vec::new();
        for run in self.list_runs(&RunFilter { status: None, limit: Some(500) })? {
            if !matches!(run.status, RunStatus::Running | RunStatus::WaitingApproval) {
                continue;
            }
            let (mut run, internal) = self.get_run(&run.id)?.expect("listed");
            for (mut mission, ord, mi) in self.list_missions(&run.id)? {
                if matches!(mission.status, MissionStatus::Running | MissionStatus::WaitingApproval) {
                    mission.status = MissionStatus::Interrupted;
                    self.put_mission(&mission, ord, &mi)?;
                }
            }
            for agent in &mut run.agents {
                if !matches!(agent.state, SessionState::Idle | SessionState::Done | SessionState::Error) {
                    agent.state = SessionState::Interrupted;
                }
            }
            run.status = RunStatus::Interrupted;
            run.status_reason = Some("Boofer was closed during the run.".into());
            self.put_run(&run, &internal)?;
            interrupted.push(run.id);
        }
        let stale: Vec<String> = {
            let db = self.db();
            let mut stmt = db.prepare("SELECT data FROM messages WHERE status IN ('pending', 'streaming')")?;
            let rows = stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
            rows
        };
        for text in stale {
            let mut m: Message = parse(&text)?;
            m.status = MessageStatus::Cancelled;
            m.completed_at = Some(now);
            m.error = Some(super::error::BooferError::new(
                super::error::ErrorCode::Cancelled,
                "Boofer was closed while this answer was being written.",
            ));
            self.put_message(&m)?;
        }
        for mut a in self.pending_approvals(None)? {
            a.status = ApprovalStatus::Expired;
            a.decided_at = Some(now);
            self.put_approval(&a)?;
        }
        Ok(interrupted)
    }
}

/// ~160 characters around the first match, on character boundaries.
fn snippet(text: &str, query: &str) -> String {
    let lower = text.to_lowercase();
    let at = lower.find(&query.to_lowercase()).unwrap_or(0);
    let chars_before = lower[..at].chars().count();
    let start = chars_before.saturating_sub(60);
    let piece: String = text.chars().skip(start).take(160).collect();
    let piece = piece.replace('\n', " ");
    let prefix = if start > 0 { "…" } else { "" };
    let suffix = if text.chars().count() > start + 160 { "…" } else { "" };
    format!("{prefix}{}{suffix}", piece.trim())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn conversation(id: &str, title: &str) -> Conversation {
        Conversation {
            id: id.into(),
            kind: ConversationKind::Native,
            title: title.into(),
            participants: vec![Participant {
                id: "claude".into(),
                connector_id: ConnectorId::ClaudeCode,
                model: None,
                display_name: "Claude Code".into(),
                permission: PermissionMode::ReadOnly,
                external_session_id: None,
            }],
            default_participant_id: None,
            project_path: None,
            archived: false,
            pinned: false,
            source: None,
            run_id: None,
            capabilities: ConversationCapabilities { can_send: true, can_resume: true, can_export: true, can_delete: true },
            busy: false,
            message_count: 0,
            last_message_preview: None,
            created_at: 1,
            updated_at: 1,
        }
    }

    pub fn message(conv: &str, text: &str) -> Message {
        Message {
            id: super::super::util::new_id("msg"),
            conversation_id: conv.into(),
            seq: 0,
            author: MessageAuthor { kind: AuthorKind::User, participant_id: None, connector_id: None, model: None },
            text: text.into(),
            status: MessageStatus::Complete,
            mentions: vec![],
            reply_to: None,
            tools: vec![],
            usage: None,
            error: None,
            created_at: now_ms(),
            completed_at: None,
        }
    }

    #[test]
    fn conversations_round_trip_with_counts_and_paging() {
        let store = Store::open_in_memory().unwrap();
        for i in 0..5 {
            let mut c = conversation(&format!("conv_{i}"), &format!("Chat {i}"));
            c.updated_at = i;
            store.put_conversation(&c).unwrap();
        }
        let first = store.append_message(message("conv_3", "hello")).unwrap();
        let second = store.append_message(message("conv_3", "world")).unwrap();
        assert_eq!((first.seq, second.seq), (1, 2));
        let c = store.get_conversation("conv_3").unwrap().unwrap();
        assert_eq!((c.message_count, c.last_message_preview.as_deref()), (2, Some("world")));

        let filter = |cursor: Option<String>| ConversationFilter {
            kinds: None, archived: None, connector_id: None, query: None, limit: Some(2), cursor,
        };
        let page = store.list_conversations(&filter(None)).unwrap();
        assert_eq!(page.items[0].id, "conv_3"); // a new message makes it the most recent
        assert_eq!(page.items.len(), 2);
        let page2 = store.list_conversations(&filter(page.next_cursor)).unwrap();
        let page3 = store.list_conversations(&filter(page2.next_cursor)).unwrap();
        assert_eq!(page3.items.len(), 1);
        assert!(page3.next_cursor.is_none());
    }

    #[test]
    fn filters_by_kind_archive_connector_and_text() {
        let store = Store::open_in_memory().unwrap();
        let mut a = conversation("conv_a", "Login bug");
        a.archived = true;
        store.put_conversation(&a).unwrap();
        let mut b = conversation("conv_b", "Other");
        b.kind = ConversationKind::Imported;
        b.participants[0].connector_id = ConnectorId::Codex;
        store.put_conversation(&b).unwrap();
        store.append_message(message("conv_b", "the 100% sure_thing")).unwrap();
        let mut f = ConversationFilter { kinds: None, archived: Some(true), connector_id: None, query: None, limit: None, cursor: None };
        assert_eq!(store.list_conversations(&f).unwrap().items.len(), 1);
        f.archived = None;
        f.connector_id = Some(ConnectorId::Codex);
        assert_eq!(store.list_conversations(&f).unwrap().items[0].id, "conv_b");
        f.connector_id = None;
        f.query = Some("100%".into());
        assert_eq!(store.list_conversations(&f).unwrap().items[0].id, "conv_b");
        f.query = Some("1x0%".into());
        assert!(store.list_conversations(&f).unwrap().items.is_empty());
        f.query = None;
        f.kinds = Some(vec![ConversationKind::Imported]);
        assert_eq!(store.list_conversations(&f).unwrap().items.len(), 1);
        let hits = store.search("sure_thing", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].snippet.contains("sure_thing"));
        assert!(store.search("sureXthing", 10).unwrap().is_empty());
    }

    #[test]
    fn messages_page_backwards_and_deleting_cascades() {
        let store = Store::open_in_memory().unwrap();
        store.put_conversation(&conversation("conv_x", "X")).unwrap();
        for i in 0..7 {
            store.append_message(message("conv_x", &format!("m{i}"))).unwrap();
        }
        let (last, more) = store.list_messages("conv_x", None, 3).unwrap();
        assert_eq!(last.iter().map(|m| m.seq).collect::<Vec<_>>(), vec![5, 6, 7]);
        assert!(more);
        let (older, more) = store.list_messages("conv_x", Some(5), 10).unwrap();
        assert_eq!(older.len(), 4);
        assert!(!more);
        assert_eq!(store.messages_after("conv_x", 5).unwrap().len(), 2);
        assert!(store.delete_conversation("conv_x").unwrap());
        assert!(store.list_messages("conv_x", None, 10).unwrap().0.is_empty());
    }

    #[test]
    fn data_survives_reopening_the_file() {
        let dir = crate::settings::tests::TempDir::new("next-store");
        let path = dir.0.join("boofer-next.sqlite");
        {
            let store = Store::open(&path).unwrap();
            store.put_conversation(&conversation("conv_keep", "Kept")).unwrap();
            store.append_message(message("conv_keep", "still here")).unwrap();
            store.kv_set("config", &serde_json::json!({ "a": 1 })).unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(store.get_conversation("conv_keep").unwrap().unwrap().message_count, 1);
        assert_eq!(store.kv_get::<Value>("config").unwrap().unwrap()["a"], 1);
    }

    #[test]
    fn interrupted_work_is_marked_at_start() {
        let store = Store::open_in_memory().unwrap();
        store.put_conversation(&conversation("conv_i", "I")).unwrap();
        let mut m = message("conv_i", "half an ans");
        m.status = MessageStatus::Streaming;
        let m = store.append_message(m).unwrap();
        store.mark_interrupted().unwrap();
        let m = store.get_message(&m.id).unwrap().unwrap();
        assert_eq!(m.status, MessageStatus::Cancelled);
        assert_eq!(m.text, "half an ans");
    }
}
