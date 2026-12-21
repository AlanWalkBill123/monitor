use super::*;

const T0: i64 = 1_800_000_000;
const D: &str = "0000000000000000000000000000000000000000000000000000000000000000";

fn ep(p: &str, a: &str, port: u16) -> Endpoint {
    Endpoint { p: p.into(), a: a.into(), port, n: 1, eph: false }
}

fn digest(n: u64) -> String {
    format!("{n:064x}")
}

/// A collection as `parse` would return it.
fn obs(run: &str, seq: u64, at: i64, status: &str, endpoints: Vec<Endpoint>) -> Obs {
    Obs {
        full: true,
        run: run.into(),
        seq,
        at,
        status: status.into(),
        reason: String::new(),
        scope: "net:[1]".into(),
        check: "ok".into(),
        sources: vec![("tcp".into(), "ok".into())],
        truncated: status == "partial",
        rows: 1,
        eph: (32768, 60999),
        cost_us: 1,
        // The digest follows the content, as the agent's does.
        digest: digest(
            endpoints.iter().map(|e| u64::from(e.port)).sum::<u64>() * 1000 + endpoints.len() as u64,
        ),
        endpoints,
    }
}

fn fresh_of(o: &Obs, seq: u64, at: i64) -> Obs {
    Obs { full: false, seq, at, endpoints: Vec::new(), ..o.clone() }
}

fn kinds(out: &Outcome) -> Vec<String> {
    out.changes.iter().map(|c| format!("{} {}", c.kind, c.key)).collect()
}

/// A node whose first complete collection (sshd) is in.
fn started() -> NodeState {
    let mut st = NodeState { supported: true, enabled: true, ..Default::default() };
    let out = apply(&mut st, obs("r1", 1, T0, "ok", vec![ep("t", "0.0.0.0", 22)]), 1, T0);
    assert_eq!(kinds(&out), [String::from("initial ")]);
    st
}

// ---- parsing: every agent message is untrusted ----

fn wire(endpoints: Value) -> Value {
    json!({"v": 1, "run": "0123456789abcdef", "seq": 1, "at": T0, "status": "ok", "reason": "",
           "scope": "net:[4026531840]", "check": "ok", "sources": [["tcp", "ok"], ["tcp6", "absent"]],
           "truncated": false, "rows": 3, "eph": [32768, 60999], "cost_us": 900, "n": 1, "digest": D,
           "endpoints": endpoints})
}

#[test]
fn a_well_formed_snapshot_parses_into_canonical_endpoints() {
    let o = parse(
        &wire(json!([
            ["t", "0.0.0.0", 22, 1, 0],
            ["u", "::FFFF:10.0.0.1", 40000, 2, 1],
            ["t", "fd00::1", 8443, 1, 0]
        ]))
        .to_string(),
        true,
    )
    .unwrap();
    assert_eq!(o.endpoints[0].key(), "t|0.0.0.0|22");
    assert_eq!(o.endpoints[1].a, "::ffff:10.0.0.1", "addresses are re-printed, never kept as sent");
    assert!(o.endpoints[1].eph, "the hub applies the declared range itself");
    assert!(!o.endpoints[2].eph);
}

#[test]
fn malformed_hostile_or_oversized_messages_are_refused() {
    let base = wire(json!([["t", "0.0.0.0", 22, 1, 0]]));
    let with = |k: &str, v: Value| {
        let mut w = base.clone();
        w[k] = v;
        parse(&w.to_string(), true)
    };
    assert!(with("v", json!(2)).is_err());
    assert!(with("run", json!("")).is_err());
    assert!(with("run", json!("a\nb")).is_err());
    assert!(with("run", json!("x".repeat(40))).is_err());
    assert!(with("seq", json!(0)).is_err());
    assert!(with("seq", json!(-1)).is_err());
    assert!(with("status", json!("closed")).is_err(), "no status the hub does not know");
    assert!(with("digest", json!("zz")).is_err());
    assert!(with("reason", json!("x".repeat(301))).is_err());
    assert!(with("reason", json!("bell\u{7}")).is_err());
    assert!(with("scope", json!("<script>")).is_ok(), "printable text is data, escaped where shown");
    assert!(with("sources", json!([["tcp", "ok"], ["proc", "ok"]])).is_err());
    assert!(with("check", json!("maybe")).is_err());
    assert!(with("eph", json!([60999, 32768])).is_err());
    for bad in [
        json!([["x", "0.0.0.0", 22, 1, 0]]),
        json!([["t", "0.0.0.0", 0, 1, 0]]),
        json!([["t", "0.0.0.0", 65536, 1, 0]]),
        json!([["t", "999.0.0.1", 22, 1, 0]]),
        json!([["t", "host.example", 22, 1, 0]]),
        json!([["t", "0.0.0.0", 22, 0, 0]]),
        json!([["t", "0.0.0.0", 22, 1, 7]]),
        json!([["t", "0.0.0.0", 22, 1, 0], ["t", "0.0.0.0", 22, 1, 0]]),
        json!([["t", "0.0.0.0", 22]]),
        json!("not a list"),
    ] {
        assert!(with("endpoints", bad.clone()).is_err(), "{bad}");
    }
    let many: Vec<Value> = (1..=1025).map(|p| json!(["t", "0.0.0.0", p, 1, 0])).collect();
    assert!(with("endpoints", json!(many)).is_err(), "more than 1,024 endpoints");
    assert!(parse(&"x".repeat(80 * 1024), true).is_err(), "oversized before parsing");
    assert!(parse("{", true).is_err());
    let mut fresh = base.clone();
    assert!(parse(&fresh.to_string(), false).is_err(), "a fresh message carries no endpoints");
    fresh.as_object_mut().unwrap().remove("endpoints");
    assert!(parse(&fresh.to_string(), false).is_ok());
    assert!(parse(&fresh.to_string(), true).is_err(), "a snapshot without endpoints");
}

#[test]
fn a_maximal_snapshot_is_accepted_and_within_the_frame() {
    let list: Vec<Value> = (1..=1024)
        .map(|p| json!(["u", format!("fdff:ffff:ffff:ffff:ffff:ffff:ffff:{p:x}"), 65535 - p, 65535, 1]))
        .collect();
    let text = wire(json!(list)).to_string();
    assert!(text.len() < 64 * 1024, "{} bytes", text.len());
    assert_eq!(parse(&text, true).unwrap().endpoints.len(), 1024);
}

// ---- confirmation ----

#[test]
fn the_first_complete_collection_is_the_baseline_to_review_and_notifies_nothing() {
    let mut st = NodeState::default();
    let first = vec![ep("t", "0.0.0.0", 22), ep("t", "127.0.0.1", 5432), ep("u", "0.0.0.0", 53)];
    // A partial first collection establishes nothing.
    let out = apply(&mut st, obs("r1", 1, T0, "partial", first.clone()), 1, T0);
    assert!(out.changes.is_empty() && !st.initialized);
    let out = apply(&mut st, obs("r1", 2, T0 + 900, "ok", first), 1, T0 + 900);
    assert_eq!(out.changes.len(), 1);
    assert_eq!(out.changes[0].kind, "initial");
    assert_eq!(st.baseline.len(), 3);
    assert!(!st.reviewed);
    assert!(st.baseline.values().all(|b| b.by == "initial"));
    let mut c = out.changes[0].clone();
    decide(&mut c, &Config { enabled: true, ..Config::default() }, &mut BTreeMap::new());
    assert_eq!(c.delivery, "record");
}

