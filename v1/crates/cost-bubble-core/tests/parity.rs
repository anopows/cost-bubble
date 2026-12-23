use std::collections::HashMap;
use std::fs;

use cost_bubble_core::local_usage::{
    self, build_hourly_buckets, classify_call_driver, scan_claude_file, scan_codex_file,
    select_top_drivers, CallRecord, SessionHelper, SpendDetail, TokenDetail, Usage,
};
use cost_bubble_core::presentation::{
    self, compact_chats, formatted_compact_cost, formatted_compact_tokens, formatted_cost,
    inline_tokens, merge_helpers, review_row, row_opacity, subagent_rows, token_badge_text,
    token_fill, token_tone, BreakdownMetric, CostBreakdown, TokenTone,
};
use cost_bubble_core::pricing;
use cost_bubble_core::{AppPaths, RecentChat};
use serde_json::json;
use tempfile::TempDir;

#[test]
fn bundled_snapshot_loads_and_prices_core_models() {
    let cat = pricing::load_bundled_snapshot();
    assert!(!cat.is_empty());
    assert!(pricing::lookup(Some("claude-opus-4-6"), &cat).is_some());
    assert!(pricing::lookup(Some("claude-opus-4.6"), &cat).is_some());
    assert!(pricing::lookup(Some("gpt-5"), &cat).is_some());
    assert!(pricing::lookup(Some("gemini-2.5-pro"), &cat).is_some());
}

#[test]
fn bundled_astra_63_prices_standard_and_fast_across_context_boundary() {
    // https://developers.openai.com/api/docs/models/gpt-6.3-astra
    let cat = pricing::load_bundled_snapshot();
    let model = Some("gpt-6.3-astra");
    for (speed, factor) in [("standard", 1.0), ("fast", 2.0)] {
        // Cached input and cache writes both count toward the 272k threshold.
        for (input, fresh, cached, output) in [
            (100_000, 0.8 + 0.02, 0.068, 0.04),
            (100_001, 1.600016 + 0.04, 0.136, 0.06),
        ] {
            let (_, unc, cr, out) =
                pricing::cost_split(model, input, 1_000, 170_000, 2_000, 0, speed, &cat).unwrap();
            assert!((unc - factor * fresh).abs() < 1e-9);
            assert!((cr - factor * cached).abs() < 1e-9);
            assert!((out - factor * output).abs() < 1e-9);
        }
    }
    assert!(pricing::cost(model, 1, 1, 0, 0, 0, "ultrafast", &cat).is_none());
}

#[test]
fn litellm_parsing_tiers_and_cache_rates() {
    let raw = json!({
        "sample_spec": {"input_cost_per_token": 1.0},
        "openai/gpt-test": {
            "input_cost_per_token": 0.00001,
            "output_cost_per_token": 0.00003,
            "cache_read_input_token_cost": 0.000002,
            "input_cost_per_token_priority": 0.00002,
            "input_cost_per_token_above_200k_tokens": 0.00002,
            "output_cost_per_token_above_200k_tokens": 0.00006,
            "cache_read_input_token_cost_above_200k_tokens": 0.000004
        }
    });
    let cat = pricing::parse_litellm(&raw);
    let entry = pricing::lookup(Some("gpt-test"), &cat).expect("bare alias");
    assert_eq!(entry.fast, Some(2.0));
    let tier = pricing::model_tier_info(Some("gpt-test"), &cat).unwrap();
    assert_eq!(tier.threshold, 200_000);
    assert_eq!(tier.multiplier, Some(2.0));

    // Below tier, standard
    let (tot, unc, cac, out) =
        pricing::cost_split(Some("gpt-test"), 50_000, 10_000, 50_000, 0, 0, "standard", &cat)
            .unwrap();
    assert!((unc - 0.50).abs() < 1e-9);
    assert!((cac - 0.10).abs() < 1e-9);
    assert!((out - 0.30).abs() < 1e-9);
    assert!((tot - 0.90).abs() < 1e-9);

    // Above 200k tier, fast (2x tier * 2x fast = 4x base)
    let (tot_hi, _, _, _) =
        pricing::cost_split(Some("gpt-test"), 150_000, 10_000, 100_000, 0, 0, "fast", &cat)
            .unwrap();
    let expected = 2.0 * (150_000.0 * 0.00002 + 100_000.0 * 0.000004 + 10_000.0 * 0.00006);
    assert!((tot_hi - expected).abs() < 1e-9);

    // Cache-miss overhead
    let ov = pricing::cache_miss_overhead(Some("gpt-test"), 100_000, 0, 0, 0, "standard", &cat);
    assert!((ov - (100_000.0 * (0.00001 - 0.000002))).abs() < 1e-9);
}

