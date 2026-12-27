//! One explicit shared-allowance reading via the signed-in desktop app.
//! No shell, profile credentials, chat identifiers or conversation content.
use serde::Serialize;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

fn cli() -> Option<&'static Path> {
    [
        "/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex",
        "/Applications/Codex.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex",
    ]
    .into_iter()
    .map(Path::new)
    .find(|p| p.is_file())
}

pub fn available() -> bool {
    std::env::var_os("COST_BUBBLE_NO_NETWORK").is_none() && cli().is_some()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    observed_at: f64,
    local_spend: Option<f64>,
    plan: String,
    windows: Vec<Window>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    minutes: u64,
    used: f64,
    baseline: Option<f64>,
    resets_at: Option<i64>,
}

fn sample(reply: &Value, now: i64) -> Option<Sample> {
    let limits = &reply["result"]["rateLimits"];
    if !matches!(limits["limitId"].as_str(), None | Some("codex")) {
        return None;
    }
    let mut windows = Vec::new();
    for slot in ["primary", "secondary"] {
        let raw = &limits[slot];
        if raw.is_null() {
            continue;
        }
        let minutes = raw["windowDurationMins"].as_u64()?;
        let used = raw["usedPercent"].as_f64()?;
        let resets_at = raw["resetsAt"].as_i64();
        if minutes == 0
            || !(0.0..=100.0).contains(&used)
            || resets_at.is_some_and(|t| t <= now)
            || windows.iter().any(|w: &Window| w.minutes == minutes)
        {
            return None;
        }
        windows.push(Window {
            minutes,
            used,
            baseline: None,
            resets_at,
        });
    }
    windows.sort_by_key(|w| w.minutes);
    (!windows.is_empty()).then(|| Sample {
        observed_at: now as f64,
        local_spend: Some(0.0),
        plan: limits["planType"].as_str().unwrap_or_default().to_owned(),
        windows,
    })
}

fn exchange(mut input: impl Write, output: impl Read) -> Option<Sample> {
    let init = json!({"id":1, "method":"initialize", "params":{"clientInfo":{
        "name":"cost_bubble", "title":"Cost Bubble", "version":env!("CARGO_PKG_VERSION")
    }}});
    writeln!(input, "{init}").ok()?;
    input.flush().ok()?;
    let mut expected = 1;
    for line in BufReader::new(output.take(1024 * 1024)).lines() {
        let reply: Value = serde_json::from_str(&line.ok()?).ok()?;
        if reply["id"].as_u64() != Some(expected) || reply.get("method").is_some() {
            continue;
        }
        if reply.get("error").is_some() {
            return None;
        }
        if expected == 2 {
            return sample(&reply, chrono::Utc::now().timestamp());
        }
        let ready = json!({"method":"initialized"});
        let query = json!({"id":2, "method":"account/rateLimits/read",
            "params":{"excludeResetCreditDetails":true}});
        writeln!(input, "{ready}\n{query}").ok()?;
        input.flush().ok()?;
        expected = 2;
    }
    None
}

fn read() -> Option<Sample> {
    if !available() {
        return None;
    }
    let mut child = Command::new(cli()?)
        .args(["app-server", "--stdio"])
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(exchange(input, output));
    });
    let result = rx.recv_timeout(Duration::from_secs(12));
    let _ = child.kill();
    let _ = child.wait();
    result.ok().flatten()
}

impl Sample {
    fn attach_local(&mut self, engine: &cost_bubble_core::SessionEngine, since: Option<f64>) {
        if let Some(start) = since {
            self.local_spend = engine.codex_session_spend(start, self.observed_at);
        } else {
            for w in &mut self.windows {
                w.baseline = engine.codex_baseline(
                    &self.plan,
                    w.minutes,
                    w.resets_at,
                    w.used,
                    self.observed_at,
                );
            }
        }
    }
}

#[tauri::command]
pub async fn chatgpt_quota(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, crate::SharedController>,
    since: Option<f64>,
) -> Result<Sample, ()> {
    if window.label() != "tray" {
        return Err(());
    }
    let engine = state.0.lock().map_err(|_| ())?.engine.clone();
    tauri::async_runtime::spawn_blocking(move || {
        // Don't hold the shared reader while waiting for the CLI or network.
        let mut sample = read()?;
        sample.observed_at = chrono::Utc::now().timestamp_millis() as f64 / 1000.;
        crate::controller::read_engine(&engine, |engine| {
            sample.attach_local(engine, since);
            sample
        })
    })
    .await
    .ok()
    .flatten()
    .ok_or(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_requests_the_account_allowance() {
        let mut sent = Vec::new();
        let replies = concat!(
            "{\"id\":1,\"result\":{}}\n",
            "{\"method\":\"account/updated\"}\n",
            r#"{"id":2,"result":{"rateLimits":{"limitId":"codex","planType":"pro","primary":{"windowDurationMins":10080,"usedPercent":21,"resetsAt":4102444800}}}}"#
        );
        let reading = exchange(&mut sent, replies.as_bytes()).unwrap();
        assert_eq!(reading.windows.len(), 1);
        assert_eq!(reading.windows[0].used, 21.);
        let requests = sent
            .lines()
            .map(|l| serde_json::from_str::<Value>(&l.unwrap()).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(requests.len(), 3);
        assert_eq!(requests[2]["method"], "account/rateLimits/read");
        assert_eq!(
            requests[2]["params"],
            json!({"excludeResetCreditDetails":true})
        );
    }

    #[test]
    fn refuses_unrelated_or_invalid_readings() {
        let mut reply = json!({"result":{"rateLimits":{"primary":{"usedPercent":7,
            "windowDurationMins":300,"resetsAt":101},"secondary":{"usedPercent":4,
            "windowDurationMins":10080,"resetsAt":102}}}});
        assert_eq!(sample(&reply, 100).unwrap().windows.len(), 2);
        assert!(sample(&reply, 101).is_none());
        reply["result"]["rateLimits"]["limitId"] = json!("other");
        assert!(sample(&reply, 100).is_none());
        reply["result"]["rateLimits"]["limitId"] = json!("codex");
        reply["result"]["rateLimits"]["secondary"]["usedPercent"] = json!(102);
        assert!(sample(&reply, 100).is_none());
        assert!(sample(&json!({}), 100).is_none());
    }

    #[test]
    #[ignore = "uses the signed-in ChatGPT desktop CLI to read the account allowance"]
    fn live_chatgpt_quota() {
        let mut sample = read().expect("No shared quota reading");
        let engine =
            cost_bubble_core::SessionEngine::new(cost_bubble_core::AppPaths::system(), false);
        sample.attach_local(&engine, None);
        assert!(!sample.windows.is_empty());
        eprintln!(
            "Windows with a baseline: {}",
            sample
                .windows
                .iter()
                .filter(|w| w.baseline.is_some())
                .count()
        );
        sample.attach_local(&engine, Some(sample.observed_at - 600.));
        eprintln!(
            "Priced local overlap in the last ten minutes: {}",
            sample.local_spend.is_some_and(|v| v > 0.)
        );
    }
}