#[test]
fn a_new_listener_is_confirmed_by_a_second_independent_collection_only() {
    let mut st = started();
    let now = vec![ep("t", "0.0.0.0", 22), ep("t", "0.0.0.0", 8080)];
    let first = obs("r1", 2, T0 + 900, "ok", now.clone());
    let out = apply(&mut st, first.clone(), 1, T0 + 900);
    assert!(out.changes.is_empty(), "one collection is not enough");
    assert_eq!(st.pending["t|0.0.0.0|8080"].streak, 1);
    // The same message again, as a reconnect or a replay sends it.
    let out = apply(&mut st, first.clone(), 1, T0 + 960);
    assert!(out.changes.is_empty() && !out.counted);
    assert_eq!(out.ignored, Some("already received"));
    // A new collection only a minute later is not independent.
    let out = apply(&mut st, obs("r1", 3, T0 + 960, "ok", now.clone()), 1, T0 + 960);
    assert!(out.changes.is_empty() && !out.counted);
    let out = apply(&mut st, obs("r1", 4, T0 + 1800, "ok", now), 1, T0 + 1800);
    assert_eq!(kinds(&out), ["new t|0.0.0.0|8080"]);
    assert!(out.counted);
    assert!(!out.changes[0].expected);
    assert_eq!(
        (out.changes[0].first, out.changes[0].seen),
        (T0 + 900, 2),
        "first seen, and in how many collections"
    );
}

#[test]
fn an_unchanged_collection_confirmed_by_fresh_counts_and_an_unknown_digest_asks_for_a_snapshot() {
    let mut st = started();
    let snap = obs("r1", 2, T0 + 900, "ok", vec![ep("t", "0.0.0.0", 22), ep("t", "0.0.0.0", 443)]);
    apply(&mut st, snap.clone(), 1, T0 + 900);
    let out = apply(&mut st, fresh_of(&snap, 3, T0 + 1800), 1, T0 + 1800);
    assert_eq!(kinds(&out), ["new t|0.0.0.0|443"], "a fresh message is a collection of its own");
    let mut other = fresh_of(&snap, 4, T0 + 2700);
    other.digest = digest(99);
    let out = apply(&mut st, other, 1, T0 + 2700);
    assert!(out.resync && !out.counted && out.changes.is_empty());
    assert_eq!(st.seq, 3, "nothing of it was taken");
}

#[test]
fn stale_reordered_or_implausibly_timed_messages_never_overwrite_newer_state() {
    let mut st = started();
    apply(&mut st, obs("r1", 5, T0 + 900, "ok", vec![ep("t", "0.0.0.0", 22)]), 1, T0 + 900);
    let out = apply(&mut st, obs("r1", 4, T0 + 600, "ok", vec![]), 1, T0 + 1000);
    assert_eq!(out.ignored, Some("older than the collection held"));
    assert_eq!(st.endpoints.len(), 1);
    let out = apply(&mut st, obs("r2", 1, T0 + 100, "ok", vec![]), 1, T0 + 1000);
    assert!(out.ignored.is_some(), "a 'restarted' run older than what is held");
    let out = apply(&mut st, obs("r1", 6, T0 + 900 + 4_000, "ok", vec![]), 1, T0 + 1000);
    assert!(out.ignored.is_some(), "from the future");
    let out = apply(&mut st, obs("r1", 6, T0 - 4_000, "ok", vec![]), 1, T0 + 1000);
    assert!(out.ignored.is_some(), "held back for over an hour");
    // A restarted agent starts at seq 1 with a new run id, and is taken.
    let out = apply(&mut st, obs("r2", 1, T0 + 1800, "ok", vec![ep("t", "0.0.0.0", 22)]), 1, T0 + 1800);
    assert!(out.ignored.is_none() && out.counted);
}

#[test]
fn only_complete_collections_establish_a_disappearance() {
    let mut st = started();
    let mut at = T0;
    let mut seq = 1;
    let mut next = |st: &mut NodeState, status: &str, list: Vec<Endpoint>| {
        at += 900;
        seq += 1;
        apply(st, obs("r1", seq, at, status, list), 1, at)
    };
    for status in ["partial", "failed", "denied", "unsupported", "scope_unknown", "partial", "failed"] {
        let out = next(&mut st, status, vec![]);
        assert!(out.changes.is_empty(), "{status} must not close anything");
        assert!(st.confirmed.contains_key("t|0.0.0.0|22"));
    }
    let out = next(&mut st, "ok", vec![]);
    assert!(out.changes.is_empty(), "one complete collection is not enough");
    assert_eq!(st.missing["t|0.0.0.0|22"], 1);
    // Seen again: the absence streak starts over.
    next(&mut st, "ok", vec![ep("t", "0.0.0.0", 22)]);
    assert!(st.missing.is_empty());
    next(&mut st, "ok", vec![]);
    let out = next(&mut st, "ok", vec![]);
    assert_eq!(kinds(&out), ["gone t|0.0.0.0|22"]);
    assert!(out.changes[0].expected, "it was in the initial baseline");
    assert!(st.baseline.contains_key("t|0.0.0.0|22"), "a disappearance never edits the baseline");
}

#[test]
fn a_partial_collection_confirms_presence_but_not_absence() {
    let mut st = started();
    apply(&mut st, obs("r1", 2, T0 + 900, "partial", vec![ep("t", "0.0.0.0", 9000)]), 1, T0 + 900);
    let out =
        apply(&mut st, obs("r1", 3, T0 + 1800, "partial", vec![ep("t", "0.0.0.0", 9000)]), 1, T0 + 1800);
    assert_eq!(kinds(&out), ["new t|0.0.0.0|9000"], "seen twice is seen, whatever was cut");
    assert!(st.confirmed.contains_key("t|0.0.0.0|22"), "sshd, not listed by either partial, is not gone");
    assert!(st.missing.is_empty());
}

#[test]
fn ephemeral_udp_needs_four_collections_and_brief_sockets_never_register() {
    let mut st = started();
    let dns = Endpoint { eph: true, ..ep("u", "0.0.0.0", 45000) };
    let mut at = T0;
    for seq in 2..=4 {
        at += 900;
        let out = apply(&mut st, obs("r1", seq, at, "ok", vec![ep("t", "0.0.0.0", 22), dns.clone()]), 1, at);
        assert!(out.changes.is_empty(), "{seq}");
    }
    // A client socket that comes and goes resets.
    at += 900;
    apply(&mut st, obs("r1", 5, at, "ok", vec![ep("t", "0.0.0.0", 22)]), 1, at);
    assert!(!st.pending.contains_key(&dns.key()));
    for seq in 6..=9 {
        at += 900;
        let out = apply(&mut st, obs("r1", seq, at, "ok", vec![ep("t", "0.0.0.0", 22), dns.clone()]), 1, at);
        if seq == 9 {
            assert_eq!(kinds(&out), ["new u|0.0.0.0|45000"]);
            assert!(out.changes[0].eph);
        } else {
            assert!(out.changes.is_empty());
        }
    }
}