#[test]
fn codex_and_claude_jsonl_scanning_dedupe() {
    let dir = TempDir::new().unwrap();
    let codex_file = dir.path().join("rollout-2026-01-01-00000000-0000-4000-8000-000000000001.jsonl");
    fs::write(
        &codex_file,
        concat!(
            r#"{"type":"session_meta","payload":{"id":"00000000-0000-4000-8000-000000000001"}}"#, "\n",
            r#"{"type":"turn_context","payload":{"model":"gpt-5","service_tier":"fast"}}"#, "\n",
            r#"{"type":"token_usage_record","timestamp":"2026-01-01T10:00:00Z","payload":{"response_id":"r1","usage":{"input_tokens":1000,"cached_input_tokens":400,"output_tokens":200}}}"#, "\n",
            r#"{"type":"token_usage_record","timestamp":"2026-01-01T10:00:00Z","payload":{"response_id":"r1","usage":{"input_tokens":1000,"cached_input_tokens":400,"output_tokens":200}}}"#, "\n",
            r#"{"type":"event_msg","timestamp":"2026-01-01T10:00:01Z","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":1000,"cached_input_tokens":400,"output_tokens":200}}}}"#, "\n",
        ),
    )
    .unwrap();
    let (sid, calls) = scan_codex_file(&codex_file, None, None).unwrap();
    assert_eq!(sid.as_deref(), Some("00000000-0000-4000-8000-000000000001"));
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].input, 600);
    assert_eq!(calls[0].cr, 400);
    assert_eq!(calls[0].output, 200);
    assert_eq!(calls[0].speed, "fast");

    // Claude streaming dedupe + tool_result stays in same turn
    let claude_file = dir.path().join("sess.jsonl");
    fs::write(
        &claude_file,
        concat!(
            r#"{"type":"user","uuid":"u1","message":{"content":"hi"}}"#, "\n",
            r#"{"type":"assistant","requestId":"req1","timestamp":"2026-01-01T10:00:00Z","message":{"model":"claude-sonnet-4-5","usage":{"input_tokens":100,"output_tokens":10,"cache_read_input_tokens":500}}}"#, "\n",
            r#"{"type":"assistant","requestId":"req1","timestamp":"2026-01-01T10:00:01Z","message":{"model":"claude-sonnet-4-5","usage":{"input_tokens":100,"output_tokens":40,"cache_read_input_tokens":500}}}"#, "\n",
            r#"{"type":"user","uuid":"u2","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]}}"#, "\n",
            r#"{"type":"assistant","requestId":"req2","timestamp":"2026-01-01T10:00:02Z","message":{"model":"claude-sonnet-4-5","usage":{"input_tokens":50,"output_tokens":20,"cache_read_input_tokens":600}}}"#, "\n",
        ),
    )
    .unwrap();
    let c_calls = scan_claude_file(&claude_file, None, false).unwrap();
    assert_eq!(c_calls.len(), 2);
    assert_eq!(c_calls[0].output, 40);
    assert_eq!(c_calls[0].turn, Some(1));
    assert_eq!(c_calls[1].turn, Some(1));
}

