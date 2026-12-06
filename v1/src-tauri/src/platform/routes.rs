use super::Provider;
use cost_bubble_core::{session_cost, AppPaths};
use std::collections::HashSet;
use uuid::Uuid;

pub(super) fn parse_url_route(provider: Provider, raw_url: &str) -> Option<String> {
    let url = tauri::Url::parse(raw_url).ok()?;
    let scheme = url.scheme();
    let host = url.host_str()?;
    let mut path = vec!["/"];
    path.extend(url.path_segments()?.filter(|s| !s.is_empty()));

    match provider {
        Provider::Antigravity if scheme == "https" && host == "127.0.0.1" => {
            if path.len() == 3 && path[1] == "c" {
                Uuid::parse_str(path[2]).ok().map(|u| u.to_string())
            } else if path.len() <= 1 || (path.len() == 2 && matches!(path[1], "new" | "c")) {
                Some("new".to_string())
            } else {
                None
            }
        }
        Provider::Claude
            if scheme == "https"
                && host == "claude.ai"
                && path.len() >= 2
                && matches!(path[1], "epitaxy" | "code") =>
        {
            if path.len() == 3 {
                if let Some(rest_id) = path[2].strip_prefix("local_") {
                    Uuid::parse_str(rest_id).ok().map(|u| u.to_string())
                } else if path[2] == "new" {
                    Some("new".to_string())
                } else {
                    None
                }
            } else if path.len() == 2 {
                Some("new".to_string())
            } else {
                None
            }
        }
        Provider::Codex if scheme == "app" => {
            if path.len() >= 3 && path[1] == "local" {
                Some(
                    Uuid::parse_str(path[2])
                        .ok()
                        .map(|u| u.to_string())
                        .unwrap_or_else(|| "current".to_string()),
                )
            } else {
                Some("current".to_string())
            }
        }
        _ => None,
    }
}

pub(super) fn fallback_route(provider: Provider, title: &str) -> Option<String> {
    if provider == Provider::Codex {
        return Some("current".into());
    }
    let chats = session_cost::recent_sessions(
        &AppPaths::system(),
        provider.as_str(),
        "new",
        12,
        &HashSet::new(),
    );
    let mut matches = chats.iter().filter(|chat| {
        let title = title.trim();
        !chat.title.is_empty()
            && (title == chat.title
                || title
                    .strip_prefix(&chat.title)
                    .is_some_and(|s| s.starts_with(" - ") || s.starts_with(" — ")))
    });
    let matched = matches.next();
    if matches.next().is_none() {
        if let Some(chat) = matched {
            return if provider == Provider::Claude {
                chat.route.clone()
            } else {
                Some(chat.id.clone())
            };
        }
    }
    Some("new".into())
}
