use std::convert::Infallible;

use askama::Template;
use axum::{
    extract::State,
    http::StatusCode,
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse,
    },
    Form,
};
use futures_util::stream::Stream;
use serde::Deserialize;

use crate::auth::CurrentUser;
use crate::error::AppError;
use crate::handlers::{HtmlTemplate, LayoutContext};
use crate::models::ChatMessageItem;
use crate::state::AppState;

struct ChatMsgView {
    sender_name: String,
    sender_role: String,
    body: String,
    created_at_text: String,
}

#[derive(Template)]
#[template(path = "chat/index.html")]
struct ChatIndexTemplate {
    user_name: String,
    user_role: String,
    user_role_label: String,
    is_impersonating: bool,
    impersonator_name: String,
    active_nav: String,
    messages: Vec<ChatMsgView>,
}

#[derive(Deserialize)]
pub struct SendMessageForm {
    pub body: String,
}

pub async fn index(
    cu: CurrentUser,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, AppError> {
    let raw: Vec<ChatMessageItem> = sqlx::query_as(
        r#"
        SELECT m.id, m.conversation_id, m.sender_id, u.name AS sender_name,
               u.role_code AS sender_role, m.body, m.created_at
        FROM messages m
        JOIN users u ON u.id = m.sender_id
        ORDER BY m.created_at DESC
        LIMIT 50
        "#,
    )
    .fetch_all(&state.pool)
    .await?;

    let messages = raw
        .into_iter()
        .rev()
        .map(|m| ChatMsgView {
            sender_name: m.sender_name,
            sender_role: m.sender_role,
            body: m.body,
            created_at_text: m
                .created_at
                .with_timezone(&state.config.timezone)
                .format("%H:%M")
                .to_string(),
        })
        .collect();

    let ctx = LayoutContext::from_user(&cu, "chat");
    Ok(HtmlTemplate(ChatIndexTemplate {
        user_name: ctx.user_name,
        user_role: ctx.user_role,
        user_role_label: ctx.user_role_label,
        is_impersonating: ctx.is_impersonating,
        impersonator_name: ctx.impersonator_name,
        active_nav: ctx.active_nav,
        messages,
    }))
}

pub async fn send_message(
    cu: CurrentUser,
    State(state): State<AppState>,
    Form(form): Form<SendMessageForm>,
) -> Result<StatusCode, AppError> {
    let body = form.body.trim();
    if body.is_empty() || body.len() > 2000 {
        return Err(AppError::BadRequest("Pesan harus antara 1 - 2000 karakter.".into()));
    }

    let conv_id: (i64,) = sqlx::query_as("SELECT id FROM conversations WHERE type = 'global' LIMIT 1")
        .fetch_one(&state.pool)
        .await?;

    let res = sqlx::query(
        "INSERT INTO messages (conversation_id, sender_id, body) VALUES (?, ?, ?)",
    )
    .bind(conv_id.0)
    .bind(cu.user.id)
    .bind(body)
    .execute(&state.pool)
    .await?;
    let msg_id = res.last_insert_id() as i64;
    let created_at: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT created_at FROM messages WHERE id = ?")
            .bind(msg_id)
            .fetch_one(&state.pool)
            .await?;

    let item = ChatMessageItem {
        id: msg_id,
        conversation_id: conv_id.0,
        sender_id: cu.user.id,
        sender_name: cu.user.name,
        sender_role: cu.user.role_code,
        body: body.to_string(),
        created_at,
    };
    let _ = state.chat_tx.send(item);

    Ok(StatusCode::NO_CONTENT)
}

pub async fn stream(
    _cu: CurrentUser,
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let mut rx = state.chat_tx.subscribe();
    let tz = state.config.timezone;

    let stream = async_stream::stream! {
        loop {
            match rx.recv().await {
                Ok(msg) => {
                    let time_str = msg.created_at.with_timezone(&tz).format("%H:%M").to_string();
                    let html = format!(
                        r#"<div class="bg-white rounded-xl border border-slate-200 px-4 py-2.5 max-w-2xl shadow-xs"><div class="flex items-center justify-between gap-2 text-xs"><span class="font-bold text-slate-900">{} <span class="font-normal text-blue-600">({})</span></span><span class="text-slate-400">{}</span></div><p class="text-sm text-slate-800 mt-1 whitespace-pre-wrap">{}</p></div>"#,
                        escape_html(&msg.sender_name),
                        escape_html(&msg.sender_role),
                        time_str,
                        escape_html(&msg.body)
                    );
                    yield Ok(Event::default().event("message").data(html));
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    };

    Sse::new(stream).keep_alive(KeepAlive::default())
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