#[test]
fn a_port_moving_from_loopback_to_every_address_is_a_broadening() {
    let mut st = NodeState::default();
    apply(&mut st, obs("r1", 1, T0, "ok", vec![ep("t", "127.0.0.1", 6379)]), 1, T0);
    let wide = vec![ep("t", "0.0.0.0", 6379)];
    apply(&mut st, obs("r1", 2, T0 + 900, "ok", wide.clone()), 1, T0 + 900);
    let out = apply(&mut st, obs("r1", 3, T0 + 1800, "ok", wide), 1, T0 + 1800);
    let k = kinds(&out);
    assert!(k.contains(&"broadened t|0.0.0.0|6379".to_string()), "{k:?}");
    assert!(k.contains(&"gone t|127.0.0.1|6379".to_string()), "{k:?}");
    let b = out.changes.iter().find(|c| c.kind == "broadened").unwrap();
    assert_eq!(b.before, ["127.0.0.1"]);
    // The other way is a change of binding, not a broadening.
    let mut st = NodeState::default();
    apply(&mut st, obs("r1", 1, T0, "ok", vec![ep("t", "0.0.0.0", 8080)]), 1, T0);
    let narrow = vec![ep("t", "10.0.0.5", 8080)];
    apply(&mut st, obs("r1", 2, T0 + 900, "ok", narrow.clone()), 1, T0 + 900);
    let out = apply(&mut st, obs("r1", 3, T0 + 1800, "ok", narrow), 1, T0 + 1800);
    assert!(kinds(&out).contains(&"rebound t|10.0.0.5|8080".to_string()));
}

#[test]
fn a_namespace_change_restarts_tracking_without_a_flood() {
    let mut st = started();
    let mut other = obs("r1", 2, T0 + 900, "ok", vec![ep("t", "0.0.0.0", 80), ep("t", "0.0.0.0", 443)]);
    other.scope = "net:[2]".into();
    let out = apply(&mut st, other.clone(), 1, T0 + 900);
    assert_eq!(out.changes.len(), 2, "{:?}", kinds(&out));
    assert_eq!(out.changes[0].kind, "scope_changed");
    assert_eq!(out.changes[1].kind, "initial", "the first complete collection of the new namespace");
    assert!(out.changes[1].detail.contains("baseline is kept"));
    other.seq = 3;
    other.at = T0 + 1800;
    let out = apply(&mut st, other, 1, T0 + 1800);
    assert!(out.changes.is_empty(), "nothing new, nothing gone");
}

// ---- notification policy ----

fn change(kind: &str, key: &str) -> Change {
    let mut st = NodeState::default();
    st.baseline.insert("t|0.0.0.0|443".into(), Expect { required: true, ..Expect::default() });
    Change::of_key(kind, key, T0, 1, &st)
}

#[test]
fn the_default_policy_notifies_new_exposure_and_records_the_rest() {
    let on = Config { enabled: true, ..Config::default() };
    let decided = |kind: &str, key: &str, c: &Config| {
        let mut x = change(kind, key);
        decide(&mut x, c, &mut BTreeMap::new());
        x.delivery
    };
    assert_eq!(decided("new", "t|0.0.0.0|8080", &on), "pending");
    assert_eq!(decided("new", "u|0.0.0.0|51820", &on), "pending");
    assert_eq!(decided("new", "t|0.0.0.0|443", &on), "record", "in the baseline");
    assert_eq!(decided("new_loopback", "t|127.0.0.1|9000", &on), "record");
    assert_eq!(decided("broadened", "t|0.0.0.0|6379", &on), "pending");
    assert_eq!(decided("rebound", "t|10.0.0.5|8080", &on), "record");
    assert_eq!(decided("gone", "t|0.0.0.0|8080", &on), "record", "disappearance is recorded only");
    assert_eq!(decided("gone", "t|0.0.0.0|443", &on), "record", "required: notified only when chosen");
    let required = Config { required_gone: true, ..on.clone() };
    assert_eq!(decided("gone", "t|0.0.0.0|443", &required), "pending");
    assert_eq!(decided("gone", "t|0.0.0.0|8080", &required), "record");
    assert_eq!(
        decided("new", "t|0.0.0.0|8080", &Config::default()),
        "off",
        "notifications are off by default"
    );
    let quiet = Config { new_udp: false, ..on.clone() };
    assert_eq!(decided("new", "u|0.0.0.0|51820", &quiet), "record");
}

#[test]
fn a_repeat_within_the_cooldown_is_suppressed() {
    let on = Config { enabled: true, ..Config::default() };
    let mut marks = BTreeMap::new();
    let mut a = change("new", "t|0.0.0.0|8080");
    decide(&mut a, &on, &mut marks);
    let mut b = change("new", "t|0.0.0.0|8080");
    b.at += 3_600;
    decide(&mut b, &on, &mut marks);
    assert_eq!((a.delivery.as_str(), b.delivery.as_str()), ("pending", "suppressed"));
    let mut c = change("new", "t|0.0.0.0|8080");
    c.at += 25 * 3_600;
    decide(&mut c, &on, &mut marks);
    assert_eq!(c.delivery, "pending");
}

#[test]
fn the_message_says_local_listening_and_fits_each_channel() {
    let app = crate::App::for_test(crate::db::Db::open(":memory:").unwrap());
    let changes: Vec<(String, Change)> =
        (0..300).map(|i| (format!("k{i}"), change("new", &format!("t|0.0.0.0|{}", 1000 + i)))).collect();
    let names = BTreeMap::from([(1, "节点<a>".to_string())]);
    let tg = note_for(&app, &changes, &names, budget("telegram"));
    let wh = note_for(&app, &changes, &names, budget("webhook"));
    assert!(tg.message.encode_utf16().count() <= 3_800);
    assert!(wh.message.len() <= 1_900);
    assert!(wh.message.contains("另有"), "cut with a pointer to the panel");
    assert!(tg.message.contains("节点<a>"), "plain text: names are sent as they are");
    assert!(tg.message.contains("新监听 TCP 0.0.0.0:1000（所有地址）"));
    let one = note_for(&app, &changes[..1], &names, budget("webhook"));
    assert!(one.message.contains("不代表公网可达"));
    assert!(!one.message.contains("公网开放"));
    assert_eq!(one.event, "exposure");
}

// ---- the baseline ----