#[test]
fn presentation_decay_bands_helpers_and_breakdown_match_swift_tests() {
    let clock = 1000.0;
    let chat = |id: &str| RecentChat {
        id: id.to_string(),
        title: id.to_string(),
        updated: Some(clock),
        route: None,
    };
    let decode = |s: &str| -> SpendDetail { serde_json::from_str(s).unwrap() };

    let mut samples = HashMap::new();
    samples.insert("old", decode(r#"{"recent":[[400,2.0]]}"#));
    samples.insert("hot", decode(r#"{"recent":[[975,0.60],[995,0.20]]}"#));
    samples.insert("warm", decode(r#"{"recent":[[980,0.30]]}"#));
    samples.insert("tiny", decode(r#"{"recent":[[999,0.01]]}"#));
    samples.insert("unpriced", decode("{}"));

    let candidates: Vec<_> = ["old", "tiny", "unpriced", "warm", "hot"]
        .into_iter()
        .map(chat)
        .collect();
    let compact: Vec<_> = compact_chats(&candidates, clock, |id| samples.get(id))
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(compact, vec!["hot", "warm"]);
    assert!(compact_chats(&candidates, clock + 600.0, |id| samples.get(id)).is_empty());

    assert_eq!(row_opacity(true, false, 0.0, false), 1.0);
    let op_low = row_opacity(false, false, 0.16, false);
    let op_high = row_opacity(false, false, 1.2, false);
    assert!(op_low >= 0.38 && op_high > op_low && op_high <= 0.90);

    // 5-band token colors & fill
    assert_eq!(token_tone(Some(25_000)), TokenTone::Mint);
    assert_eq!(token_badge_text(Some(25_000)), "0–50k");
    assert_eq!(token_tone(Some(75_000)), TokenTone::Cyan);
    assert_eq!(token_badge_text(Some(75_000)), "50–100k");
    assert_eq!(token_tone(Some(150_000)), TokenTone::Yellow);
    assert_eq!(token_badge_text(Some(150_000)), "100–200k");
    assert_eq!(token_tone(Some(250_000)), TokenTone::Orange);
    assert_eq!(token_badge_text(Some(250_000)), "200–300k");
    assert_eq!(token_tone(Some(350_000)), TokenTone::Red);
    assert_eq!(token_badge_text(Some(350_000)), "300k+");
    assert!((token_fill(Some(50_000)).unwrap() - 0.25).abs() < 1e-6);
    assert!((token_fill(Some(100_000)).unwrap() - 0.50).abs() < 1e-6);
    assert!((token_fill(Some(200_000)).unwrap() - 0.75).abs() < 1e-6);
    assert!((token_fill(Some(300_000)).unwrap() - 1.00).abs() < 1e-6);

    // Helpers merge + top-5 overflow
    let metadata = vec![
        SessionHelper { id: "guardian".into(), reviewer: true, cost: None, calls: None, role: None, model: None },
        SessionHelper { id: "worker".into(), reviewer: false, cost: None, calls: None, role: Some("explorer".into()), model: Some("gpt-6-luna".into()) },
    ];
    let usage = vec![
        SessionHelper { id: "guardian".into(), reviewer: false, cost: Some(0.0), calls: Some(5), role: None, model: None },
        SessionHelper { id: "worker".into(), reviewer: false, cost: Some(0.42), calls: Some(3), role: None, model: None },
    ];
    let combined = merge_helpers(&metadata, &usage);
    let (sub_rows, sub_overflow) = subagent_rows(&combined, true);
    assert_eq!(sub_rows.len(), 1);
    assert_eq!(sub_rows[0].role, "explorer");
    assert!(sub_rows[0].clickable);
    assert_eq!(sub_rows[0].detail, "3 calls · $0.42");
    assert!(sub_overflow.is_none());
    assert_eq!(review_row(&combined), Some(BreakdownMetric::new("Auto-review ×1", "5 calls · $0.00")));
    assert_eq!(inline_tokens(None, &combined, false), "— · 1 sub");

    let many: Vec<_> = (1..=7)
        .map(|i| SessionHelper {
            id: format!("w{i}"),
            reviewer: false,
            cost: Some(i as f64 * 0.1),
            calls: Some(1),
            role: Some(format!("w{i}")),
            model: None,
        })
        .collect();
    let (top5, overflow2) = subagent_rows(&many, true);
    assert_eq!(top5.len(), 5);
    assert_eq!(overflow2, Some(BreakdownMetric::new("+2 more subagents", "2 calls · $0.30")));

    // Usage including + cache warning + CostBreakdown.estimate
    let valid = Usage {
        cost: Some(1.25),
        calls: Some(1),
        input_tokens: Some(100_000),
        output_tokens: Some(1000),
        cache_read_tokens: Some(50_000),
        cache_write_tokens: Some(10_000),
        uncached_cost: Some(0.90),
        cached_cost: Some(0.15),
        output_cost: Some(0.20),
        ..Default::default()
    };
    let unpriced = Usage { calls: Some(1), ..Default::default() };
    assert_eq!(unpriced.including(std::slice::from_ref(&valid)).display_cost(), "$1.25");
    assert_eq!(valid.cache_hit_percent(), Some(31));
    assert_eq!(valid.cache_warning_percent(Some(160_000)), Some(31));

    let spend: SpendDetail = decode(r#"{"unit":"turns","last":0.1,"peak":0.5,"average":0.2,"turns":[0.1,0.5,0.1],"recent":[[999,2.0]],"buckets":[[700,0.4,0.1,0.2,0.0],[1000,0.2,0.05,0.1,0.1]],"drivers":[{"ts":999,"cost":0.84,"kind":"uncached","label":"Cache miss · 195k fresh"},{"ts":998,"cost":0.50,"kind":"output","label":"Boundary output"},{"ts":997,"cost":0.25,"kind":"cached","label":"Small cached read"},{"ts":996,"cost":0.51,"kind":"subagent","label":"Subagent burst"}]}"#);
    let panel = CostBreakdown::estimate("$1.25", "$5.00", Some(&valid), Some("Example".into()), Some(&spend), &combined, Some(160_000), true, clock, true);
    assert_eq!(panel.windows.iter().map(|w| w.label.as_str()).collect::<Vec<_>>(), vec!["Last 5 min", "Last hour", "Lifetime"]);
    assert_eq!(panel.windows[0].value, "$2.00");
    assert!(panel.burn_hot);
    assert!(panel.cache_warning);
    assert_eq!(panel.buckets.len(), 12);
    assert_eq!(panel.drivers.len(), 2);
    assert_eq!(panel.drivers.iter().map(|d| d.cost).collect::<Vec<_>>(), vec![0.84, 0.51]);
    assert_eq!(panel.unit.as_deref(), Some("Cost per turn"));

    // Stale buckets age out
    let stale = CostBreakdown::estimate("$0.00", "$5.00", Some(&valid), Some("Example".into()), Some(&spend), &[], Some(160_000), false, clock + 5000.0, false);
    assert!(stale.buckets.is_empty());

    // Token breakdown
    let tok = TokenDetail {
        context: Some(342_000),
        model: Some("gemini-4-neon".into()),
        context_window: Some(1_000_000),
        cached_input: Some(267_000),
        fresh_input: Some(75_000),
        tier_threshold: Some(200_000),
        tier_multiplier: Some(2.0),
    };
    let tok_panel = CostBreakdown::tokens(Some(&tok), true);
    assert_eq!(tok_panel.total, "342,000");
    assert_eq!(tok_panel.token_badge.as_deref(), Some("300k+"));
    assert_eq!(formatted_compact_tokens(267_000), "267k");
    assert_eq!(formatted_cost(Some(0.004), false), "<$0.01");

    // Uniform compact dollar formatting for pill rows
    assert_eq!(formatted_compact_cost(None, true), "…");
    assert_eq!(formatted_compact_cost(None, false), "—");
    assert_eq!(formatted_compact_cost(Some(0.0), false), "$0.00");
    assert_eq!(formatted_compact_cost(Some(0.004), false), "<$0.01");
    assert_eq!(formatted_compact_cost(Some(0.12), false), "$0.12");
    assert_eq!(formatted_compact_cost(Some(4.77), false), "$4.77");
    assert_eq!(formatted_compact_cost(Some(9.994), false), "$9.99");
    assert_eq!(formatted_compact_cost(Some(9.996), false), "$10.0");
    assert_eq!(formatted_compact_cost(Some(10.34), false), "$10.3");
    assert_eq!(formatted_compact_cost(Some(99.94), false), "$99.9");
    assert_eq!(formatted_compact_cost(Some(99.96), false), "$100");
    assert_eq!(formatted_compact_cost(Some(123.45), false), "$123");
    assert_eq!(formatted_compact_cost(Some(999.4), false), "$999");
    assert_eq!(formatted_compact_cost(Some(999.6), false), "$1.00k");
    assert_eq!(formatted_compact_cost(Some(1_542.0), false), "$1.54k");
    assert_eq!(formatted_compact_cost(Some(12_340.0), false), "$12.3k");
    assert_eq!(formatted_compact_cost(Some(123_400.0), false), "$123k");
    assert_eq!(formatted_compact_cost(Some(1_540_000.0), false), "$1.54M");

    // Hourly buckets + driver classification sanity
    let cat = pricing::load_bundled_snapshot();
    let call = CallRecord {
        billing_provider: "claude".into(), upstream_provider: None, provider_id: None, billing: Default::default(), t3_thread_id: None, turn_id: None,
        id: None, rid: None, ts: Some(clock), model: "claude-opus-4-6".into(),
        input: 90_000, output: 1_000, cr: 10_000, cw: 0, cw1h: 0,
        speed: "standard".into(), turn: None, window: None, estimated: false,
    };
    let sp = pricing::cost_split(Some(&call.model), call.input, call.output, call.cr, 0, 0, "standard", &cat).unwrap();
    let drv = classify_call_driver(&call, sp, &cat);
    assert_eq!(drv.kind, "uncached");
    assert!(drv.label.starts_with("New input ·"));
    let top = select_top_drivers(&[drv], clock, 3, None);
    assert_eq!(top.len(), 1);
    let buckets = build_hourly_buckets(&[(clock - 60.0, 0.5, 0.1, 0.2, 0.0)], clock);
    assert_eq!(buckets.len(), 12);

    // Ensure AppPaths::for_test_home doesn't fail on empty synthetic home
    let tmp = TempDir::new().unwrap();
    let paths = AppPaths::for_test_home(tmp.path());
    let summary = local_usage::daily_summary(&paths, Some(clock), &cat, None);
    assert_eq!(summary.total.cost, Some(0.0));
    let _ = presentation::BURN_CUTOFF;
}

#[test]
fn codex_bills_the_recorded_speed_per_response() {
    let dir = TempDir::new().unwrap();
    let file = dir.path().join("rollout.jsonl");
    let usage = json!({"input_tokens":1000,"cached_input_tokens":400,"output_tokens":200});
    let events = [
        json!({"type":"event_msg","payload":{"type":"thread_settings_applied","thread_settings":{"service_tier":"priority"}}}),
        json!({"type":"token_usage_record","payload":{"response_id":"a","model":"gpt-6.2-sol","usage":usage}}),
        json!({"type":"token_usage_record","payload":{"response_id":"b","model":"gpt-6.2-sol","service_tier":"default","usage":usage}}),
        json!({"type":"token_usage_record","payload":{"response_id":"c","model":"gpt-6.2-sol","service_tier":"ultrafast","usage":usage}}),
        json!({"type":"token_usage_record","payload":{"response_id":"d","model":"gpt-6.2-sol","usage":usage}}),
        json!({"type":"turn_context","payload":{"model":"gpt-6.2-sol","service_tier":null}}),
        json!({"type":"token_usage_record","payload":{"response_id":"e","model":"gpt-6.2-sol","usage":usage}}),
    ];
    fs::write(&file, events.iter().map(serde_json::Value::to_string).collect::<Vec<_>>().join("\n")).unwrap();
    let (_, calls) = scan_codex_file(&file, None, None).unwrap();
    let catalog = pricing::load_bundled_snapshot();
    assert_eq!(calls.len(), 5);
    for (call, expected) in calls.iter().zip([0.00648,0.00324,0.00972,0.00648,0.00324]) {
        let price = pricing::cost(Some(&call.model), call.input, call.output, call.cr, 0, 0, &call.speed, &catalog).unwrap();
        assert!((price - expected).abs() < 1e-9, "{}", call.speed);
    }
}

#[test]
fn prices_claude_fast_cache_and_distinct_priority_token_rates() {
    let raw = json!({
        "claude-opus-5-5":{"input_cost_per_token":0.000004,"output_cost_per_token":0.000020,"cache_read_input_token_cost":0.0000002,"cache_creation_input_token_cost":0.000005},
        "claude-opus-5-6":{"input_cost_per_token":0.000004,"output_cost_per_token":0.000020,"cache_read_input_token_cost":0.0000002,"cache_creation_input_token_cost":0.000005},
        "gpt-test":{"input_cost_per_token":1,"output_cost_per_token":2,"cache_read_input_token_cost":0.1,
                    "input_cost_per_token_priority":2,"output_cost_per_token_priority":5,"cache_read_input_token_cost_priority":0.4,
                    "input_cost_per_token_above_1k_tokens":2,"output_cost_per_token_above_1k_tokens_priority":7}
    });
    let cat = pricing::parse_litellm(&raw);
    for model in ["claude-opus-5-5", "claude-opus-5-6"] {
        let amount = pricing::cost(Some(model), 100, 20, 200, 60, 10, "fast", &cat).unwrap();
        assert!((amount - (100.*8. + 20.*40. + 200.*0.4 + 50.*10. + 10.*16.)/1e6).abs() < 1e-12);
    }
    let amount = pricing::cost(Some("gpt-test"), 1000, 2, 10, 0, 0, "fast", &cat).unwrap();
    assert_eq!(amount, 4000. + 14. + 4.);
    assert!(pricing::cost(Some("gpt-test"), 1, 1, 0, 0, 0, "ultrafast", &cat).is_none());
}

#[test]
fn bundled_claude_56_prices_standard_1h_cache_and_fast_mode() {
    let cat = pricing::load_bundled_snapshot();
    // Opus 5.6 standard + 1h cache write ($4/M in, $20/M out, $0.20/M cr, $5/M 5m cw, $8/M 1h cw)
    for model in ["claude-opus-5-6", "claude-opus-5.6", "claude-opus-5-6@default"] {
        let (tot, unc, cr, out) =
            pricing::cost_split(Some(model), 1_000, 1_000, 100_000, 10_000, 4_000, "standard", &cat)
                .unwrap();
        let expected_unc = (1_000. * 4. + 6_000. * 5. + 4_000. * 8.) / 1e6;
        let expected_cr = (100_000. * 0.2) / 1e6;
        let expected_out = (1_000. * 20.) / 1e6;
        assert!((unc - expected_unc).abs() < 1e-12, "{model}");
        assert!((cr - expected_cr).abs() < 1e-12, "{model}");
        assert!((out - expected_out).abs() < 1e-12, "{model}");
        assert!((tot - (expected_unc + expected_cr + expected_out)).abs() < 1e-12, "{model}");
    }
    // Opus 5.6 fast mode is 2x standard
    let fast = pricing::cost(Some("claude-opus-5-6"), 1_000, 1_000, 100_000, 10_000, 4_000, "fast", &cat).unwrap();
    let std = pricing::cost(Some("claude-opus-5-6"), 1_000, 1_000, 100_000, 10_000, 4_000, "standard", &cat).unwrap();
    assert!((fast - 2.0 * std).abs() < 1e-12);

    // Sonnet 5.6 standard + 1h cache write ($2/M in, $10/M out, $0.10/M cr, $2.50/M 5m cw, $4/M 1h cw)
    for model in ["claude-sonnet-5-6", "claude-sonnet-5.6", "claude-sonnet-5-6@default"] {
        let (tot, unc, cr, out) =
            pricing::cost_split(Some(model), 1_000, 1_000, 100_000, 10_000, 4_000, "standard", &cat)
                .unwrap();
        let expected_unc = (1_000. * 2. + 6_000. * 2.5 + 4_000. * 4.) / 1e6;
        let expected_cr = (100_000. * 0.1) / 1e6;
        let expected_out = (1_000. * 10.) / 1e6;
        assert!((unc - expected_unc).abs() < 1e-12, "{model}");
        assert!((cr - expected_cr).abs() < 1e-12, "{model}");
        assert!((out - expected_out).abs() < 1e-12, "{model}");
        assert!((tot - (expected_unc + expected_cr + expected_out)).abs() < 1e-12, "{model}");
    }
}

#[test]
fn load_catalog_with_ttl_preserves_cached_entries_offline() {
    let dir = TempDir::new().unwrap();
    let cache = dir.path().join("litellm-pricing.json");
    fs::write(
        &cache,
        json!({
            "version": 2,
            "fetchedAt": 1000.0,
            "failedAt": 0.0,
            "data": {
                "claude-future-9-9": {"in": 0.000003, "out": 0.000015, "cr": 0.0000003, "cw": 0.00000375}
            }
        })
        .to_string(),
    )
    .unwrap();
    let cat = pricing::load_catalog_with_ttl(&cache, false, Some(5000.0), pricing::RETRY_TTL_SECONDS);
    assert!(pricing::lookup(Some("claude-future-9-9"), &cat).is_some());
    assert!(pricing::lookup(Some("claude-opus-5-6"), &cat).is_some());
}
