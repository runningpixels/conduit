//! Test helpers: a one-request HTTP server and a one-message chat request.

use crate::schema::{Message, MessagePart, MessagePartKind, MessageRole, ProviderRequest};
use std::io::{Read, Write};

/// Serves exactly one request on a free local port, answering with `reply`
/// as a `text/event-stream` body. The join handle returns the raw request
/// (request line, headers and body).
pub fn serve_once(reply: &'static str) -> (u16, std::thread::JoinHandle<String>) {
    serve_once_with("text/event-stream", reply)
}

/// [`serve_once`] with a chosen content type (`application/json` for token
/// endpoints).
pub fn serve_once_with(
    content_type: &'static str,
    reply: &'static str,
) -> (u16, std::thread::JoinHandle<String>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = std::thread::spawn(move || {
        let (mut sock, _) = listener.accept().unwrap();
        let mut raw = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let n = sock.read(&mut buf).unwrap();
            raw.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&raw).to_string();
            if let Some(end) = text.find("\r\n\r\n") {
                let len = text[..end]
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap())
                    })
                    .unwrap_or(0);
                if raw.len() >= end + 4 + len {
                    break;
                }
            }
            if n == 0 {
                break;
            }
        }
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
            reply.len()
        );
        sock.write_all(response.as_bytes()).unwrap();
        String::from_utf8_lossy(&raw).to_string()
    });
    (port, handle)
}

/// A request with one user message ("hello") for `model_id`.
pub fn user_request(model_id: &str) -> ProviderRequest {
    ProviderRequest {
        request_id: "req-test".into(),
        conversation_id: "conv-1".into(),
        model_id: model_id.into(),
        messages: vec![Message {
            id: "m1".into(),
            conversation_id: "conv-1".into(),
            role: MessageRole::User,
            author_label: None,
            provider_message_id: None,
            request_id: None,
            interrupted_at: None,
            metadata: None,
            parts: vec![MessagePart {
                id: "p1".into(),
                message_id: "m1".into(),
                index: 0,
                kind: MessagePartKind::Text,
                content: Some("hello".into()),
                mime_type: None,
                tool_call_id: None,
                artifact_id: None,
                attachment_id: None,
                blob_ref: None,
                metadata: None,
                created_at: "now".into(),
            }],
            created_at: "now".into(),
        }],
        system_prompt: None,
        developer_prompt: None,
        attachments: None,
        tool_definitions: vec![],
        generation_controls: None,
        response_format: None,
        web_search: None,
        continue_message_id: None,
    }
}