#[test]
fn the_baseline_changes_only_by_an_administrators_edit() {
    let mut st = started();
    let edit = BaselineEdit {
        add: vec!["t|0.0.0.0|443".into(), "u|::|51820".into()],
        required: BTreeMap::from([("t|0.0.0.0|22".into(), true)]),
        notes: BTreeMap::from([("t|0.0.0.0|443".into(), "nginx".into())]),
        reviewed: Some(true),
        ..Default::default()
    };
    let out = edit_baseline(&mut st, &edit, 1, T0).unwrap();
    assert_eq!(out.iter().map(|c| c.kind.as_str()).collect::<Vec<_>>(), ["accepted", "accepted", "required"]);
    assert!(out.iter().all(|c| c.delivery == "record"));
    assert!(st.reviewed);
    assert_eq!(st.baseline["t|0.0.0.0|443"].note, "nginx");
    assert!(st.baseline["t|0.0.0.0|22"].required);
    let bad = |e: BaselineEdit| edit_baseline(&mut st.clone(), &e, 1, T0).is_err();
    assert!(bad(BaselineEdit { add: vec!["t|0.0.0.0|0".into()], ..Default::default() }));
    assert!(bad(BaselineEdit { add: vec!["x|0.0.0.0|22".into()], ..Default::default() }));
    assert!(bad(BaselineEdit { add: vec!["t|host|22".into()], ..Default::default() }));
    assert!(bad(BaselineEdit {
        required: BTreeMap::from([("t|0.0.0.0|9".into(), true)]),
        ..Default::default()
    }));
    assert!(bad(BaselineEdit {
        notes: BTreeMap::from([("t|0.0.0.0|443".into(), "x\u{1}".into())]),
        ..Default::default()
    }));
    let out = edit_baseline(
        &mut st,
        &BaselineEdit { remove: vec!["t|0.0.0.0|443".into()], ..Default::default() },
        1,
        T0,
    )
    .unwrap();
    assert_eq!(out[0].kind, "removed");
}

#[test]
fn addresses_are_classed_by_where_they_can_be_reached_from() {
    for (a, c) in [
        ("0.0.0.0", "wildcard"),
        ("::", "wildcard"),
        ("127.0.0.53", "loopback"),
        ("::1", "loopback"),
        ("10.1.2.3", "private"),
        ("192.168.1.1", "private"),
        ("100.90.0.1", "overlay"),
        ("169.254.1.1", "link_local"),
        ("fe80::1", "link_local"),
        ("fd77::1", "private"),
        ("8.8.8.8", "public"),
        ("2001:db8::1", "public"),
        ("224.0.0.251", "other"),
    ] {
        assert_eq!(class(a.parse().unwrap()), c, "{a}");
    }
    assert!(
        rank("wildcard") > rank("public")
            && rank("public") > rank("private")
            && rank("private") > rank("loopback")
    );
}

#[test]
fn the_panel_state_never_reads_unknown_as_closed() {
    let mut st = NodeState::default();
    assert_eq!(state_of(&st, true, T0), "unsupported");
    st.supported = true;
    assert_eq!(state_of(&st, true, T0), "disabled");
    st.enabled = true;
    assert_eq!(state_of(&st, true, T0), "waiting");
    assert_eq!(state_of(&st, false, T0), "offline");
    st.received = T0;
    st.at = T0;
    st.status = "ok".into();
    assert_eq!(state_of(&st, true, T0 + 60), "ok");
    assert_eq!(state_of(&st, true, T0 + STALE_AFTER + 1), "stale");
    st.status = "scope_unknown".into();
    assert_eq!(state_of(&st, true, T0 + 60), "scope_unknown");
}

// ---- through the hub: storage, the session, the public frame ----

fn hub() -> (crate::App, i64) {
    let app = crate::App::for_test(crate::db::Db::open(":memory:").unwrap());
    let id = app
        .db
        .create_node(
            &crate::db::Node { name: "n".into(), ..Default::default() },
            &crate::auth::random_token(),
        )
        .unwrap();
    (app, id)
}

fn snapshot_text(seq: u64, at: i64, ports: &[u16]) -> String {
    let list: Vec<Value> = ports.iter().map(|p| json!(["t", "0.0.0.0", p, 1, 0])).collect();
    let mut w = wire(json!(list));
    w["seq"] = json!(seq);
    w["at"] = json!(at);
    w["digest"] = json!(digest(ports.iter().map(|p| u64::from(*p)).sum()));
    w.to_string()
}

