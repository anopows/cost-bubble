use std::collections::HashSet;
use std::env;

use cost_bubble_core::{AppPaths, SessionEngine};
use serde_json::json;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let paths = AppPaths::system();
    let allow_network = env::var("COST_BUBBLE_NO_NETWORK").as_deref() != Ok("1");
    let mut engine = SessionEngine::new(paths, allow_network);

    let out = match args.first().map(String::as_str) {
        Some("--check-bundle") => json!({ "reader": true, "pricing": engine.check_bundle() }),
        Some("--daily-summary") => json!(engine.daily_summary()),
        Some("--timeline") if args.len() == 3 => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
            let _ = engine.daily_activity(now); // Learns the cache lifetimes.
            json!(engine.timeline(&args[1], &args[2], now))
        }
        Some("--limits") => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
            // `--limits antigravity` / `--limits copilot` are the explicit permissions the app asks for.
            engine.antigravity_allowed = args.iter().skip(1).any(|a| a == "antigravity");
            engine.copilot_allowed = args.iter().skip(1).any(|a| a == "copilot");
            let daily = engine.daily_activity(now);
            json!({ "limits": engine.limits(now), "burn": daily.burn, "totalBurn": daily.total_burn })
        }
        Some("--report") if args.len() == 2 => json!(engine.report(&args[1], "lifetime")),
        Some("--24h") if args.len() == 2 => json!(engine.report(&args[1], "24h")),
        Some("--overview") if args.len() == 2 => json!(engine.overview(&args[1], false)),
        Some("--helpers") if args.len() == 2 => json!(engine.overview(&args[1], true)),
        Some("--spend") if args.len() == 3 => json!(engine.spend(&args[1], &args[2])),
        Some("--details") if args.len() >= 3 => {
            json!(engine.details(&args[1], &args[2..]))
        }
        Some("--list") if args.len() >= 3 => {
            let extra: HashSet<String> = args[3..].iter().cloned().collect();
            json!(engine.list(&args[1], &args[2], &extra))
        }
        Some("--picker-title") if args.len() == 2 => json!(engine.picker_title(&args[1])),
        Some("--providers") => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
            let _ = engine.daily_activity(now); // Finds the model prefixes.
            json!(engine.registry().choices_with_parents(&engine.model_prefix_parents))
        },
        Some("--provider-spend") => {
            let period = args.get(1).map(String::as_str).unwrap_or("today");
            json!(engine.provider_spend(period))
        }
        Some(provider) if args.len() >= 2 => json!(engine.identity(provider, &args[1])),
        _ => json!({}),
    };
    println!("{}", out);
}
