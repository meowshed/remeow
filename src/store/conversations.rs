// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::Serialize;

use super::{
    AgentBinding, CommentAccess, Message, MessageDraft, Store, Thread, threads, transaction,
    validate_id,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConversationPreview {
    pub thread: Thread,
    pub unread: usize,
    /// The start of the first message, which is the comment itself.
    pub first: Option<String>,
    /// The newest message, when it is another one, with its agent binding.
    pub last: Option<(Option<i64>, String)>,
    /// A reply that was closed before it was sent.
    pub reply: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Conversation {
    pub thread: Thread,
    pub lines: Vec<ConversationLine>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConversationLine {
    pub message: Message,
    pub receipt: Option<ConversationReceipt>,
    pub unstructured: bool,
    pub artifacts: Vec<super::Artifact>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ConversationReceipt {
    pub delivery_id: String,
    pub message_id: i64,
    pub binding: i64,
    pub acknowledged: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    #[default]
    Unknown,
    Idle,
    Working,
    NeedsAttention,
    Offline,
}

impl Activity {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Idle => "idle",
            Self::Working => "working",
            Self::NeedsAttention => "needs_attention",
            Self::Offline => "offline",
        }
    }
}

impl std::str::FromStr for Activity {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        Ok(match value {
            "unknown" => Self::Unknown,
            "idle" => Self::Idle,
            "working" => Self::Working,
            "needs_attention" => Self::NeedsAttention,
            "offline" => Self::Offline,
            _ => anyhow::bail!("unknown agent activity"),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActivityReport {
    pub sequence: i64,
    pub state: Activity,
    pub observed_at: i64,
    pub ttl: u16,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct WorkspaceInbox {
    pub unread: usize,
    pub pending: usize,
    pub failed: usize,
    pub binding: Option<i64>,
    pub activity: Option<ObservedActivity>,
    pub notifications: Vec<super::notifications::NotificationEvidence>,
}

/// What the overview of all worktrees says about one of them.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct WorktreeOverview {
    pub inbox: WorkspaceInbox,
    pub agent: Option<crate::agent::Observation>,
    /// Comments that are saved and not sent.
    pub unsent: usize,
    /// A review is among the failed deliveries, not only messages.
    pub review_failed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct ObservedActivity {
    pub state: Activity,
    pub observed_at: i64,
    pub expires_at: i64,
    pub stale: bool,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ImportedReply {
    pub message_id: Option<i64>,
    pub replayed: bool,
}

impl Store {
    pub fn conversations(&self, session: &str) -> Result<Vec<ConversationPreview>> {
        let mut output = Vec::new();
        let mut after = 0;
        let mut unread = self.connection.prepare(
            "SELECT count(*) FROM thread_message m
             WHERE m.thread_id = ?1 AND m.agent_binding_id IS NOT NULL AND m.id >
                   coalesce((SELECT message_id FROM thread_read WHERE thread_id = ?1), 0)",
        )?;
        let mut ends = self.connection.prepare(
            "SELECT id, agent_binding_id, substr(body, 1, 400) FROM thread_message
             WHERE id IN ((SELECT min(id) FROM thread_message WHERE thread_id = ?1),
                          (SELECT max(id) FROM thread_message WHERE thread_id = ?1))
             ORDER BY id",
        )?;
        loop {
            let page = self.threads(session, after, 128)?;
            if page.is_empty() {
                break;
            }
            for thread in page {
                after = thread.id;
                let count = unread.query_row([thread.id], |row| row.get::<_, i64>(0))?;
                let mut messages = ends
                    .query_map([thread.id], |row| Ok((row.get(1)?, row.get(2)?)))?
                    .collect::<rusqlite::Result<Vec<(Option<i64>, String)>>>()?;
                let last = (messages.len() > 1).then(|| messages.pop()).flatten();
                let reply = self
                    .retained_draft(&format!("thread:{}", thread.id))?
                    .and_then(|saved| crate::app::composer::saved_text(&saved));
                output.push(ConversationPreview {
                    thread,
                    unread: usize::try_from(count)?,
                    first: messages.pop().map(|(_, body)| body),
                    last,
                    reply,
                });
            }
        }
        Ok(output)
    }

    pub fn conversation(&self, session: &str, thread: i64) -> Result<Conversation> {
        let thread = self.thread(session, thread)?;
        let messages = self.latest_thread_messages(session, thread.id, 128)?;
        let mut meta = self.connection.prepare(
            "SELECT d.binding_id, d.acknowledged,
                    EXISTS(SELECT 1 FROM provider_reply WHERE message_id = m.id)
             FROM thread_message m LEFT JOIN conversation_delivery d ON d.message_id = m.id
             WHERE m.id = ?1",
        )?;
        let mut lines = Vec::with_capacity(messages.len());
        for message in messages {
            let (binding, acknowledged, unstructured) = meta.query_row([message.id], |row| {
                Ok((
                    row.get::<_, Option<i64>>(0)?,
                    row.get::<_, Option<bool>>(1)?,
                    row.get::<_, bool>(2)?,
                ))
            })?;
            let receipt = binding.map(|binding| ConversationReceipt {
                delivery_id: chat_id(message.id),
                message_id: message.id,
                binding,
                acknowledged: acknowledged.unwrap_or(false),
            });
            lines.push(ConversationLine {
                artifacts: super::artifacts::for_message(&self.connection, message.id)?,
                message,
                receipt,
                unstructured,
            });
        }
        Ok(Conversation { thread, lines })
    }

    pub fn unread_messages(&self, session: &str) -> Result<usize> {
        unread_messages(&self.connection, session)
    }

    pub(crate) fn worktree_overview(&self, session: &str) -> Result<WorktreeOverview> {
        let inbox = self.workspace_inbox(session)?;
        let mut failed = inbox
            .notifications
            .iter()
            .filter(|entry| entry.state == "failed")
            .peekable();
        // A failure without a notification is a delivery attempt of a review.
        let review_failed = inbox.failed > 0
            && (failed.peek().is_none()
                || failed.any(|entry| !entry.delivery.starts_with("chat-")));
        let unsent = self.session(session)?.map_or(0, |session| {
            session
                .state
                .directives
                .iter()
                .filter(|entry| entry.status == super::DirectiveStatus::Open)
                .count()
        });
        Ok(WorktreeOverview {
            inbox,
            agent: self.active_agent(session)?.map(|agent| agent.observation),
            unsent,
            review_failed,
        })
    }

    pub(crate) fn workspace_inbox(&self, session: &str) -> Result<WorkspaceInbox> {
        let tx = self.connection.unchecked_transaction()?;
        let unread = unread_messages(&tx, session)?;
        let binding = tx
            .query_row(
                "SELECT binding_id FROM active_agent WHERE session_id = ?1",
                [session],
                |row| row.get::<_, i64>(0),
            )
            .optional()?;
        let Some(binding_id) = binding else {
            return Ok(WorkspaceInbox {
                unread,
                ..WorkspaceInbox::default()
            });
        };
        let activity = observation(&tx, session, binding_id)?;
        let (pending, failed) = tx.query_row(
            "SELECT (
                SELECT count(*) FROM conversation_delivery
                WHERE session_id = ?1 AND binding_id = ?2 AND acknowledged = 0
            ) + (
                SELECT count(*) FROM queued_handoff q JOIN outbox_binding b ON b.packet_id = q.packet_id
                WHERE q.session_id = ?1 AND b.binding_id = ?2 AND q.acknowledged = 0
            ), (
                SELECT count(*) FROM queued_handoff q JOIN outbox_binding b ON b.packet_id = q.packet_id
                WHERE q.acknowledged = 0 AND b.session_id = ?1 AND b.binding_id = ?2
                AND (EXISTS (SELECT 1 FROM receiver_notification n WHERE n.packet_id = q.packet_id AND n.state = 'failed')
                  OR (SELECT a.state FROM delivery_attempt a WHERE a.packet_id = q.packet_id ORDER BY a.id DESC LIMIT 1) IN ('failed', 'interrupted'))
            ) + (
                SELECT count(*) FROM conversation_delivery d JOIN receiver_notification n ON n.message_id = d.message_id
                WHERE d.session_id = ?1 AND d.binding_id = ?2 AND d.acknowledged = 0 AND n.state = 'failed'
            )",
            params![session, binding_id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )?;
        let notifications = {
            let mut query = tx.prepare(
                "SELECT q.packet_id AS delivery, n.state, n.detail, n.observed_at
                 FROM receiver_notification n JOIN queued_handoff q ON q.packet_id = n.packet_id JOIN outbox_binding b ON b.packet_id = q.packet_id
                 WHERE q.session_id = ?1 AND b.binding_id = ?2 AND q.acknowledged = 0 AND n.state != 'requested'
                 UNION ALL
                 SELECT 'chat-' || d.message_id AS delivery, n.state, n.detail, n.observed_at
                 FROM receiver_notification n JOIN conversation_delivery d ON d.message_id = n.message_id
                 WHERE d.session_id = ?1 AND d.binding_id = ?2 AND d.acknowledged = 0 AND n.state != 'requested'
                 ORDER BY observed_at DESC, delivery LIMIT 16"
            )?;
            query
                .query_map(params![session, binding_id], |row| {
                    Ok(super::notifications::NotificationEvidence {
                        delivery: row.get(0)?,
                        state: row.get(1)?,
                        detail: row.get(2)?,
                        observed_at: row.get(3)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        Ok(WorkspaceInbox {
            unread,
            pending: usize::try_from(pending)?,
            failed: usize::try_from(failed)?,
            binding,
            activity,
            notifications,
        })
    }

    pub fn retry_message(&self, session: &str, message: i64) -> Result<ConversationReceipt> {
        self.connection.query_row(
            "SELECT binding_id, acknowledged FROM conversation_delivery WHERE session_id = ?1 AND message_id = ?2",
            params![session, message], |row| {
                Ok(ConversationReceipt {
                    delivery_id: chat_id(message), message_id: message, binding: row.get(0)?, acknowledged: row.get(1)?,
                })
            },
        ).optional()?.context("message is unavailable for retry")
    }

    pub fn send_message(
        &mut self,
        session: &str,
        binding: &AgentBinding,
        thread: i64,
        draft: &MessageDraft,
    ) -> Result<ConversationReceipt> {
        self.send_message_from_draft(session, binding, thread, draft, None)
    }

    pub(crate) fn send_message_from_draft(
        &mut self,
        session: &str,
        binding: &AgentBinding,
        thread: i64,
        draft: &MessageDraft,
        retained: Option<(&str, &str)>,
    ) -> Result<ConversationReceipt> {
        let workspace_id = self.packet_workspace().workspace_id;
        let tx = transaction(&mut self.connection)?;
        let current = super::bindings::active(&tx, session, &workspace_id)?;
        ensure!(
            current.as_ref() == Some(binding),
            "active agent changed; review the target before sending"
        );
        threads::read_thread(&tx, session, thread)?;
        let message = threads::insert_message(&tx, session, thread, None, draft, false)?;
        let delivery = chat_id(message);
        tx.execute(
            "UPDATE thread_message SET delivery_id = ?1 WHERE id = ?2",
            params![delivery, message],
        )?;
        tx.execute(
            "INSERT INTO conversation_delivery (message_id, session_id, binding_id) VALUES (?1, ?2, ?3)",
            params![message, session, binding.id],
        )?;
        threads::publish(&tx, session, binding.id, message)?;
        if let Some((key, expected)) = retained {
            super::drafts::discard(&tx, key, expected)?;
        }
        tx.commit()?;
        Ok(ConversationReceipt {
            delivery_id: delivery,
            message_id: message,
            binding: binding.id,
            acknowledged: false,
        })
    }

    pub(crate) fn verify_pending_wake(
        &self,
        session: &str,
        binding: i64,
        delivery: &str,
    ) -> Result<bool> {
        if let Some(message) = parse_chat_id(delivery) {
            let receipt = self.retry_message(session, message)?;
            ensure!(
                receipt.binding == binding,
                "delivery belongs to another agent binding"
            );
            ensure!(!receipt.acknowledged, "delivery was already acknowledged");
            return Ok(true);
        }
        let receipt = self
            .queued_handoff(session, delivery)?
            .context("unknown delivery")?;
        ensure!(
            receipt.binding_id == binding,
            "delivery belongs to another agent binding"
        );
        ensure!(!receipt.acknowledged, "delivery was already acknowledged");
        Ok(false)
    }

    pub fn delivered_message(
        &self,
        access: &CommentAccess<'_>,
        delivery_id: &str,
    ) -> Result<(Message, ConversationReceipt)> {
        self.verified_agent(access.session, access.binding, access.observed)?;
        let message = parse_chat_id(delivery_id).context("provide a chat delivery ID")?;
        self.connection
            .query_row(
                &format!(
                    "SELECT {}, d.acknowledged
                     FROM conversation_delivery d JOIN thread_message m ON m.id = d.message_id
                     WHERE d.message_id = ?1 AND d.session_id = ?2 AND d.binding_id = ?3",
                    threads::MESSAGE_COLUMNS
                ),
                params![message, access.session, access.binding],
                |row| {
                    Ok((
                        threads::message_row(row, 0)?,
                        ConversationReceipt {
                            delivery_id: delivery_id.to_owned(),
                            message_id: message,
                            binding: access.binding,
                            acknowledged: row.get(7)?,
                        },
                    ))
                },
            )
            .optional()?
            .context("delivery is unavailable for this binding")
    }

    pub fn acknowledge_message(
        &mut self,
        access: &CommentAccess<'_>,
        delivery_id: &str,
    ) -> Result<ConversationReceipt> {
        self.verified_agent(access.session, access.binding, access.observed)?;
        let message =
            parse_chat_id(delivery_id).context("use the chat delivery ID from comments list")?;
        let tx = transaction(&mut self.connection)?;
        let wrote = tx.execute(
            "UPDATE conversation_delivery SET acknowledged = 1
             WHERE message_id = ?1 AND session_id = ?2 AND binding_id = ?3",
            params![message, access.session, access.binding],
        )?;
        ensure!(wrote == 1, "delivery is unavailable for this binding");
        tx.commit()?;
        Ok(ConversationReceipt {
            delivery_id: delivery_id.to_owned(),
            message_id: message,
            binding: access.binding,
            acknowledged: true,
        })
    }

    pub fn import_unstructured_reply(
        &mut self,
        access: &CommentAccess<'_>,
        delivery: &str,
        event: &str,
        body: &str,
    ) -> Result<ImportedReply> {
        validate_id(event)?;
        validate_id(delivery)?;
        ensure!(
            !body.trim().is_empty() && body.len() <= crate::packet::MAX_INSTRUCTION_BYTES,
            "response must be nonblank and within 16 KiB"
        );
        self.verify_active_agent(access.session, access.binding, access.observed)?;
        let tx = transaction(&mut self.connection)?;
        threads::require_active(&tx, access.session, access.binding)?;
        ensure!(
            owns_delivery(&tx, access.session, access.binding, delivery)?,
            "delivery is unavailable for this binding"
        );
        let previous = tx.query_row(
            "SELECT delivery_id, body, message_id FROM provider_reply WHERE session_id = ?1 AND binding_id = ?2 AND event_id = ?3",
            params![access.session, access.binding, event], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get(2)?)),
        ).optional()?;
        if let Some((before_delivery, before_body, message_id)) = previous {
            ensure!(
                before_delivery == delivery && before_body == body,
                "provider event ID already belongs to a different response"
            );
            return Ok(ImportedReply {
                message_id,
                replayed: true,
            });
        }
        let structured: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM thread_message m
                  WHERE m.session_id = ?1 AND m.agent_binding_id = ?2 AND m.delivery_id = ?3
                    AND NOT EXISTS(SELECT 1 FROM provider_reply WHERE message_id = m.id))",
            params![access.session, access.binding, delivery],
            |row| row.get(0),
        )?;
        let message_id = if structured {
            None
        } else {
            let draft = MessageDraft {
                body: body.to_owned(),
                reply_to: None,
                delivery_id: Some(delivery.to_owned()),
            };
            Some(threads::post_agent_reply(
                &tx,
                access.session,
                access.binding,
                threads::GENERAL_THREAD,
                &draft,
            )?)
        };
        tx.execute(
            "INSERT INTO provider_reply (session_id, binding_id, event_id, delivery_id, body, message_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![access.session, access.binding, event, delivery, body, message_id],
        )?;
        tx.commit()?;
        Ok(ImportedReply {
            message_id,
            replayed: false,
        })
    }

    pub fn report_agent_activity(
        &mut self,
        access: &CommentAccess<'_>,
        report: ActivityReport,
    ) -> Result<()> {
        self.report_agent_activity_detail(access, report, None)
    }

    pub fn report_agent_activity_detail(
        &mut self,
        access: &CommentAccess<'_>,
        report: ActivityReport,
        detail: Option<&str>,
    ) -> Result<()> {
        self.verify_active_agent(access.session, access.binding, access.observed)?;
        ensure!(
            detail.is_none_or(|text| !text.is_empty()
                && text.len() <= 160
                && !text.chars().any(char::is_control)),
            "activity detail must use 1–160 bytes of printable text"
        );
        let now = unix_now();
        ensure!(
            report.sequence > 0 && (1..=120).contains(&report.ttl),
            "activity needs a positive sequence and a TTL from 1 to 120 seconds"
        );
        let expires_at = report
            .observed_at
            .checked_add(i64::from(report.ttl))
            .context("invalid observation time")?;
        ensure!(
            report.observed_at <= now && expires_at > now,
            "agent activity observation is stale or in the future"
        );
        let tx = transaction(&mut self.connection)?;
        threads::require_active(&tx, access.session, access.binding)?;
        let previous = tx.query_row(
            "SELECT sequence, state, observed_at, expires_at, detail FROM provider_activity WHERE session_id = ?1 AND binding_id = ?2",
            params![access.session, access.binding], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?, row.get::<_, Option<String>>(4)?))
            },
        ).optional()?;
        if let Some((sequence, state, observed_at, expiry, previous_detail)) = previous {
            if sequence == report.sequence {
                ensure!(
                    state == report.state.name()
                        && observed_at == report.observed_at
                        && expiry == expires_at
                        && previous_detail.as_deref() == detail,
                    "conflicting agent activity sequence"
                );
                return Ok(());
            }
            ensure!(
                sequence < report.sequence && observed_at <= report.observed_at,
                "agent activity observation is out of order"
            );
        }
        tx.execute(
            "INSERT INTO provider_activity (session_id, binding_id, sequence, state, observed_at, expires_at, detail)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(session_id) DO UPDATE SET binding_id = excluded.binding_id, sequence = excluded.sequence,
             state = excluded.state, observed_at = excluded.observed_at, expires_at = excluded.expires_at, detail = excluded.detail",
            params![access.session, access.binding, report.sequence, report.state.name(), report.observed_at, expires_at, detail],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn agent_activity(&self, session: &str) -> Result<Activity> {
        let active: Option<String> = self.connection.query_row(
            "SELECT p.state FROM provider_activity p JOIN active_agent a ON a.session_id = p.session_id AND a.binding_id = p.binding_id
             WHERE p.session_id = ?1 AND p.observed_at <= ?2 AND p.expires_at > ?2",
            params![session, unix_now()], |row| row.get(0),
        ).optional()?;
        active.map_or(Ok(Activity::Unknown), |state| state.parse())
    }
}

fn unread_messages(connection: &rusqlite::Connection, session: &str) -> Result<usize> {
    let count = connection.query_row(
        "SELECT count(*) FROM thread_message m JOIN review_thread t ON t.id = m.thread_id
         LEFT JOIN thread_read r ON r.thread_id = t.id
         WHERE (t.session_id IS NULL OR t.session_id = ?1)
           AND m.agent_binding_id IS NOT NULL AND m.id > coalesce(r.message_id, 0)",
        [session],
        |row| row.get::<_, i64>(0),
    )?;
    Ok(usize::try_from(count)?)
}

fn observation(
    connection: &rusqlite::Connection,
    session: &str,
    binding: i64,
) -> Result<Option<ObservedActivity>> {
    let report = connection
        .query_row(
            "SELECT state, observed_at, expires_at, detail FROM provider_activity
         WHERE session_id = ?1 AND binding_id = ?2 AND observed_at <= ?3",
            params![session, binding, unix_now()],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                ))
            },
        )
        .optional()?;
    report
        .map(|(state, observed_at, expires_at, detail)| {
            Ok(ObservedActivity {
                state: state.parse()?,
                observed_at,
                expires_at,
                stale: expires_at <= unix_now(),
                detail,
            })
        })
        .transpose()
}

pub(super) fn owns_delivery(
    tx: &Transaction<'_>,
    session: &str,
    binding: i64,
    delivery: &str,
) -> Result<bool> {
    if let Some(message) = parse_chat_id(delivery) {
        Ok(tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM conversation_delivery WHERE message_id = ?1 AND session_id = ?2 AND binding_id = ?3)",
            params![message, session, binding], |row| row.get(0),
        )?)
    } else {
        Ok(tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM outbox_binding WHERE packet_id = ?1 AND session_id = ?2 AND binding_id = ?3)",
            params![delivery, session, binding], |row| row.get(0),
        )?)
    }
}

fn chat_id(message: i64) -> String {
    format!("chat-{message}")
}

fn parse_chat_id(delivery: &str) -> Option<i64> {
    let id = delivery.strip_prefix("chat-")?.parse().ok()?;
    (id > 0 && chat_id(id) == delivery).then_some(id)
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .try_into()
        .unwrap_or(i64::MAX)
}