#[test]
fn snapshots_are_stored_per_node_and_changes_are_recorded() {
    let (app, id) = hub();
    hello(&app, id, &json!({"features": ["exposure.v1"], "exposure": "on", "edition": "custom-linux"}));
    let now = Utc::now().timestamp();
    assert!(!receive(&app, id, &snapshot_text(1, now - 1800, &[22]), true, now).unwrap());
    receive(&app, id, &snapshot_text(2, now - 900, &[22, 8080]), true, now).unwrap();
    receive(&app, id, &snapshot_text(3, now, &[22, 8080]), true, now).unwrap();
    let st = load(app.db.get(&format!("{NODE_PREFIX}{id}")).as_ref());
    assert_eq!(st.edition, "custom-linux");
    assert!(st.confirmed.contains_key("t|0.0.0.0|8080"));
    let h = history(&app, Some(id), 10).unwrap();
    let kinds: Vec<&str> = h.iter().map(|v| v["change"]["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["new", "initial"], "newest first");
    // Notifications are off by default: nothing waits to be sent.
    assert_eq!(app.db.get(OUTBOX_KEY), None);
    // A fresh message whose digest the hub does not hold asks for a resync.
    let mut fresh: Value = serde_json::from_str(&snapshot_text(4, now, &[1])).unwrap();
    fresh.as_object_mut().unwrap().remove("endpoints");
    assert!(receive(&app, id, &fresh.to_string(), false, now + 1).unwrap());
    assert!(receive(&app, id, "{\"v\":1}", true, now).is_err());
}

#[test]
fn an_enabled_policy_queues_a_notice_once() {
    let (app, id) = hub();
    app.db
        .set(CONFIG_KEY, &serde_json::to_string(&Config { enabled: true, ..Config::default() }).unwrap())
        .unwrap();
    hello(&app, id, &json!({"features": ["exposure.v1"], "exposure": "on"}));
    let now = Utc::now().timestamp();
    receive(&app, id, &snapshot_text(1, now - 1800, &[22]), true, now).unwrap();
    receive(&app, id, &snapshot_text(2, now - 900, &[22, 8080]), true, now).unwrap();
    receive(&app, id, &snapshot_text(3, now, &[22, 8080]), true, now).unwrap();
    let outbox: Vec<String> = serde_json::from_str(&app.db.get(OUTBOX_KEY).unwrap()).unwrap();
    assert_eq!(outbox.len(), 1);
    // Replayed, the confirming message changes nothing.
    receive(&app, id, &snapshot_text(3, now, &[22, 8080]), true, now).unwrap();
    let outbox: Vec<String> = serde_json::from_str(&app.db.get(OUTBOX_KEY).unwrap()).unwrap();
    assert_eq!(outbox.len(), 1);
}

#[test]
fn switching_collection_off_is_recorded_and_closes_nothing() {
    let (app, id) = hub();
    hello(&app, id, &json!({"features": ["exposure.v1"], "exposure": "on"}));
    let now = Utc::now().timestamp();
    receive(&app, id, &snapshot_text(1, now - 900, &[22, 443]), true, now).unwrap();
    hello(&app, id, &json!({"features": ["exposure.v1"], "exposure": "off"}));
    let st = load(app.db.get(&format!("{NODE_PREFIX}{id}")).as_ref());
    assert_eq!(state_of(&st, true, now), "disabled");
    assert_eq!(st.confirmed.len(), 2, "what was seen is kept");
    let h = history(&app, Some(id), 10).unwrap();
    assert_eq!(h[0]["change"]["kind"], "disabled");
    // An old agent's hello: unsupported, never "no ports".
    let (app2, id2) = hub();
    hello(&app2, id2, &json!({"hostname": "old", "agent_version": "1.3.0"}));
    let st = load(app2.db.get(&format!("{NODE_PREFIX}{id2}")).as_ref());
    assert_eq!(state_of(&st, true, now), "unsupported");
}

#[test]
fn a_deleted_node_leaves_no_exposure_rows_behind() {
    let (app, id) = hub();
    hello(&app, id, &json!({"features": ["exposure.v1"], "exposure": "on"}));
    let now = Utc::now().timestamp();
    receive(&app, id, &snapshot_text(1, now, &[22]), true, now).unwrap();
    assert!(app.db.delete_node(id).unwrap());
    prune(&app);
    assert!(app.db.prefixed(LOG_PREFIX).unwrap().is_empty());
    assert!(app.db.prefixed(NODE_PREFIX).unwrap().is_empty());
}

#[test]
fn history_is_bounded_by_age_and_count() {
    let (app, id) = hub();
    let old = Utc::now().timestamp() - 91 * 86_400;
    record(
        &app,
        &[Change { at: old, node: id, kind: "new".into(), delivery: "record".into(), ..Change::default() }],
    )
    .unwrap();
    let recent: Vec<Change> = (0..5)
        .map(|i| Change {
            at: Utc::now().timestamp() - i,
            node: id,
            kind: "new".into(),
            delivery: "record".into(),
            ..Change::default()
        })
        .collect();
    record(&app, &recent).unwrap();
    prune(&app);
    assert_eq!(app.db.prefixed(LOG_PREFIX).unwrap().len(), 5, "past 90 days is dropped");
}

#[test]
fn inspect_config_stays_readable_by_custom7_and_old_exposure_config_reads_with_defaults() {
    // custom.7 parses inspect_config with deny_unknown_fields: this build
    // must not add to it. Its stored form is what custom.7 wrote.
    let stored = serde_json::to_value(crate::inspect::Config::default()).unwrap();
    assert!(stored["channels"].get("exposure").is_none());
    let c: Config = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
    assert_eq!(c.channels, ["telegram", "webhook"]);
    assert!(Config { channels: vec!["sms".into()], ..Config::default() }.check().is_err());
}

/// Measurement, not a check: what a maximal snapshot costs the hub.
/// `cargo test --release exposure::tests::cost -- --ignored --nocapture`
#[test]
#[ignore]
fn cost_of_a_maximal_snapshot() {
    let (app, id) = hub();
    hello(&app, id, &json!({"features": ["exposure.v1"], "exposure": "on"}));
    let now = Utc::now().timestamp();
    let list: Vec<Value> = (1..=1024)
        .map(|p| json!(["t", format!("fd00:ffff:ffff:ffff:ffff:ffff:ffff:{p:x}"), 20000 + p, 1, 0]))
        .collect();
    let mk = |seq: u64, at: i64| {
        let mut w = wire(json!(list));
        w["seq"] = json!(seq);
        w["at"] = json!(at);
        w.to_string()
    };
    let mut times = Vec::new();
    for (i, at) in [now - 2700, now - 1800, now - 900, now].into_iter().enumerate() {
        let text = mk(i as u64 + 1, at);
        let t = std::time::Instant::now();
        receive(&app, id, &text, true, now).unwrap();
        times.push(t.elapsed());
        if i == 0 {
            println!("message {} bytes", text.len());
        }
    }
    let row = app.db.get(&format!("{NODE_PREFIX}{id}")).unwrap().len();
    println!("receive (parse + apply + store), 1,024 endpoints: {times:?}; node row {row} bytes");
}

// ---- exposure UX v2 ----

/// Two complete collections with `eps`, after `st`'s last, at `at` and `at + 900`.
fn twice(st: &mut NodeState, seq: u64, at: i64, eps: Vec<Endpoint>) -> Outcome {
    apply(st, obs("r1", seq, at, "ok", eps.clone()), 1, at);
    apply(st, obs("r1", seq + 1, at + 900, "ok", eps), 1, at + 900)
}

fn decided(c: &Change, cfg: &Config) -> String {
    let mut c = c.clone();
    decide(&mut c, cfg, &mut BTreeMap::new());
    c.delivery
}

#[test]
fn service_suggestions_need_more_than_a_high_port() {
    use ident::{identify, System::*};
    let ip = |s: &str| s.parse::<IpAddr>().unwrap();
    let name = |sys, p, a: &str, port| identify(sys, p, ip(a), port).map(|h| (h.name, h.group, h.certainty));
    // Linux.
    assert_eq!(
        name(Linux, "u", "127.0.0.53", 53),
        Some(("本地 DNS 存根（systemd-resolved）", "os", "suggested"))
    );
    assert_eq!(name(Linux, "u", "127.0.0.54", 53).unwrap().1, "os");
    assert_eq!(
        name(Linux, "u", "0.0.0.0", 53).unwrap().0,
        "DNS",
        "a resolver on every address is not a stub"
    );
    assert_eq!(name(Linux, "u", "100.90.1.2", 53).unwrap().2, "candidate", "overlay DNS is only a candidate");
    assert_eq!(name(Linux, "u", "127.0.0.1", 323).unwrap().0, "Chrony 本机控制");
    assert_eq!(name(Linux, "u", "::1", 323).unwrap().0, "Chrony 本机控制");
    assert_eq!(name(Linux, "u", "0.0.0.0", 323), None, "chrony's control port off loopback is not presumed");
    assert_eq!(name(Linux, "u", "0.0.0.0", 68).unwrap().0, "DHCP 客户端");
    assert_eq!(name(Linux, "u", "fe80::1", 546).unwrap().0, "DHCPv6 客户端");
    assert_eq!(
        name(Linux, "u", "0.0.0.0", 51820),
        Some(("WireGuard 兼容", "overlay", "candidate")),
        "never a product name"
    );
    assert_eq!(name(Linux, "u", "0.0.0.0", 3478).unwrap().0, "STUN");
    assert_eq!(name(Linux, "t", "0.0.0.0", 22).unwrap().1, "sensitive", "SSH is listed, not folded away");
    assert_eq!(name(Linux, "t", "127.0.0.1", 25).unwrap().1, "os");
    assert_eq!(name(Linux, "t", "0.0.0.0", 25).unwrap().1, "sensitive");
    assert_eq!(name(Linux, "t", "0.0.0.0", 28082), None, "an unknown high port stays unknown");
    assert_eq!(name(Linux, "t", "0.0.0.0", 49664), None, "no Windows RPC on Linux");
    // Windows.
    assert_eq!(name(Windows, "t", "0.0.0.0", 135).unwrap().0, "RPC 端点映射");
    assert_eq!(name(Windows, "t", "::", 49665), Some(("动态 RPC（候选）", "os", "candidate")));
    assert_eq!(name(Windows, "t", "10.0.0.4", 49665), None, "a specific address is not the RPC pattern");
    assert_eq!(name(Windows, "t", "0.0.0.0", 49700), None, "arbitrary high ports are not RPC");
    assert_eq!(name(Windows, "t", "0.0.0.0", 54321), None);
    assert_eq!(name(Windows, "t", "0.0.0.0", 445).unwrap().1, "sensitive");
    assert_eq!(name(Windows, "u", "10.0.0.4", 137).unwrap().0, "NetBIOS 名称服务");
    assert_eq!(name(Windows, "t", "0.0.0.0", 3389).unwrap().1, "sensitive");
    assert_eq!(name(Windows, "t", "0.0.0.0", 33890), None, "a custom RDP port is unknown, not guessed");
    for port in [5040, 7680] {
        assert_eq!(name(Windows, "t", "0.0.0.0", port).unwrap().1, "os");
    }
    for port in [500, 4500, 1900, 3702, 5353, 5355] {
        assert_eq!(name(Windows, "u", "0.0.0.0", port).unwrap().1, "os", "{port}");
    }
}

#[test]
fn an_ipv6_listener_beside_an_expected_ipv4_one_is_new_and_notified() {
    // Scenario D: [::]:443 joins an expected 0.0.0.0:443.
    let mut st = NodeState::default();
    apply(&mut st, obs("r1", 1, T0, "ok", vec![ep("t", "0.0.0.0", 443)]), 1, T0);
    assert!(st.baseline.contains_key("t|0.0.0.0|443"));
    let out = twice(&mut st, 2, T0 + 900, vec![ep("t", "0.0.0.0", 443), ep("t", "::", 443)]);
    assert_eq!(kinds(&out), ["new t|::|443"], "not a rebinding: the IPv4 one is still there");
    let on = Config { enabled: true, ..Config::default() };
    assert_eq!(decided(&out.changes[0], &on), "pending");
    let s = summary(&st);
    assert_eq!((s["unexpected"].as_u64(), s["attention"].as_u64()), (Some(1), Some(1)));
    // The other way round: [::]:22 expected, 0.0.0.0:22 appears.
    let mut st = NodeState::default();
    apply(&mut st, obs("r1", 1, T0, "ok", vec![ep("t", "::", 22)]), 1, T0);
    let out = twice(&mut st, 2, T0 + 900, vec![ep("t", "::", 22), ep("t", "0.0.0.0", 22)]);
    assert_eq!(kinds(&out), ["new t|0.0.0.0|22"]);
}

#[test]
fn a_second_private_binding_is_an_addition_but_a_moved_one_a_rebinding() {
    // A new private interface: NetBIOS on 10.0.1.4 beside the expected 10.0.0.4.
    let mut st = NodeState::default();
    apply(&mut st, obs("r1", 1, T0, "ok", vec![ep("t", "10.0.0.4", 139)]), 1, T0);
    let out = twice(&mut st, 2, T0 + 900, vec![ep("t", "10.0.0.4", 139), ep("t", "10.0.1.4", 139)]);
    assert_eq!(kinds(&out), ["new t|10.0.1.4|139"]);
    // An overlay address that changed: the old one is gone, so it moved.
    let mut st = NodeState::default();
    apply(&mut st, obs("r1", 1, T0, "ok", vec![ep("u", "100.64.0.5", 53)]), 1, T0);
    let out = twice(&mut st, 2, T0 + 900, vec![ep("u", "100.64.0.9", 53)]);
    let k = kinds(&out);
    assert!(k.contains(&"rebound u|100.64.0.9|53".to_string()), "{k:?}");
    assert_eq!(
        decided(
            out.changes.iter().find(|c| c.kind == "rebound").unwrap(),
            &Config { enabled: true, ..Config::default() }
        ),
        "record"
    );
}

/// A binding replaced: the earlier one gone from the same collection the new
/// one is confirmed in. Returns the changes (the new binding and the earlier
/// one's `gone`) and the state.
fn replaced(proto: &str, from: &str, to: &str, port: u16, required: bool) -> (Vec<Change>, NodeState) {
    let mut st = NodeState::default();
    apply(&mut st, obs("r1", 1, T0, "ok", vec![ep(proto, from, port)]), 1, T0);
    st.baseline.get_mut(&format!("{proto}|{from}|{port}")).unwrap().required = required;
    let mut all = twice(&mut st, 2, T0 + 900, vec![ep(proto, to, port)]).changes;
    // The earlier binding's absence completes over the same two collections.
    all.retain(|c| c.kind != "initial");
    (all, st)
}

#[test]
fn a_binding_replacement_is_recorded_only_when_it_reaches_no_further() {
    let on = Config { enabled: true, ..Config::default() };
    let new_of = |v: &[Change]| v.iter().find(|c| c.kind != "gone").cloned().unwrap();
    let cases = [
        // (from, to, kind of the new binding, delivery)
        ("127.0.0.1", "0.0.0.0", "broadened", "pending"), // loopback to wildcard
        ("127.0.0.1", "10.0.0.5", "broadened", "pending"), // loopback to LAN
        ("127.0.0.1", "100.64.0.5", "broadened", "pending"), // loopback to overlay
        ("::1", "fe80::1", "broadened", "pending"),       // loopback to link-local
        ("10.0.0.5", "0.0.0.0", "broadened", "pending"),  // specific to wildcard
        ("100.64.0.5", "::", "new", "pending"),           // IPv4 to IPv6: another family
        ("10.0.0.5", "203.0.113.5", "broadened", "pending"), // LAN to public
        ("100.64.0.5", "10.0.0.5", "new", "pending"),     // overlay to LAN: another network
        ("203.0.113.5", "10.0.0.5", "new", "pending"),    // public to LAN: another network
        ("10.0.0.5", "10.0.0.6", "rebound", "record"),    // equivalent: LAN to LAN
        ("100.64.0.5", "100.64.0.9", "rebound", "record"), // equivalent: overlay to overlay
        ("0.0.0.0", "10.0.0.5", "rebound", "record"),     // narrowing
        ("0.0.0.0", "127.0.0.1", "rebound", "record"),    // narrowing to loopback
    ];
    for (from, to, kind, delivery) in cases {
        let (v, _) = replaced("t", from, to, 8080, false);
        let c = new_of(&v);
        assert_eq!((c.kind.as_str(), decided(&c, &on).as_str()), (kind, delivery), "{from} -> {to}");
        assert_eq!(c.before, [from], "{from} -> {to}");
        assert!(v.iter().any(|g| g.kind == "gone" && g.addr == from), "{from} -> {to}: {v:?}");
    }
    // An expected destination stays quiet, as any expected endpoint does.
    let mut st = NodeState::default();
    apply(&mut st, obs("r1", 1, T0, "ok", vec![ep("t", "127.0.0.1", 9000), ep("t", "0.0.0.0", 9001)]), 1, T0);
    st.baseline.insert("t|0.0.0.0|9000".into(), Expect::default());
    let out = twice(&mut st, 2, T0 + 900, vec![ep("t", "0.0.0.0", 9000), ep("t", "0.0.0.0", 9001)]);
    let b = out.changes.iter().find(|c| c.kind == "broadened").unwrap();
    assert_eq!(decided(b, &on), "record");
    // A required endpoint that goes in an equivalent replacement is still
    // reported missing and notified by 必需端点消失, whatever the new one is.
    let req = Config { enabled: true, required_gone: true, ..Config::default() };
    let (v, st) = replaced("t", "10.0.0.5", "10.0.0.6", 22, true);
    let gone = v.iter().find(|c| c.kind == "gone").unwrap();
    assert!(gone.required);
    assert_eq!(decided(gone, &req), "pending");
    assert_eq!(decided(&new_of(&v), &req), "record", "the move itself stays recorded only");
    assert_eq!(summary(&st)["missing_required"], 1);
    assert_eq!(summary(&st)["unexpected"], 1, "the new address is still unexpected in the panel");
}

#[test]
fn loopback_churn_is_recorded_only_and_never_hides_a_wider_binding() {
    let on = Config { enabled: true, gone: true, required_gone: true, ..Config::default() };
    let mut st = NodeState::default();
    apply(&mut st, obs("r1", 1, T0, "ok", vec![ep("t", "0.0.0.0", 22)]), 1, T0);
    // A loopback-only listener appears, then goes.
    let out = twice(&mut st, 2, T0 + 900, vec![ep("t", "0.0.0.0", 22), ep("t", "127.0.0.1", 8750)]);
    assert_eq!(kinds(&out), ["new_loopback t|127.0.0.1|8750"]);
    assert_eq!(decided(&out.changes[0], &on), "record");
    let out = twice(&mut st, 4, T0 + 2700, vec![ep("t", "0.0.0.0", 22)]);
    assert_eq!(kinds(&out), ["gone t|127.0.0.1|8750"]);
    assert_eq!(decided(&out.changes[0], &on), "record", "even with every disappearance notified");
    // A loopback service that then listens on every address is notified.
    let mut st = NodeState::default();
    apply(&mut st, obs("r1", 1, T0, "ok", vec![ep("u", "127.0.0.53", 53)]), 1, T0);
    let out = twice(&mut st, 2, T0 + 900, vec![ep("u", "127.0.0.53", 53), ep("u", "0.0.0.0", 53)]);
    assert_eq!(kinds(&out), ["broadened u|0.0.0.0|53"]);
    assert_eq!(decided(&out.changes[0], &on), "pending");
    // ... and to IPv6, from IPv4 loopback, as a new endpoint.
    let mut st = NodeState::default();
    apply(&mut st, obs("r1", 1, T0, "ok", vec![ep("t", "127.0.0.1", 6379)]), 1, T0);
    let out = twice(&mut st, 2, T0 + 900, vec![ep("t", "127.0.0.1", 6379), ep("t", "::", 6379)]);
    assert_eq!(kinds(&out), ["new t|::|6379"]);
    assert_eq!(decided(&out.changes[0], &on), "pending");
    // A required loopback endpoint's disappearance stays notified.
    let mut st = NodeState::default();
    apply(&mut st, obs("r1", 1, T0, "ok", vec![ep("t", "127.0.0.1", 5432)]), 1, T0);
    st.baseline.get_mut("t|127.0.0.1|5432").unwrap().required = true;
    let out = twice(&mut st, 2, T0 + 900, vec![]);
    assert_eq!(kinds(&out), ["gone t|127.0.0.1|5432"]);
    assert_eq!(decided(&out.changes[0], &on), "pending");
    // ... and is never folded into churn.
    assert!(!timeline::churn(&out.changes[0]));
}

#[test]
fn a_persistent_ephemeral_range_udp_binding_needs_attention() {
    let mut st = NodeState::default();
    apply(&mut st, obs("r1", 1, T0, "ok", vec![]), 1, T0);
    let e = Endpoint { eph: true, ..ep("u", "0.0.0.0", 40000) };
    for i in 0..4 {
        apply(
            &mut st,
            obs("r1", 2 + i, T0 + 900 * (1 + i as i64), "ok", vec![e.clone()]),
            1,
            T0 + 900 * (1 + i as i64),
        );
    }
    assert!(st.confirmed.contains_key("u|0.0.0.0|40000"));
    let s = summary(&st);
    assert_eq!(s["unexpected"], 0, "the custom.8 meaning is kept for existing readers");
    assert_eq!((s["unexpected_ephemeral"].as_u64(), s["attention"].as_u64()), (Some(1), Some(1)));
}

fn row(at: i64, node: i64, n: u32, c: &Change) -> (String, String) {
    (format!("{LOG_PREFIX}{at:012}-{node}-{n:06}"), serde_json::to_string(c).unwrap())
}

fn ch(kind: &str, key: &str, at: i64, delivery: &str) -> Change {
    let (p, a, port) = split_key(key);
    Change {
        at,
        node: 1,
        kind: kind.into(),
        key: key.into(),
        proto: p,
        addr: a.to_string(),
        port,
        class: class(a).into(),
        expected: true,
        delivery: delivery.into(),
        ..Change::default()
    }
}

#[test]
fn repeated_dhcp_changes_fold_into_one_entry_and_important_events_stay_alone() {
    let mut rows = Vec::new();
    let mut n = 0;
    // UDP 68 gone and back twelve times, a required endpoint gone, an
    // unexpected listener notified, the same port on loopback, another node.
    for i in 0..12 {
        n += 1;
        rows.push(row(
            T0 + i * 3600,
            1,
            n,
            &ch(if i % 2 == 0 { "gone" } else { "returned" }, "u|0.0.0.0|68", T0 + i * 3600, "record"),
        ));
    }
    let mut req = ch("gone", "t|0.0.0.0|443", T0 + 100, "record");
    req.required = true;
    rows.push(row(T0 + 100, 1, 90, &req));
    rows.push(row(T0 + 200, 1, 91, &ch("new", "t|0.0.0.0|8080", T0 + 200, "sent")));
    rows.push(row(T0 + 300, 1, 92, &ch("gone", "u|127.0.0.1|68", T0 + 300, "record")));
    rows.push(row(T0 + 400, 1, 93, &ch("gone", "u|0.0.0.0|68", T0 + 400, "sent")));
    rows.push(row(T0 + 500, 2, 94, &ch("gone", "u|0.0.0.0|68", T0 + 500, "record")));
    rows.sort();
    let newest_first = || rows.clone().into_iter().rev();
    let p = timeline::page(newest_first(), 1, None, 300, true);
    let entries = p["entries"].as_array().unwrap();
    let churn: Vec<&Value> = entries.iter().filter(|e| e["type"] == "churn").collect();
    assert_eq!(churn.len(), 1, "{entries:#?}");
    let c = churn[0];
    assert_eq!((c["endpoint"].as_str(), c["count"].as_u64()), (Some("u|0.0.0.0|68"), Some(12)));
    assert_eq!((c["appeared"].as_u64(), c["disappeared"].as_u64()), (Some(6), Some(6)));
    assert_eq!((c["first"].as_i64(), c["last"].as_i64()), (Some(T0), Some(T0 + 11 * 3600)));
    assert_eq!(c["members"].as_array().unwrap().len(), 12, "every original row is reachable");
    let alone: Vec<String> = entries
        .iter()
        .filter(|e| e["type"] == "event")
        .map(|e| {
            format!("{} {}", e["change"]["kind"].as_str().unwrap(), e["change"]["key"].as_str().unwrap())
        })
        .collect();
    for want in ["gone t|0.0.0.0|443", "new t|0.0.0.0|8080", "gone u|127.0.0.1|68", "gone u|0.0.0.0|68"] {
        assert!(alone.contains(&want.to_string()), "{want} stays visible: {alone:?}");
    }
    assert_eq!(p["read"], 16, "the other node's row is not read");
    // Unfolded: every row on its own.
    let p = timeline::page(newest_first(), 1, None, 300, false);
    assert_eq!(p["entries"].as_array().unwrap().len(), 16);
    // Pages: a cursor continues where the last page stopped, nothing twice.
    let first = timeline::page(newest_first(), 1, None, 5, false);
    let cursor = first["next_cursor"].as_str().unwrap().to_owned();
    let second = timeline::page(newest_first(), 1, Some(&cursor), 100, false);
    assert_eq!(first["read"].as_u64().unwrap() + second["read"].as_u64().unwrap(), 16);
    assert!(second["next_cursor"].is_null());
    let keys = |p: &Value| {
        p["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["key"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert!(keys(&first).iter().all(|k| !keys(&second).contains(k)));
}

#[test]
fn one_administrator_action_reads_as_one_batch() {
    let mut st = NodeState::default();
    apply(
        &mut st,
        obs("r1", 1, T0, "ok", vec![ep("t", "0.0.0.0", 22), ep("t", "::", 22), ep("u", "0.0.0.0", 68)]),
        1,
        T0,
    );
    let edit = BaselineEdit {
        required: [("t|0.0.0.0|22".into(), true), ("t|::|22".into(), true)].into(),
        ..Default::default()
    };
    let changes = edit_baseline(&mut st, &edit, 1, T0 + 10).unwrap();
    let rows: Vec<(String, String)> =
        changes.iter().enumerate().map(|(i, c)| row(c.at, 1, i as u32, c)).collect();
    let p = timeline::page(rows.into_iter().rev(), 1, None, 100, true);
    let e = &p["entries"][0];
    assert_eq!(
        (e["type"].as_str(), e["kind"].as_str(), e["count"].as_u64()),
        (Some("batch"), Some("required"), Some(2))
    );
}

#[test]
fn batch_edits_apply_whole_or_not_at_all() {
    let mut st = NodeState::default();
    apply(&mut st, obs("r1", 1, T0, "ok", vec![ep("t", "0.0.0.0", 22), ep("u", "0.0.0.0", 68)]), 1, T0);
    st.baseline.get_mut("t|0.0.0.0|22").unwrap().note = "跳板机".into();
    let rev = revision(&st);
    // A note for an endpoint outside the baseline refuses everything.
    let mut copy = st.clone();
    let bad = BaselineEdit {
        remove: vec!["u|0.0.0.0|68".into()],
        notes: [("t|0.0.0.0|9999".into(), "x".into())].into(),
        ..Default::default()
    };
    assert!(edit_baseline(&mut copy, &bad, 1, T0).is_err());
    // (the route stores the copy only on success; the original is untouched)
    assert_eq!(revision(&st), rev);
    // Suggested notes go only where there is none: the page sends only those.
    let mut copy = st.clone();
    let ok = BaselineEdit {
        notes: [("u|0.0.0.0|68".into(), "DHCP 客户端".into())].into(),
        ..Default::default()
    };
    edit_baseline(&mut copy, &ok, 1, T0).unwrap();
    assert_eq!(
        copy.baseline["t|0.0.0.0|22"].note, "跳板机",
        "an existing note is never touched unless named"
    );
    assert_eq!(copy.baseline["u|0.0.0.0|68"].note, "DHCP 客户端");
    assert_ne!(revision(&copy), rev, "a note changes the revision a stale page is checked against");
    // Review is never set by a batch that does not ask for it.
    assert!(!copy.reviewed);
}

#[test]
fn view_preferences_are_their_own_row_and_leave_the_notice_settings_alone() {
    let (app, _) = hub();
    assert_eq!(view_prefs(&app), ViewPrefs::default());
    app.db.set(VIEW_KEY, r#"{"hide_loopback":false,"later_field":1}"#).unwrap();
    let v = view_prefs(&app);
    assert!(!v.hide_loopback && v.merge_families, "unknown fields and missing ones read with defaults");
    assert!(
        app.db.get(CONFIG_KEY).is_none(),
        "the notice settings row custom-v1.6.1.1 parses is not written"
    );
    // custom-v1.6.1.1's own Config still parses what this hub writes there.
    let c = Config { enabled: true, ..Config::default() };
    let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
    assert_eq!(back, c);
}

#[test]
#[ignore = "measurement: cargo test --release cost_of_ux_v2 -- --ignored --nocapture"]
fn cost_of_ux_v2_reads() {
    let (app, id) = hub();
    // History at its ceiling: 20,000 rows over 50 nodes, a quarter of them this node's DHCP churn.
    let t = std::time::Instant::now();
    for i in 0..MAX_LOG as i64 {
        let node = if i % 4 == 0 { id } else { 1000 + i % 49 };
        let c = ch(if i % 2 == 0 { "gone" } else { "returned" }, "u|0.0.0.0|68", T0 + i, "record");
        app.db
            .set(
                &format!("{LOG_PREFIX}{:012}-{node}-{:06}", T0 + i, i % 1_000_000),
                &serde_json::to_string(&c).unwrap(),
            )
            .unwrap();
    }
    println!("seeded {MAX_LOG} rows in {:?}", t.elapsed());
    for fold in [true, false] {
        let mut times = Vec::new();
        for _ in 0..5 {
            let t = std::time::Instant::now();
            let p = timeline::read(&app, id, None, 300, fold).unwrap();
            times.push(t.elapsed());
            assert_eq!(p["read"], 300);
        }
        println!("timeline page of 300 (fold {fold}) over {MAX_LOG} rows: {times:?}");
    }
    let t = std::time::Instant::now();
    history(&app, Some(id), 300).unwrap();
    println!("custom.1 history(300) over the same rows: {:?}", t.elapsed());
    // Suggestions and the revision for a maximal node.
    let mut st = NodeState::default();
    let eps: Vec<Endpoint> =
        (1..=1024u16).map(|p| ep(if p % 2 == 0 { "t" } else { "u" }, "0.0.0.0", p)).collect();
    apply(&mut st, obs("r1", 1, T0, "ok", eps.clone()), 1, T0);
    let t = std::time::Instant::now();
    let n = eps
        .iter()
        .filter(|e| ident::identify(ident::System::Windows, &e.p, e.ip(), e.port).is_some())
        .count();
    let ident_cost = t.elapsed();
    let t = std::time::Instant::now();
    let rev = revision(&st);
    println!("1,024 suggestions: {ident_cost:?} ({n} identified); revision of a 1,024-entry baseline: {:?} ({rev})", t.elapsed());
}
