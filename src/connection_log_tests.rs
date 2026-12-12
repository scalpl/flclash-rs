use super::*;
use serde_json::json;

fn at(seconds: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(1_800_000_000 + seconds, 0).unwrap()
}

fn tracker(id: &str, start: i64) -> Tracker {
    Tracker::from_json(&json!({
        "id": id,
        "start": at(start).to_rfc3339(),
        "metadata": {"host": format!("{id}.test")},
        "chains": ["DIRECT"],
        "rule": "Match",
        "rulePayload": "",
    }))
    .unwrap()
}

fn ids(log: &ConnectionLog) -> Vec<&str> {
    log.iter().map(|t| t.id.as_str()).collect()
}

#[test]
fn reads_failed_dials_as_closed_with_their_failure() {
    let failed = Tracker::from_json(&json!({
        "id": "f", "start": at(0).to_rfc3339(), "closedAt": at(0).to_rfc3339(),
        "metadata": {}, "chains": ["proxy"], "rule": "Match", "rulePayload": "",
        "ruleIndex": 3, "dnsQueries": [7, 8],
        "failure": {"kind": "refused", "message": "connect: connection refused"},
    }))
    .unwrap();
    assert!(!failed.is_active());
    assert_eq!(failed.failure.as_ref().unwrap().kind, FailureKind::Refused);
    assert_eq!((failed.rule_index, failed.dns_queries.clone()), (Some(3), vec![7, 8]));
    let odd = Tracker::from_json(&json!({"id":"o","start":at(0).to_rfc3339(),"failure":{"kind":"new-kind"}})).unwrap();
    assert_eq!(odd.failure.unwrap().kind, FailureKind::Other);
    // Go's zero time is not a close.
    let open = Tracker::from_json(&json!({"id":"a","start":at(0).to_rfc3339(),"closedAt":"0001-01-01T00:00:00Z"})).unwrap();
    assert!(open.is_active());
    assert!(Tracker::from_json(&json!({"id":"x"})).is_none());

    let mut log = ConnectionLog::new(10);
    assert!(log.open(failed));
    assert_eq!((log.failed_count(), log.active_count()), (1, 0));
}

#[test]
fn keeps_connections_in_start_order_and_places_late_ones() {
    let mut log = ConnectionLog::new(10);
    log.open(tracker("a", 0));
    log.open(tracker("c", 2));
    // A failed dial reported late takes its place by when it opened.
    log.open(tracker("b", 1));
    assert_eq!(ids(&log), ["a", "b", "c"]);
    let revision = log.revision();
    assert!(!log.open(tracker("a", 0)), "a connection already held is not added again");
    assert_eq!(log.revision(), revision);
}

#[test]
fn closing_keeps_the_place_and_only_closed_ones_make_way() {
    let mut log = ConnectionLog::new(2);
    for (i, id) in ["open", "x", "y", "z"].into_iter().enumerate() {
        log.open(tracker(id, i as i64));
    }
    assert!(log.update_traffic(&[("x".into(), 5, 6)]));
    assert!(!log.update_traffic(&[("x".into(), 5, 6)]));
    log.close(&["x".into(), "y".into()], at(10));
    assert_eq!(ids(&log), ["open", "x", "y", "z"]);
    assert_eq!(log.get("x").unwrap().closed_at, Some(at(10)));
    assert_eq!(log.active_count(), 2);
    // A third close pushes out the earliest closed, never the long-lived open one.
    log.close(&["z".into()], at(11));
    assert_eq!(ids(&log), ["open", "y", "z"]);
    let gone = log.last_of("x").unwrap();
    assert_eq!((gone.upload, gone.download), (5, 6));
    assert_eq!(log.forgotten_by(), Some(at(10)));
    // A trimmed connection reported again is not brought back.
    assert!(!log.open(tracker("x", 1)));
    log.close_all(at(12));
    assert_eq!(log.active_count(), 0);
    assert_eq!(ids(&log), ["open", "z"]);
}

#[test]
fn a_snapshot_settles_what_the_events_missed() {
    let mut log = ConnectionLog::new(10);
    log.open(tracker("old", 0));
    log.open(tracker("fresh", 10));
    let mut quick = tracker("quick", 3);
    quick.dns_queries = vec![4];
    log.open(quick);
    let mut snapshot = tracker("quick", 3);
    snapshot.upload = 9;
    snapshot.download_speed = Some(100);
    // Asked for at 10.5: "old" is gone, "fresh" may still be opening, and
    // "missed" was never announced.
    assert!(log.sync(vec![snapshot, tracker("missed", 5)], at(10) + chrono::Duration::milliseconds(500)));
    assert!(!log.get("old").unwrap().is_active());
    assert!(log.get("fresh").unwrap().is_active());
    let quick = log.get("quick").unwrap();
    assert_eq!((quick.upload, quick.download_speed, quick.dns_queries.clone()), (9, Some(100), vec![4]));
    assert_eq!(ids(&log), ["old", "quick", "missed", "fresh"]);
    // An unranked snapshot keeps the last speeds.
    let mut again = tracker("quick", 3);
    again.upload = 9;
    log.sync(vec![again, tracker("missed", 5), tracker("fresh", 10)], at(11));
    assert_eq!(log.get("quick").unwrap().download_speed, Some(100));
    log.clear();
    assert!(log.is_empty());
}

/// metadata.mitm comes with the opening event; a later snapshot, which the
/// app does not mark again, keeps it.
#[test]
fn a_snapshot_keeps_the_decrypted_mark() {
    let mut log = ConnectionLog::new(10);
    let mut decrypted = tracker("d", 0);
    decrypted.metadata["mitm"] = true.into();
    log.open(decrypted);
    let mut snapshot = tracker("d", 0);
    snapshot.upload = 5;
    log.sync(vec![snapshot], at(1));
    let kept = log.get("d").unwrap();
    assert_eq!((kept.upload, kept.metadata["mitm"].as_bool()), (5, Some(true)));
}
