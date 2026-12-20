use super::Provider;
use cost_bubble_core::{session_cost, t3_sessions, AppPaths};
use percent_encoding::{percent_decode_str, utf8_percent_encode, NON_ALPHANUMERIC};
use std::collections::HashSet;
use uuid::Uuid;

pub(super) fn parse_url_route(provider: Provider, raw_url: &str) -> Option<String> {
    if provider == Provider::T3Code {
        let paths = AppPaths::system();
        return t3_route(
            raw_url,
            t3_sessions::environment_id(&paths).as_deref(),
            |id| t3_sessions::index(&paths).thread(id).is_some(),
        );
    }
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
    if provider == Provider::T3Code {
        return t3_title(title, &t3_sessions::index(&AppPaths::system()));
    }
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

fn t3_title(title: &str, index: &t3_sessions::Index) -> Option<String> {
    if matches!(
        title.trim().to_ascii_lowercase().as_str(),
        "" | "t3 code"
            | "t3 code (beta)"
            | "t3code"
            | "new thread"
            | "new chat"
            | "settings"
            | "usage"
    ) {
        return None;
    }
    let thread = index.by_title(title)?;
    (thread.id != "new" && t3_sessions::valid_thread_id(&thread.id)).then(|| thread.id.clone())
}

fn segment(raw: &str) -> Option<String> {
    // percent_decode_str preserves stray percent signs. Require a well-formed escape.
    if raw.len() > 3 * 512
        || raw
            .split('%')
            .skip(1)
            .any(|s| s.len() < 2 || !s.as_bytes()[..2].iter().all(u8::is_ascii_hexdigit))
    {
        return None;
    }
    let decoded = percent_decode_str(raw).decode_utf8().ok()?;
    t3_sessions::valid_thread_id(&decoded).then(|| decoded.into_owned())
}

fn t3_route(raw: &str, local: Option<&str>, known: impl Fn(&str) -> bool) -> Option<String> {
    // Match the full document prefix before URL normalization can remove dot
    // segments, empty credentials or a port. AX sometimes escapes the second #.
    let fragment = raw.strip_prefix("t3code://app/#/")?.split('?').next()?;
    let path = fragment
        .split_once("%23assistant-citation=")
        .map_or(fragment, |(p, _)| p);
    let path = path
        .split_once("#assistant-citation=")
        .map_or(path, |(p, _)| p);
    if path == "new" {
        return Some("new".into());
    }
    let (env, id) = path.split_once('/')?;
    let env = segment(env)?;
    // Prefer an exact opaque key, even if AX supplied a literal hash.
    // Only an unescaped fragment delimiter allows the legacy anchor fallback.
    if id.contains('#') && env != "draft" && Some(env.as_str()) == local {
        if let Some(exact) = segment(id).filter(|key| known(key)) {
            return Some(exact);
        }
    }
    let id = segment(id.split('#').next()?)?;
    if env == "draft" {
        return Some("new".into());
    }
    (env == local? && id != "new" && known(&id)).then_some(id)
}

fn thread_link(env: &str, id: &str) -> Option<String> {
    if !t3_sessions::valid_thread_id(env) || !t3_sessions::valid_thread_id(id) {
        return None;
    }
    const ESCAPE: &percent_encoding::AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'~');
    Some(format!(
        "t3code://threads/{}/{}",
        utf8_percent_encode(env, ESCAPE),
        utf8_percent_encode(id, ESCAPE)
    ))
}

pub(crate) fn t3_link(paths: &AppPaths, id: &str) -> Option<String> {
    let index = t3_sessions::index(paths);
    thread_link(&t3_sessions::environment_id(paths)?, &index.thread(id)?.id)
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn valid_t3_link(url: &str) -> bool {
    let Some((env, id)) = url
        .strip_prefix("t3code://threads/")
        .and_then(|s| s.split_once('/'))
    else {
        return false;
    };
    let (Some(env), Some(id)) = (segment(env), segment(id)) else {
        return false;
    };
    thread_link(&env, &id).as_deref() == Some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t3_local_fragments_and_deep_links() {
        let uuid = "00000000-0000-4000-8000-000000000001";
        for (encoded, id) in [
            (uuid, uuid),
            ("import%3Acodex%3Aone", "import:codex:one"),
            ("thread%3Adelegated-a%2520b", "thread:delegated-a%20b"),
        ] {
            for suffix in ["", "?view=1", "#next", "%23assistant-citation=123"] {
                let raw = format!("t3code://app/#/local%3A1/{encoded}{suffix}");
                assert_eq!(
                    t3_route(&raw, Some("local:1"), |key| key == id).as_deref(),
                    Some(id)
                );
                assert!(t3_route(&raw, Some("remote"), |_| true).is_none());
                assert!(t3_route(&raw, Some("local:1"), |_| false).is_none());
            }
            let link = thread_link("local:1", id).unwrap();
            assert_eq!(link, format!("t3code://threads/local%3A1/{encoded}"));
            assert!(valid_t3_link(&link));
        }
        for path in ["draft/temp%3A1", "new"] {
            assert_eq!(
                t3_route(&format!("t3code://app/#/{path}"), None, |_| false).as_deref(),
                Some("new")
            );
        }
        for url in [
            "https://app/#/new",
            "t3code://user@app/#/new",
            "t3code://app:8/#/new",
            "t3code://app/other/#/new",
            "t3code://other/#/new",
            "t3code://app/#/settings",
            "t3code://app/#/usage",
            "t3code://app/#/draft/",
            "t3code://app/#/local/%xx",
            "t3code://app/#/local/%FF",
            "t3code://app/#/local/%2f",
            "t3code://app/#/local/a/b",
        ] {
            assert!(t3_route(url, Some("local"), |_| true).is_none());
        }
        for bad in [
            "e/", "/id", "e/a/b", "e/a?b", "e/a#b", "e/%00", "e/%2F", "e/..", "e/%",
        ] {
            assert!(!valid_t3_link(&format!("t3code://threads/{bad}")));
        }
    }

    #[test]
    fn t3_opaque_hashes_do_not_select_a_known_prefix() {
        for (raw, expected) in [
            ("abc%23def", "abc#def"),
            ("abc#def", "abc#def"),
            ("abc%23assistant-citation=1", "abc"),
            ("abc%23def%23assistant-citation=2", "abc#def"),
            ("abc%2523def%23assistant-citation=3", "abc%23def"),
        ] {
            let url = format!("t3code://app/#/local/{raw}");
            assert_eq!(
                t3_route(&url, Some("local"), |_| true).as_deref(),
                Some(expected)
            );
        }
        assert!(
            t3_route("t3code://app/#/local/abc%23def", Some("local"), |id| id
                == "abc")
            .is_none()
        );
    }

    #[test]
    fn t3_titles_require_one_specific_match() {
        let mut index = t3_sessions::Index::default();
        let thread = |id: &str, title: &str| t3_sessions::Thread {
            id: id.into(),
            title: title.into(),
            project_title: Some("Project".into()),
            updated: None,
            imported: false,
            archived: false,
            active_provider_thread_id: None,
        };
        index.threads.insert("a".into(), thread("a", "Fix"));
        index
            .threads
            .insert("b".into(), thread("b", "T3 Code (Beta)"));
        assert_eq!(t3_title("Project / Fix", &index).as_deref(), Some("a"));
        assert!(t3_title("T3 Code (Beta)", &index).is_none());
        assert!(t3_title("Unknown", &index).is_none());
        index.threads.insert("c".into(), thread("c", "Fix"));
        assert!(t3_title("Fix", &index).is_none());
    }
}
