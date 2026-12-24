// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use super::Store;

pub(crate) struct Ticket {
    id: i64,
    generation: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct NotificationEvidence {
    pub delivery: String,
    pub state: String,
    pub detail: Option<String>,
    pub observed_at: i64,
}

impl Store {
    /// A native host notification is distinct from queue publication and pickup.
    /// Only the exact previously published, still-unacknowledged recipient qualifies.
    pub(crate) fn begin_notification(
        &self,
        session: &str,
        binding: i64,
        delivery: &str,
        chat: bool,
    ) -> Result<Option<Ticket>> {
        let row: Option<(i64, i64)> = if chat {
            let message: i64 = delivery
                .strip_prefix("chat-")
                .context("invalid chat delivery")?
                .parse()?;
            self.connection.query_row(
                "INSERT INTO receiver_notification (message_id, generation, state, observed_at)
                 SELECT message_id, 1, 'sending', unixepoch() FROM conversation_delivery
                 WHERE session_id = ?1 AND binding_id = ?2 AND message_id = ?3 AND acknowledged = 0
                 ON CONFLICT(message_id) DO UPDATE SET generation = generation + 1, state = 'sending', detail = NULL, observed_at = unixepoch()
                 RETURNING id, generation", params![session, binding, message], |row| Ok((row.get(0)?, row.get(1)?)),
            ).optional()?
        } else {
            self.connection.query_row(
                "INSERT INTO receiver_notification (packet_id, generation, state, observed_at)
                 SELECT q.packet_id, 1, 'sending', unixepoch() FROM queued_handoff q JOIN outbox_binding b ON b.packet_id = q.packet_id
                 WHERE q.session_id = ?1 AND b.binding_id = ?2 AND q.packet_id = ?3 AND q.acknowledged = 0
                 ON CONFLICT(packet_id) DO UPDATE SET generation = generation + 1, state = 'sending', detail = NULL, observed_at = unixepoch()
                 RETURNING id, generation", params![session, binding, delivery], |row| Ok((row.get(0)?, row.get(1)?)),
            ).optional()?
        };
        Ok(row.map(|(id, generation)| Ticket { id, generation }))
    }

    pub(crate) fn finish_notification(&self, ticket: Ticket, failure: Option<&str>) -> Result<()> {
        let state = if failure.is_some() {
            "failed"
        } else {
            "requested"
        };
        let detail = failure.map(|message| message.chars().take(2048).collect::<String>());
        self.connection.execute(
            "UPDATE receiver_notification SET state = ?1, detail = ?2, observed_at = unixepoch()
             WHERE id = ?3 AND generation = ?4 AND state = 'sending'",
            params![state, detail, ticket.id, ticket.generation],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        agent::Observation,
        store::{CommentAccess, GENERAL_THREAD, MessageDraft, Retention},
        vcs::{VcsBackend, directory::DirectoryBackend},
    };

    #[test]
    fn notifications_are_durable_scoped_and_latest_attempt_wins_until_acknowledgement() {
        let area = tempfile::tempdir().unwrap();
        let root = area.path().join("work");
        std::fs::create_dir(&root).unwrap();
        let workspace = DirectoryBackend.discover(&root).unwrap().unwrap();
        let state = area.path().join("state");
        let mut store = Store::open_in(&state, &workspace, Retention::default()).unwrap();
        let baseline = DirectoryBackend.resolve_base(&workspace, "HEAD").unwrap();
        store.open_session("default", &baseline).unwrap();
        let observation = Observation::read(serde_json::to_vec(&serde_json::json!({
            "version": 1, "adapter": "fixture", "provider": "fixture", "instance": "one", "label": "Fixture agent", "workspace": workspace.root,
            "target": {"id": "fixture", "kind": "pane", "fields": {"pane": "%1"}}
        })).unwrap().as_slice()).unwrap();
        let binding = store.connect_agent("default", &observation).unwrap();
        let receipt = store
            .send_message(
                "default",
                &binding,
                GENERAL_THREAD,
                &MessageDraft {
                    body: "message".into(),
                    reply_to: None,
                    delivery_id: None,
                },
            )
            .unwrap();
        let wrong = store
            .begin_notification("default", binding.id + 1, &receipt.delivery_id, true)
            .unwrap();
        assert!(wrong.is_none());
        let first = store
            .begin_notification("default", binding.id, &receipt.delivery_id, true)
            .unwrap()
            .unwrap();
        let second = store
            .begin_notification("default", binding.id, &receipt.delivery_id, true)
            .unwrap()
            .unwrap();
        store
            .finish_notification(second, Some("permission pending"))
            .unwrap();
        store.finish_notification(first, None).unwrap();
        drop(store);
        let mut store = Store::open_in(&state, &workspace, Retention::default()).unwrap();
        let inbox = store.workspace_inbox("default").unwrap();
        assert_eq!((inbox.pending, inbox.failed), (1, 1));
        assert_eq!(
            inbox.notifications[0].detail.as_deref(),
            Some("permission pending")
        );
        let third = store
            .begin_notification("default", binding.id, &receipt.delivery_id, true)
            .unwrap()
            .unwrap();
        assert_eq!(
            store.workspace_inbox("default").unwrap().notifications[0].state,
            "sending"
        );
        store
            .finish_notification(third, Some("retry failed"))
            .unwrap();
        let access = CommentAccess {
            session: "default",
            binding: binding.id,
            observed: &observation,
        };
        store
            .acknowledge_message(&access, &receipt.delivery_id)
            .unwrap();
        let inbox = store.workspace_inbox("default").unwrap();
        assert_eq!((inbox.pending, inbox.failed), (0, 0));
        assert!(inbox.notifications.is_empty());
        assert!(
            store
                .begin_notification("default", binding.id, &receipt.delivery_id, true)
                .unwrap()
                .is_none()
        );
    }
}
